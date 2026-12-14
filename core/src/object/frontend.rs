//! A frontend object of a doc page, read and written in the files of its folder:
//!
//! ```text
//! {docPage}/.doc-page/object-frontend/{id}--{name}/
//!   object.yaml                 id, entry; isDeleted when the object was deleted
//!   type.yaml                   optional: the types it brings along
//!   item/{entryId}/             the entry asset: name, type, description, metadata
//!   item/**/item-list.yaml      the records of the items lying in its folder and below
//!   item/**/{itemId}/           an item: item.yaml, {versionId}.{fileExt}
//! ```
//!
//! Each write does what the object layer of react-doc's development server does for the same
//! request (`plugin/doc-object-frontend.ts`): the same checks in the same order, the same files.
//! A handle keeps nothing read: every call reads the folder as it stands, so what another process
//! wrote is seen at once.

use crate::answer::{CoreError, CoreResult};
use crate::asset::item::{self, Dependency, ItemMeta, ItemUpdate, OwnerRef, SaveMode, VersionData, VersionMeta};
use crate::asset::store::{self, AssetFolder, AssetStore, ItemCreate, ItemFound, STORAGE_TYPE_FILE_TREE};
use crate::doc_page::DocPage;
use crate::file;
use crate::id::{id_ms48_create_checked, id_ms48_is};
use crate::lock::write_begin;
use crate::object::entry::{self, Entry, ItemRecord, OBJECT_ITEM_FOLDER_NAME, OBJECT_LIST_NAME, OBJECT_META_NAME, OBJECT_NAMESPACE, OBJECT_ROLE_ENTRY};
use crate::type_file::{folder_word_is, partition_default_get, TypeKind, TypePartition, TypeRegistry, TYPE_ROOT};
use crate::yaml::{text_of, yaml_parse, yaml_read, yaml_stringify};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

/// What a new object is made with.
#[derive(Debug, Clone, Default)]
pub struct ObjectCreate {
    /// a type below `frontend.object` the doc page knows; empty: `frontend.object`
    pub type_id: String,
    pub name: String,
    pub description: String,
    pub metadata: Map<String, Value>,
    /// an id made before, for a writer making the same object again; None: made here
    pub id: Option<String>,
}

/// An object as a list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectInfo {
    pub id: String,
    pub entry_id: String,
    pub dir: PathBuf,
    pub name: String,
    pub type_id: String,
    pub description: String,
}

impl ObjectInfo {
    pub fn to_value(&self) -> Value {
        json!({ "id": self.id, "ref": entry::object_ref_build(&self.id), "entry": self.entry_id, "dir": self.dir.display().to_string(), "name": self.name, "type": self.type_id, "description": self.description })
    }
}

/// A partition of an object: one its type declares, or a folder found with an item list.
#[derive(Debug, Clone, PartialEq)]
pub struct PartitionInfo {
    pub id: String,
    pub label: String,
    pub description: String,
    pub is_git_ignored: bool,
    pub is_default: bool,
    pub is_declared: bool,
    /// its folder is there (with an item list, or a file saying its storage point)
    pub is_present: bool,
    pub item_count: usize,
    /// the storage type holding it (`file-tree` unless its `partition.yaml` says another)
    pub storage_type: String,
}

/// What a new item of an object is made with.
#[derive(Debug, Clone, Default)]
pub struct ObjectItemCreate {
    /// the kind of the item; empty: the only kind its type holds
    pub kind: String,
    /// its key, unique in the object; empty: `{kind}-{n}`
    pub key: String,
    pub name: String,
    pub path_list: Vec<String>,
    /// the partition it goes to; empty: the default one of its type
    pub partition: String,
    /// the folder inside the partition; None: the folder its kind declares, else the partition itself
    pub group_path: Option<String>,
    /// the language of a text (`yaml`, `json`, `md`, …); '' for bytes: data in no language
    pub lang: String,
    /// of bytes: their media type and the extension of their files
    pub content_type: String,
    pub file_ext: String,
    pub note: String,
    pub save_mode: Option<SaveMode>,
    pub manager: Option<OwnerRef>,
    pub dependency_list: Vec<Dependency>,
    pub version_metadata: Option<Value>,
    pub storage_preference: Option<String>,
}

impl ObjectItemCreate {
    /// an item whose data is a text in a language
    pub fn text(kind: &str, key: &str, lang: &str) -> ObjectItemCreate {
        ObjectItemCreate { kind: kind.to_string(), key: key.to_string(), lang: lang.to_string(), ..Default::default() }
    }
    /// an item whose data is bytes: a file, an image
    pub fn bytes(kind: &str, key: &str, content_type: &str, file_ext: &str) -> ObjectItemCreate {
        ObjectItemCreate { kind: kind.to_string(), key: key.to_string(), content_type: content_type.to_string(), file_ext: file_ext.to_string(), ..Default::default() }
    }
}

/// How the head of an item is written.
#[derive(Debug, Clone, Default)]
pub struct ItemWrite {
    /// None: the save mode of the item (in place when it says none); a locked head always makes a new version
    pub mode: Option<SaveMode>,
    pub note: Option<String>,
    /// the hash of the head the writer started from: a head that changed meanwhile refuses the write (-2)
    pub hash_base: Option<String>,
    pub dependency_list: Option<Vec<Dependency>>,
    pub version_metadata: Option<Value>,
}

/// What a write of the head answers.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemWritten {
    pub version: VersionMeta,
    /// a new version was made (false: the head rewritten in place, or nothing written)
    pub is_new: bool,
    /// false: the data was what the head held already, and nothing was written
    pub is_changed: bool,
}

/// An item of an object: its record, and where its folder lies.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemPlace {
    pub record: ItemRecord,
    /// the partition it lies in ('' outside every partition)
    pub partition: String,
    /// its folder inside the item folder, through its groups
    pub group_path: String,
    /// None when its record names an item that is not in the folder of the object
    pub item_dir: Option<PathBuf>,
    pub meta: Option<ItemMeta>,
}

impl ItemPlace {
    pub fn is_found(&self) -> bool {
        self.meta.as_ref().map(|one| !one.is_deleted).unwrap_or(false)
    }
    pub fn to_value(&self) -> Value {
        let mut value = self.record.to_value();
        value["partition"] = json!(self.partition);
        value["groupPath"] = json!(self.group_path);
        value["status"] = json!(match &self.meta {
            None => "missing",
            Some(one) if one.is_deleted => "deleted",
            Some(_) => "found",
        });
        if let Some(meta) = &self.meta {
            value["head"] = json!({ "versionId": meta.version_id_head, "hash": meta.head().map(|one| one.hash.clone()).unwrap_or_default() });
            value["lang"] = json!(meta.lang);
            value["contentType"] = json!(meta.content_type);
            value["fileExt"] = json!(meta.file_ext);
        }
        value
    }
}

#[derive(Debug, Clone)]
pub struct ObjectFrontend {
    page: DocPage,
    id: String,
}

struct Decl {
    entry_id: String,
    dir: PathBuf,
    is_deleted: bool,
}

struct Listing {
    entry_found: ItemFound,
    entry: Entry,
    entry_hash: String,
    item_dir_abs: PathBuf,
    record_list: Vec<ItemRecord>,
    list_group_path_list: Vec<String>,
    problem_list: Vec<String>,
}

/// the folder of an object: `{id}--{name}`, in ASCII; a name with no ASCII gives way to the type
pub fn object_dir_name_build(id: &str, name: &str, type_id: &str) -> String {
    let dir_name = item::item_dir_name_build(id, name);
    if dir_name == id { item::item_dir_name_build(id, type_id) } else { dir_name }
}

fn object_meta_text_build(id: &str, entry_id: &str) -> String {
    format!("# a frontend object of this doc page (doc_page_impl_obj_frontend.md#the-folder-of-an-object)\n{}", yaml_stringify(&json!({ "id": id, "entry": entry_id })))
}

/// the object folders of a doc page: `(id, entry_id, dir, is_deleted)`, those that are objects
fn object_dir_list(page: &DocPage) -> Vec<(String, String, PathBuf, bool)> {
    let root = page.object_root();
    let mut out = Vec::new();
    for name in file::dir_name_list(&root) {
        let dir = root.join(&name);
        let Ok(Some(content)) = yaml_read(&dir.join(OBJECT_META_NAME)) else { continue };
        let id = text_of(content.get("id"));
        let entry_id = text_of(content.get("entry"));
        if !id_ms48_is(&id) || !id_ms48_is(&entry_id) || item::item_id_from_dir_name(&name) != id {
            continue;
        }
        out.push((id, entry_id, dir, content.get("isDeleted") == Some(&Value::Bool(true))));
    }
    out
}

/// the item lists of an item folder: `(group_path, records, problems)` of each `item-list.yaml`
/// in it and in the folders inside it that are not items
fn list_list_read(item_dir_abs: &Path) -> Vec<(String, Vec<ItemRecord>, Vec<String>)> {
    let mut out = Vec::new();
    fn visit(item_dir_abs: &Path, group_path: &str, depth: usize, out: &mut Vec<(String, Vec<ItemRecord>, Vec<String>)>) {
        let dir_abs = group_path.split('/').filter(|one| !one.is_empty()).fold(item_dir_abs.to_path_buf(), |dir, part| dir.join(part));
        if !dir_abs.is_dir() {
            return;
        }
        let list_file = dir_abs.join(OBJECT_LIST_NAME);
        if list_file.is_file() {
            let text = fs::read_to_string(&list_file).unwrap_or_default();
            let (record_list, problem_list) = entry::list_parse(&text, group_path);
            out.push((group_path.to_string(), record_list, problem_list));
        }
        if depth >= store::GROUP_DEPTH_MAX {
            return;
        }
        for name in file::dir_name_list(&dir_abs) {
            if dir_abs.join(&name).join(item::ITEM_META_NAME).is_file() {
                continue;
            }
            let inner = if group_path.is_empty() { name } else { format!("{group_path}/{name}") };
            visit(item_dir_abs, &inner, depth + 1, out);
        }
    }
    visit(item_dir_abs, "", 0, &mut out);
    out
}

fn list_file_of(item_dir_abs: &Path, group_path: &str) -> PathBuf {
    group_path.split('/').filter(|one| !one.is_empty()).fold(item_dir_abs.to_path_buf(), |dir, part| dir.join(part)).join(OBJECT_LIST_NAME)
}

fn group_is_in(group_path: &str, partition: &str) -> bool {
    group_path == partition || group_path.starts_with(&format!("{partition}/"))
}

impl DocPage {
    /// the objects of the doc page with a folder of their own, deleted ones left out
    pub fn object_list(&self) -> CoreResult<Vec<ObjectInfo>> {
        let mut out = Vec::new();
        for (id, entry_id, dir, is_deleted) in object_dir_list(self) {
            if is_deleted {
                continue;
            }
            let object = ObjectFrontend { page: self.clone(), id: id.clone() };
            let entry = object.entry().unwrap_or(Entry { name: String::new(), type_id: TYPE_ROOT.to_string(), description: String::new(), metadata: Map::new(), asset_list: Vec::new() });
            out.push(ObjectInfo { id, entry_id, dir, name: entry.name, type_id: entry.type_id, description: entry.description });
        }
        Ok(out)
    }

    /// an object by its id or its reference (`frontend:{id}`)
    pub fn object_open(&self, id_or_ref: &str) -> CoreResult<ObjectFrontend> {
        let object = ObjectFrontend { page: self.clone(), id: entry::object_id_of_ref(id_or_ref).to_string() };
        object.decl()?;
        Ok(object)
    }

    /// the first object of a type with a name; None when the doc page has none
    pub fn object_find(&self, type_id: &str, name: &str) -> CoreResult<Option<ObjectFrontend>> {
        Ok(self.object_list()?.into_iter().find(|one| one.type_id == type_id && one.name == name).map(|one| ObjectFrontend { page: self.clone(), id: one.id }))
    }

    /// the object of a type with a name, made when the doc page has none
    pub fn object_ensure(&self, input: &ObjectCreate) -> CoreResult<ObjectFrontend> {
        let type_id = if input.type_id.is_empty() { TYPE_ROOT } else { &input.type_id };
        match self.object_find(type_id, input.name.trim())? {
            Some(object) => Ok(object),
            None => self.object_create(input),
        }
    }

    /// A new object: its entry asset in the item folder of a new object folder, then `object.yaml`
    /// beside it, written last: it is what makes the object exist.
    pub fn object_create(&self, input: &ObjectCreate) -> CoreResult<ObjectFrontend> {
        let _lock = write_begin()?;
        if self.is_read_only {
            return Err(CoreError::read_only(format!("the doc page {} is read-only: it is a package", self.alias)));
        }
        let type_id = if input.type_id.is_empty() { TYPE_ROOT.to_string() } else { input.type_id.clone() };
        if !self.type_registry().is_frontend(&type_id) {
            return Err(CoreError::invalid(format!("the type {type_id} is no type of a frontend object: it is not declared below {TYPE_ROOT}")));
        }
        let name = item::name_normalize(&input.name)?;
        let id_used_list: Vec<String> = object_dir_list(self).into_iter().map(|one| one.0).collect();
        let id = match &input.id {
            Some(id) => {
                if !id_ms48_is(id) {
                    return Err(CoreError::invalid(format!("{id} is not an id of an object")));
                }
                if id_used_list.contains(id) {
                    return Err(CoreError::invalid(format!("the id {id} is used already")));
                }
                id.clone()
            }
            None => id_ms48_create_checked(&|one| id_used_list.iter().any(|used| used == one)),
        };
        let reference = entry::object_ref_build(&id);
        let entry_text = entry::entry_text_build(&Entry { name: name.clone(), type_id: type_id.clone(), description: input.description.clone(), metadata: input.metadata.clone(), asset_list: Vec::new() });
        let dir_abs = self.object_root().join(object_dir_name_build(&id, &name, &type_id));
        let item_dir = dir_abs.join(OBJECT_ITEM_FOLDER_NAME);
        let store = AssetStore::new(vec![AssetFolder {
            path: self.source_path_of(&item_dir),
            path_abs: item_dir,
            is_default: false,
            is_read_only: false,
            owner: Some(OwnerRef::new(reference.clone())),
            doc_page_alias: self.alias.clone(),
        }]);
        let run = || -> CoreResult<()> {
            let (found, _, _) = store.item_create(
                &ItemCreate {
                    lang: "yaml".into(),
                    note: format!("the entry of the frontend object {}", if name.is_empty() { &id } else { &name }),
                    folder: store.folder_list[0].path.clone(),
                    owner: Some(OwnerRef::with_role(reference.clone(), OBJECT_ROLE_ENTRY)),
                    as_layer: Some(OBJECT_NAMESPACE.into()),
                    ..Default::default()
                },
                entry_text.as_bytes(),
            )?;
            file::file_write_safe(&dir_abs.join(OBJECT_META_NAME), object_meta_text_build(&id, &found.meta.item_id).as_bytes())
        };
        if let Err(error) = run() {
            let _ = fs::remove_dir_all(&dir_abs);
            return Err(error);
        }
        Ok(ObjectFrontend { page: self.clone(), id })
    }
}

impl ObjectFrontend {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// `frontend:{id}`
    pub fn reference(&self) -> String {
        entry::object_ref_build(&self.id)
    }

    pub fn page(&self) -> &DocPage {
        &self.page
    }

    fn decl_any(&self) -> CoreResult<Decl> {
        object_dir_list(&self.page)
            .into_iter()
            .find(|one| one.0 == self.id)
            .map(|one| Decl { entry_id: one.1, dir: one.2, is_deleted: one.3 })
            .ok_or_else(|| CoreError::not_found(format!("no doc page lists the frontend object {}", self.id)))
    }

    fn decl(&self) -> CoreResult<Decl> {
        let decl = self.decl_any()?;
        if decl.is_deleted {
            return Err(CoreError::not_found(format!("no doc page lists the frontend object {}", self.id)));
        }
        Ok(decl)
    }

    /// the folder of the object (it follows its name)
    pub fn dir(&self) -> CoreResult<PathBuf> {
        Ok(self.decl()?.dir)
    }

    /// the item folder of the object
    pub fn item_dir(&self) -> CoreResult<PathBuf> {
        Ok(self.decl()?.dir.join(OBJECT_ITEM_FOLDER_NAME))
    }

    fn folder_path(&self, decl: &Decl) -> String {
        self.page.source_path_of(&decl.dir.join(OBJECT_ITEM_FOLDER_NAME))
    }

    /// the store this object writes through: its own item folder alone
    fn store_of(&self, decl: &Decl) -> AssetStore {
        AssetStore::new(vec![AssetFolder {
            path: self.folder_path(decl),
            path_abs: decl.dir.join(OBJECT_ITEM_FOLDER_NAME),
            is_default: false,
            is_read_only: self.page.is_read_only,
            owner: Some(OwnerRef::new(self.reference())),
            doc_page_alias: self.page.alias.clone(),
        }])
    }

    fn listing_read(&self, decl: &Decl) -> CoreResult<(AssetStore, Listing)> {
        let store = self.store_of(decl);
        let entry_found = store.item_get(&decl.entry_id).map_err(|error| if error.code == crate::answer::CODE_NOT_FOUND { CoreError::not_found(format!("the entry {} of the object {} is missing", decl.entry_id, self.id)) } else { error })?;
        if entry_found.meta.is_deleted {
            return Err(CoreError::invalid(format!("the entry asset {} of the object {} is deleted; restore it first", entry_found.meta.item_id, self.id)));
        }
        let head = item::version_data_read(&entry_found.item_dir, &entry_found.meta, "head")?;
        let Some(text) = &head.text else {
            return Err(CoreError::invalid(format!("the entry asset {} is not text", entry_found.meta.item_id)));
        };
        let (entry, mut problem_list) = entry::entry_parse(text);
        let item_dir_abs = decl.dir.join(OBJECT_ITEM_FOLDER_NAME);
        let list_list = list_list_read(&item_dir_abs);
        let list_group_path_list: Vec<String> = list_list.iter().map(|one| one.0.clone()).collect();
        for one in &list_list {
            problem_list.extend(one.2.iter().cloned());
        }
        let (record_list, mut merge_problem_list) = entry::record_list_merge(&entry.asset_list, &list_list.into_iter().map(|one| (one.0, one.1)).collect::<Vec<_>>());
        problem_list.append(&mut merge_problem_list);
        Ok((store, Listing { entry_found, entry, entry_hash: head.hash, item_dir_abs, record_list, list_group_path_list, problem_list }))
    }

    /// the lists whose records differ from the listing are written: the entry (in place), an item
    /// list (whole; one left empty is removed, so a folder keeps no list of nothing)
    fn listing_write(&self, listing: &Listing, record_list_next: &[ItemRecord]) -> CoreResult<()> {
        let list_of = |record_list: &[ItemRecord], id: &Option<String>| -> Vec<ItemRecord> { record_list.iter().filter(|one| &one.list_group_path == id).cloned().collect() };
        let mut id_list: Vec<Option<String>> = Vec::new();
        for one in listing.record_list.iter().chain(record_list_next.iter()) {
            if !id_list.contains(&one.list_group_path) {
                id_list.push(one.list_group_path.clone());
            }
        }
        for id in id_list {
            let before = list_of(&listing.record_list, &id);
            let after = list_of(record_list_next, &id);
            // the records a list keeps stay in its order; one coming from another list goes last
            let mut record_list: Vec<ItemRecord> = before.iter().filter_map(|kept| after.iter().find(|one| one.key == kept.key).cloned()).collect();
            record_list.extend(after.iter().filter(|one| !before.iter().any(|kept| kept.key == one.key)).cloned());
            if before == record_list {
                continue;
            }
            match &id {
                None => {
                    let entry_next = Entry { asset_list: record_list, ..listing.entry.clone() };
                    item::item_update(
                        &listing.entry_found.item_dir,
                        &ItemUpdate { hash_base: Some(listing.entry_hash.clone()), mode: Some(SaveMode::InPlace), ..Default::default() },
                        entry::entry_text_build(&entry_next).as_bytes(),
                    )?;
                }
                Some(group_path) => {
                    let list_file = list_file_of(&listing.item_dir_abs, group_path);
                    if record_list.is_empty() {
                        // with its backup, and the folders it leaves empty, up to the item folder
                        let _ = fs::remove_file(&list_file);
                        let _ = fs::remove_file(file::bak_of(&list_file));
                        let mut dir = list_file.parent().map(Path::to_path_buf);
                        while let Some(one) = dir {
                            if one == listing.item_dir_abs || !one.starts_with(&listing.item_dir_abs) || !one.exists() || !file::dir_is_empty(&one) {
                                break;
                            }
                            let _ = fs::remove_dir(&one);
                            dir = one.parent().map(Path::to_path_buf);
                        }
                        continue;
                    }
                    file::file_write_safe(&list_file, entry::list_text_build(&record_list).as_bytes())?;
                }
            }
        }
        Ok(())
    }

    fn writable_check(&self) -> CoreResult<()> {
        if self.page.is_read_only {
            return Err(CoreError::read_only(format!("the doc page {} is read-only: it is a package", self.page.alias)));
        }
        Ok(())
    }

    // ---------- the object ----------

    pub fn info(&self) -> CoreResult<ObjectInfo> {
        let decl = self.decl()?;
        let entry = self.entry()?;
        Ok(ObjectInfo { id: self.id.clone(), entry_id: decl.entry_id, dir: decl.dir, name: entry.name, type_id: entry.type_id, description: entry.description })
    }

    /// what the entry asset says: name, type, description, metadata
    pub fn entry(&self) -> CoreResult<Entry> {
        let decl = self.decl()?;
        Ok(self.listing_read(&decl)?.1.entry)
    }

    /// what the files of the object say that does not read: a list that does not parse, a key
    /// listed twice
    pub fn problem_list(&self) -> CoreResult<Vec<String>> {
        let decl = self.decl()?;
        Ok(self.listing_read(&decl)?.1.problem_list)
    }

    /// The name, description, type and metadata of the object, in its entry (written in place);
    /// None keeps a value. A new name renames the folder of the object; the ids stay.
    pub fn entry_set(&self, name: Option<&str>, description: Option<&str>, type_id: Option<&str>, metadata: Option<Map<String, Value>>) -> CoreResult<Entry> {
        let _lock = write_begin()?;
        self.entry_set_locked(name, description, type_id, metadata)
    }

    fn entry_set_locked(&self, name: Option<&str>, description: Option<&str>, type_id: Option<&str>, metadata: Option<Map<String, Value>>) -> CoreResult<Entry> {
        self.writable_check()?;
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        if let Some(type_id) = type_id {
            if !self.page.type_registry().is_frontend(type_id) {
                return Err(CoreError::invalid(format!("the type {type_id} is no type of a frontend object: it is not declared below {TYPE_ROOT}")));
            }
        }
        let name_next = match name {
            Some(one) => item::name_normalize(one)?,
            None => listing.entry.name.clone(),
        };
        let entry_next = Entry {
            name: name_next.clone(),
            description: description.map(str::to_string).unwrap_or_else(|| listing.entry.description.clone()),
            type_id: type_id.map(str::to_string).unwrap_or_else(|| listing.entry.type_id.clone()),
            metadata: metadata.unwrap_or_else(|| listing.entry.metadata.clone()),
            asset_list: listing.entry.asset_list.clone(),
        };
        item::item_update(
            &listing.entry_found.item_dir,
            &ItemUpdate { hash_base: Some(listing.entry_hash.clone()), mode: Some(SaveMode::InPlace), ..Default::default() },
            entry::entry_text_build(&entry_next).as_bytes(),
        )?;
        if name_next != listing.entry.name {
            let dir_next = decl.dir.with_file_name(object_dir_name_build(&self.id, &name_next, &entry_next.type_id));
            if dir_next != decl.dir {
                fs::rename(&decl.dir, &dir_next)?;
            }
        }
        Ok(entry_next)
    }

    /// keys of the metadata of the entry set, the others kept; a null value removes its key
    pub fn metadata_merge(&self, patch: &Map<String, Value>) -> CoreResult<Entry> {
        let _lock = write_begin()?;
        let mut metadata = self.entry()?.metadata;
        for (key, value) in patch {
            if value.is_null() {
                metadata.shift_remove(key);
            } else {
                metadata.insert(key.clone(), value.clone());
            }
        }
        self.entry_set_locked(None, None, None, Some(metadata))
    }

    /// The object deleted: its `object.yaml` says `isDeleted: true` (its folder stays), and its
    /// items are marked deleted unless they are kept.
    pub fn delete(&self, is_asset_kept: bool) -> CoreResult<Vec<String>> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let meta_file = decl.dir.join(OBJECT_META_NAME);
        let source = file::text_read(&meta_file)?;
        let kept: String = source.lines().filter(|line| !line.starts_with("isDeleted:")).map(|line| format!("{line}\n")).collect();
        file::file_write_safe(&meta_file, format!("{kept}isDeleted: true\n").as_bytes())?;
        let mut deleted_list = Vec::new();
        if !is_asset_kept {
            let reference = self.reference();
            let store = self.store_of(&decl);
            for one in store.item_list()? {
                if one.meta.is_deleted || one.meta.is_locked || one.meta.owner.as_ref().map(|owner| owner.reference.as_str()) != Some(reference.as_str()) {
                    continue;
                }
                store.item_delete(&one.meta.item_id)?;
                deleted_list.push(one.meta.item_id.clone());
            }
        }
        Ok(deleted_list)
    }

    // ---------- partitions ----------

    fn partition_declared_list(&self, registry: &TypeRegistry, type_id: &str) -> Option<Vec<TypePartition>> {
        registry.partition_list_resolve(type_id).cloned()
    }

    /// the partitions of the object: those its type declares, then the folders at the top of its
    /// item folder holding an item list or saying their storage point
    pub fn partition_list(&self) -> CoreResult<Vec<PartitionInfo>> {
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        let declared_list = self.partition_declared_list(&self.page.type_registry(), &listing.entry.type_id);
        let bind_list = store::partition_bind_list(&listing.item_dir_abs);
        let mut present_list: Vec<String> = Vec::new();
        for one in listing.list_group_path_list.iter().map(|one| one.split('/').next().unwrap_or("").to_string()).chain(bind_list.iter().map(|one| one.partition.clone())) {
            if !one.is_empty() && !present_list.contains(&one) {
                present_list.push(one);
            }
        }
        let place_list = store::item_place_list(&listing.item_dir_abs);
        let count_of = |id: &str| listing.record_list.iter().filter(|record| place_list.iter().any(|place| place.1 == record.item_id && group_is_in(&place.2, id))).count();
        let storage_of = |id: &str| bind_list.iter().find(|one| one.partition == id).map(|one| one.storage_type.clone()).unwrap_or_else(|| STORAGE_TYPE_FILE_TREE.to_string());
        let default_id = partition_default_get(declared_list.as_ref()).map(|one| one.id.clone());
        let _ = store;
        let mut out: Vec<PartitionInfo> = declared_list
            .unwrap_or_default()
            .into_iter()
            .map(|one| PartitionInfo {
                is_default: Some(&one.id) == default_id.as_ref(),
                is_declared: true,
                is_present: present_list.contains(&one.id),
                item_count: count_of(&one.id),
                storage_type: storage_of(&one.id),
                id: one.id,
                label: one.label,
                description: one.description,
                is_git_ignored: one.is_git_ignored,
            })
            .collect();
        for id in present_list {
            if out.iter().any(|one| one.id == id) {
                continue;
            }
            out.push(PartitionInfo { label: id.clone(), description: String::new(), is_git_ignored: false, is_default: false, is_declared: false, is_present: true, item_count: count_of(&id), storage_type: storage_of(&id), id });
        }
        Ok(out)
    }

    /// A write into a partition its type keeps out of git is refused while git does not ignore
    /// that folder: private data never lands where a commit takes it. Asked only where the doc
    /// page says so (`is_git_ignore_checked`); outside a repository there is nothing to check.
    fn partition_git_ignore_require(&self, registry: &TypeRegistry, listing: &Listing, group_path: &str) -> CoreResult<()> {
        let first = group_path.split('/').next().unwrap_or("");
        let is_kept_out = registry.partition_list_resolve(&listing.entry.type_id).and_then(|list| list.iter().find(|one| one.id == first)).map(|one| one.is_git_ignored).unwrap_or(false);
        if !is_kept_out || !self.page.is_git_ignore_checked {
            return Ok(());
        }
        let probe = listing.item_dir_abs.join(first).join(OBJECT_LIST_NAME);
        let mut command = std::process::Command::new("git");
        #[cfg(windows)]
        {
            // no console window flashing over the app that asks
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        let status = command
            .args(["check-ignore", "-q"])
            .arg(&probe)
            .current_dir(&listing.item_dir_abs)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()
            .and_then(|status| status.code());
        if status == Some(1) {
            return Err(CoreError::invalid(format!(
                "the partition {first} is kept out of git (isGitIgnored of its type), but git does not ignore {}: add it to the .gitignore first",
                listing.item_dir_abs.join(first).display()
            )));
        }
        Ok(())
    }

    /// the folder a write places an item in, checked: its partition one the object may use, and,
    /// for a partition kept out of git, a folder git ignores (when the doc page asks for the check)
    fn partition_place_require(&self, registry: &TypeRegistry, listing: &Listing, partition: &str, group_path_inside: &str) -> CoreResult<String> {
        let declared_list = registry.partition_list_resolve(&listing.entry.type_id);
        let group_path = entry::partition_group_path_build(declared_list, partition, group_path_inside).map_err(CoreError::invalid)?;
        self.partition_git_ignore_require(registry, listing, &group_path)?;
        let first = group_path.split('/').next().unwrap_or("");
        if let Some(declared) = declared_list.and_then(|list| list.iter().find(|one| one.id == first)) {
            // a partition its type binds to another storage type, with nothing in it yet, would be
            // bound to that point by the page: this core holds file-tree alone
            if let Some(point) = declared.storage_point.as_deref().filter(|one| *one != STORAGE_TYPE_FILE_TREE) {
                let is_bound = listing.item_dir_abs.join(first).join(store::PARTITION_FILE_NAME).is_file();
                let has_item = store::item_place_list(&listing.item_dir_abs).iter().any(|place| group_is_in(&place.2, first));
                if !is_bound && !has_item {
                    return Err(CoreError::storage(format!("the type binds the partition {first} to the storage point {point}, which this core does not write: it holds file-tree alone")));
                }
            }
        }
        Ok(group_path)
    }

    /// A partition made: its folder with an empty item list, so that a record never lands above it.
    pub fn partition_create(&self, partition: &str) -> CoreResult<()> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        if !folder_word_is(partition) {
            return Err(CoreError::invalid(format!("a partition is a folder name: letters, digits, \"_\", \"-\" and \".\" ({partition:?})")));
        }
        let group_path = self.partition_place_require(&self.page.type_registry(), &listing, partition, "")?;
        let list_file = list_file_of(&listing.item_dir_abs, &group_path);
        if list_file.exists() || listing.item_dir_abs.join(&group_path).join(store::PARTITION_FILE_NAME).exists() {
            return Err(CoreError::invalid(format!("the partition {group_path} exists already")));
        }
        file::file_write_safe(&list_file, entry::list_text_build(&[]).as_bytes())
    }

    /// A folder inside a partition given an item list of its own (empty), made when it has none, so that
    /// the assets created below it are recorded there and not in a list above it (`group_path`:
    /// `{partition}/{folder}…`). react-doc makes a list only in the first folder of a path and has no
    /// such write: this is the core's own, for an app keeping a set of assets apart in a folder whose
    /// list says which they are (an app's own data folder inside a partition). The partition's list is
    /// made too when it has none. A list react-doc leaves empty is removed by react-doc; one made here
    /// stays until an asset recorded in it is written by react-doc
    pub fn list_ensure(&self, group_path: &str) -> CoreResult<()> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        let group_path = store::group_path_normalize(group_path)?;
        let mut part_list = group_path.split('/').filter(|one| !one.is_empty());
        let Some(partition) = part_list.next() else { return Err(CoreError::invalid("a list of its own lies in a folder inside a partition")) };
        if !folder_word_is(partition) || part_list.clone().any(|one| !folder_word_is(one)) {
            return Err(CoreError::invalid(format!("the folder of a list is folder names: letters, digits, \"_\", \"-\" and \".\" ({group_path:?})")));
        }
        let inside: Vec<&str> = part_list.collect();
        self.partition_place_require(&self.page.type_registry(), &listing, partition, &inside.join("/"))?;
        // never inside an item: a folder holding item.yaml is an item
        let mut dir = listing.item_dir_abs.clone();
        for part in group_path.split('/') {
            dir = dir.join(part);
            if dir.join("item.yaml").is_file() {
                return Err(CoreError::invalid(format!("{group_path} lies inside an item: a list is never inside an item")));
            }
        }
        for place in [partition.to_string(), group_path.clone()] {
            let list_file = list_file_of(&listing.item_dir_abs, &place);
            if !list_file.exists() {
                file::file_write_safe(&list_file, entry::list_text_build(&[]).as_bytes())?;
            }
        }
        Ok(())
    }

    /// the partition is there with its item list; made when it is not
    pub fn partition_ensure(&self, partition: &str) -> CoreResult<()> {
        let is_present = self.partition_list()?.iter().any(|one| one.id == partition && one.is_present);
        if is_present { Ok(()) } else { self.partition_create(partition) }
    }

    /// A partition renamed: its folder moved with its items and its lists, so every record follows.
    pub fn partition_rename(&self, partition_from: &str, partition_to: &str) -> CoreResult<()> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        for one in [partition_from, partition_to] {
            if !folder_word_is(one) {
                return Err(CoreError::invalid(format!("a partition is a folder name: letters, digits, \"_\", \"-\" and \".\" ({one:?})")));
            }
        }
        let to = self.partition_place_require(&self.page.type_registry(), &listing, partition_to, "")?;
        if !listing.item_dir_abs.join(partition_from).exists() {
            return Err(CoreError::not_found(format!("the object has no partition {partition_from}")));
        }
        if listing.item_dir_abs.join(&to).exists() {
            return Err(CoreError::invalid(format!("the partition {to} exists already: move its assets one by one, or rename it first")));
        }
        for (dir_name, _, group_path) in store::item_place_list(&listing.item_dir_abs) {
            if !group_is_in(&group_path, partition_from) {
                continue;
            }
            if let Some(meta) = item::item_meta_read(&listing.item_dir_abs.join(dir_name))? {
                if meta.is_locked {
                    return Err(CoreError::invalid(format!("the item {} in the group is locked", meta.item_id)));
                }
            }
        }
        let _ = store;
        fs::rename(listing.item_dir_abs.join(partition_from), listing.item_dir_abs.join(&to))?;
        let bind_file = listing.item_dir_abs.join(&to).join(store::PARTITION_FILE_NAME);
        if let Ok(Some(mut content)) = yaml_read(&bind_file) {
            if content.get("partition").and_then(Value::as_str) != Some(to.as_str()) {
                content["partition"] = json!(to);
                file::file_write_safe(&bind_file, yaml_stringify(&content).as_bytes())?;
            }
        }
        Ok(())
    }

    /// A partition deleted: its items off their lists and marked deleted (their files stay), then
    /// its list and its folder, when nothing is left in them. A locked item stops it.
    pub fn partition_delete(&self, partition: &str) -> CoreResult<Vec<String>> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        if !folder_word_is(partition) {
            return Err(CoreError::invalid(format!("a partition is a folder name: letters, digits, \"_\", \"-\" and \".\" ({partition:?})")));
        }
        let dir_abs = listing.item_dir_abs.join(partition);
        if !dir_abs.exists() {
            return Err(CoreError::not_found(format!("the object has no partition {partition}")));
        }
        let item_list: Vec<ItemFound> = store.item_list()?.into_iter().filter(|one| group_is_in(&one.group_path, partition)).collect();
        if item_list.iter().any(|one| one.meta.is_locked && !one.meta.is_deleted) {
            return Err(CoreError::invalid(format!("the partition {partition} holds a locked asset: unlock it first")));
        }
        let record_list_next: Vec<ItemRecord> = listing
            .record_list
            .iter()
            .filter(|record| !item_list.iter().any(|one| one.meta.item_id == record.item_id) && !record.list_group_path.as_deref().map(|list| group_is_in(list, partition)).unwrap_or(false))
            .cloned()
            .collect();
        self.listing_write(&listing, &record_list_next)?;
        let mut deleted_list = Vec::new();
        for one in item_list.iter().filter(|one| !one.meta.is_deleted) {
            store.item_delete(&one.meta.item_id)?;
            deleted_list.push(one.meta.item_id.clone());
        }
        let list_file = dir_abs.join(OBJECT_LIST_NAME);
        let _ = fs::remove_file(&list_file);
        let _ = fs::remove_file(file::bak_of(&list_file));
        let only_bind = fs::read_dir(&dir_abs).map(|read| read.filter_map(|one| one.ok()).all(|one| one.file_name() == store::PARTITION_FILE_NAME)).unwrap_or(false);
        if only_bind {
            let _ = fs::remove_file(dir_abs.join(store::PARTITION_FILE_NAME));
        }
        if dir_abs.exists() && file::dir_is_empty(&dir_abs) {
            fs::remove_dir(&dir_abs)?;
        }
        Ok(deleted_list)
    }

    // ---------- reading the items ----------

    /// the records of the object: its items by key, in the order of its lists
    pub fn record_list(&self) -> CoreResult<Vec<ItemRecord>> {
        let decl = self.decl()?;
        Ok(self.listing_read(&decl)?.1.record_list)
    }

    pub fn record_of(&self, key: &str) -> CoreResult<Option<ItemRecord>> {
        Ok(self.record_list()?.into_iter().find(|one| one.key == key))
    }

    fn place_build(&self, listing: &Listing, place_list: &[(String, String, String)], partition_list: &[String], record: &ItemRecord) -> CoreResult<ItemPlace> {
        let found = place_list.iter().find(|one| one.1 == record.item_id);
        let (group_path, item_dir, meta) = match found {
            Some((dir_name, _, group_path)) => {
                let item_dir = listing.item_dir_abs.join(dir_name);
                let meta = item::item_meta_read(&item_dir)?;
                (group_path.clone(), Some(item_dir), meta)
            }
            None => (String::new(), None, None),
        };
        let first = group_path.split('/').next().unwrap_or("").to_string();
        let partition = if !first.is_empty() && partition_list.contains(&first) { first } else { String::new() };
        Ok(ItemPlace { record: record.clone(), partition, group_path, item_dir, meta })
    }

    fn partition_id_list(&self, listing: &Listing) -> Vec<String> {
        let mut out: Vec<String> = self.page.type_registry().partition_list_resolve(&listing.entry.type_id).map(|list| list.iter().map(|one| one.id.clone()).collect()).unwrap_or_default();
        for one in &listing.list_group_path_list {
            let first = one.split('/').next().unwrap_or("").to_string();
            if !first.is_empty() && !out.contains(&first) {
                out.push(first);
            }
        }
        out
    }

    /// every item of the object with where it lies and its metadata, read in one pass
    pub fn item_list(&self) -> CoreResult<Vec<ItemPlace>> {
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        let place_list = store::item_place_list(&listing.item_dir_abs);
        let partition_list = self.partition_id_list(&listing);
        listing.record_list.iter().map(|record| self.place_build(&listing, &place_list, &partition_list, record)).collect()
    }

    /// one item by its key; -3 when the object has none of that key
    pub fn item_of(&self, key: &str) -> CoreResult<ItemPlace> {
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        let record = listing.record_list.iter().find(|one| one.key == key).ok_or_else(|| CoreError::not_found(format!("the object has no asset {key}")))?;
        self.place_build(&listing, &store::item_place_list(&listing.item_dir_abs), &self.partition_id_list(&listing), record)
    }

    fn item_found(&self, key: &str) -> CoreResult<(ItemPlace, PathBuf, ItemMeta)> {
        let place = self.item_of(key)?;
        match (place.item_dir.clone(), place.meta.clone()) {
            (Some(item_dir), Some(meta)) => Ok((place, item_dir, meta)),
            _ => Err(CoreError::not_found(format!("the item {} of the asset {key} is not in the folder of the object", place.record.item_id))),
        }
    }

    /// one version of an item: `version` is `head` (or ''), an id, or an alias
    pub fn version_read(&self, key: &str, version: &str) -> CoreResult<VersionData> {
        let (_, item_dir, meta) = self.item_found(key)?;
        item::version_data_read(&item_dir, &meta, version)
    }

    /// the text of the head of an item; -1 for an item whose head is not text
    pub fn item_text_read(&self, key: &str) -> CoreResult<String> {
        self.version_read(key, "head")?.text.ok_or_else(|| CoreError::invalid(format!("the asset {key} is not text")))
    }

    /// the data of the head of an item: json for an item in json, yaml otherwise (`{}` for an empty one)
    pub fn item_data_read(&self, key: &str) -> CoreResult<Value> {
        let (_, item_dir, meta) = self.item_found(key)?;
        let text = item::version_data_read(&item_dir, &meta, "head")?.text.ok_or_else(|| CoreError::invalid(format!("the asset {key} is not text")))?;
        if text.trim().is_empty() {
            return Ok(json!({}));
        }
        if meta.file_ext == "json" || meta.lang == "json" {
            return serde_json::from_str(&text).map_err(|error| CoreError::invalid(format!("the asset {key} cannot be read: {error}")));
        }
        yaml_parse(&text).map_err(|error| CoreError::invalid(format!("the asset {key} cannot be read: {}", error.message)))
    }

    /// the bytes of the head of an item
    pub fn item_bytes_read(&self, key: &str) -> CoreResult<Vec<u8>> {
        Ok(self.version_read(key, "head")?.bytes)
    }

    /// the file holding the bytes of one version of an item (`head`, an id, an alias): to hand to
    /// whatever reads a file by its path
    pub fn item_file_of(&self, key: &str, version: &str) -> CoreResult<PathBuf> {
        let (_, item_dir, meta) = self.item_found(key)?;
        let version_id = meta.version_id_resolve(version)?;
        Ok(item::version_file_of(&item_dir, &version_id, &meta.file_ext))
    }

    /// the versions of an item in the order they were made; its head is `item_of(key).meta.version_id_head`
    pub fn version_list_of(&self, key: &str) -> CoreResult<Vec<VersionMeta>> {
        Ok(self.item_found(key)?.2.version_list)
    }

    // ---------- writing the items ----------

    /// what the type of the object accepts, or the write stops here, before anything is written:
    /// `(kind, its declaration)`. `is_incoming`: the item comes from outside the object
    #[allow(clippy::too_many_arguments)]
    fn kind_accept(&self, registry: &TypeRegistry, type_id: &str, kind: &str, lang: &str, content_type: &str, file_ext: &str, size: Option<u64>, path_list: &[String], is_incoming: bool) -> CoreResult<(String, Option<TypeKind>)> {
        let Some(kind_list) = registry.kind_list_resolve(type_id) else {
            return Ok((kind.to_string(), None));
        };
        let kind = if !kind.is_empty() { kind.to_string() } else if kind_list.len() == 1 { kind_list[0].id.clone() } else { String::new() };
        let kind_all = if kind_list.is_empty() { "(none)".to_string() } else { kind_list.iter().map(|one| one.id.as_str()).collect::<Vec<_>>().join(", ") };
        if kind.is_empty() {
            return Err(CoreError::invalid(format!("say the kind of the asset: {kind_all}")));
        }
        let Some(declared) = kind_list.iter().find(|one| one.id == kind) else {
            return Err(CoreError::invalid(format!("this type holds no asset of the kind {kind} (it holds {kind_all})")));
        };
        if is_incoming && declared.is_incoming_refused {
            return Err(CoreError::invalid(format!("an asset of the kind {kind} is made by the modes of this type, it cannot come from elsewhere")));
        }
        let problem = declared.content.check(lang, content_type, file_ext, size);
        if !problem.is_empty() {
            return Err(CoreError::invalid(format!("an asset of the kind {kind} ({}) does not fit it: {problem}", declared.kind_id)));
        }
        if let Some(prefix) = declared.path_prefix.as_deref() {
            if !path_list.is_empty() && !path_list.iter().any(|path| path.starts_with(prefix)) {
                return Err(CoreError::invalid(format!("one path of the kind {kind} starts with {prefix}, not {}", path_list.join(", "))));
            }
        }
        Ok((kind, Some(declared.clone())))
    }

    /// A new item of the object: created in its item folder (in its partition, in the folder of
    /// its kind), declaring the object, then recorded under a key unique in the object, in the
    /// list nearest to where it lies.
    pub fn item_create(&self, input: &ObjectItemCreate, data: &[u8]) -> CoreResult<ItemPlace> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        let registry = self.page.type_registry();
        let lang = input.lang.clone();
        let path_list_said: Vec<String> = input.path_list.iter().filter_map(|one| entry::asset_path_normalize(one).ok()).collect();
        let (kind, kind_declared) = self.kind_accept(&registry, &listing.entry.type_id, &input.kind, &lang, &input.content_type, &input.file_ext, if lang.is_empty() { Some(data.len() as u64) } else { None }, &path_list_said, false)?;
        if !input.key.is_empty() && !folder_word_is(&input.key) {
            return Err(CoreError::invalid("a key is letters, digits, \"_\", \"-\" and \".\""));
        }
        let key = entry::key_free(&listing.record_list, &input.key, &kind);
        if key.is_empty() {
            return Err(CoreError::invalid(format!("the object has an asset of the key {} already", input.key)));
        }
        let (name, path_list) = entry::naming_read(&listing.record_list, "", &input.name, Some(&input.path_list)).map_err(CoreError::invalid)?;
        let group_path_inside = input.group_path.clone().or_else(|| kind_declared.as_ref().and_then(|one| one.group_path.clone())).unwrap_or_default();
        let group_path = self.partition_place_require(&registry, &listing, &input.partition, &group_path_inside)?;
        let group_path = store::group_path_normalize(&group_path)?;
        let (found, _, _) = store.item_create(
            &ItemCreate {
                lang,
                content_type: input.content_type.clone(),
                file_ext: input.file_ext.clone(),
                note: if input.note.is_empty() {
                    format!("{} of the frontend object {}", if kind.is_empty() { "an asset" } else { &kind }, if listing.entry.name.is_empty() { &self.id } else { &listing.entry.name })
                } else {
                    input.note.clone()
                },
                folder: store.folder_list[0].path.clone(),
                group_path: group_path.clone(),
                owner: Some(OwnerRef::new(self.reference())),
                manager: input.manager.clone(),
                save_mode: input.save_mode,
                storage_preference: input.storage_preference.clone(),
                dependency_list: input.dependency_list.clone(),
                version_metadata: input.version_metadata.clone(),
                as_layer: Some(OBJECT_NAMESPACE.into()),
                ..Default::default()
            },
            data,
        )?;
        let record = ItemRecord {
            key,
            kind,
            item_id: found.meta.item_id.clone(),
            name,
            path_list,
            list_group_path: Some(entry::list_group_path_get(&listing.list_group_path_list, &group_path)),
        };
        let mut record_list_next = listing.record_list.clone();
        record_list_next.push(record.clone());
        if let Err(error) = self.listing_write(&listing, &record_list_next) {
            let _ = store.item_delete(&found.meta.item_id);
            return Err(error);
        }
        let partition_list = self.partition_id_list(&listing);
        let first = group_path.split('/').next().unwrap_or("").to_string();
        Ok(ItemPlace { record, partition: if partition_list.contains(&first) { first } else { String::new() }, group_path, item_dir: Some(found.item_dir), meta: Some(found.meta) })
    }

    /// The head of an item written. Data the head holds already writes nothing. In place by the
    /// save mode of the item, unless a mode is named; a locked head always makes a new version.
    pub fn item_write(&self, key: &str, data: &[u8], input: &ItemWrite) -> CoreResult<ItemWritten> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let (_, item_dir, meta) = self.item_found(key)?;
        let head = meta.head()?.clone();
        if let Some(hash_base) = &input.hash_base {
            if &head.hash != hash_base {
                return Err(CoreError::changed("the asset changed since it was loaded; the update was not applied"));
            }
        }
        if head.hash == item::bytes_hash_get(data) && input.mode != Some(SaveMode::NewVersion) && input.dependency_list.is_none() && input.version_metadata.is_none() {
            return Ok(ItemWritten { version: head, is_new: false, is_changed: false });
        }
        let mode = match input.mode {
            Some(mode) => mode,
            None if head.is_locked => SaveMode::NewVersion,
            None => meta.save_mode_get(),
        };
        let (meta_next, version) = item::item_update(
            &item_dir,
            &ItemUpdate { hash_base: input.hash_base.clone(), mode: Some(mode), note: input.note.clone(), dependency_list: input.dependency_list.clone(), version_metadata: input.version_metadata.clone() },
            data,
        )?;
        Ok(ItemWritten { version: meta_next.version_get(&version.version_id)?.clone(), is_new: mode == SaveMode::NewVersion, is_changed: true })
    }

    /// the head of an item written as a text, by its save mode
    pub fn item_text_write(&self, key: &str, text: &str) -> CoreResult<ItemWritten> {
        self.item_write(key, text.as_bytes(), &ItemWrite::default())
    }

    /// the head of an item moved to one of its versions: what every reader sees from now on
    pub fn version_head_set(&self, key: &str, version: &str) -> CoreResult<ItemMeta> {
        let _lock = write_begin()?;
        self.writable_check()?;
        item::version_checkout(&self.item_found(key)?.1, version)
    }

    /// a version removed with its files: never the head, the only one or a locked one
    pub fn version_remove(&self, key: &str, version: &str) -> CoreResult<ItemMeta> {
        let _lock = write_begin()?;
        self.writable_check()?;
        item::version_delete(&self.item_found(key)?.1, version)
    }

    pub fn version_lock_set(&self, key: &str, version: &str, is_locked: bool) -> CoreResult<ItemMeta> {
        let _lock = write_begin()?;
        self.writable_check()?;
        item::version_lock_set(&self.item_found(key)?.1, version, is_locked)
    }

    /// the alias of one version given, changed, or taken away with ''
    pub fn version_alias_set(&self, key: &str, version: &str, alias: &str) -> CoreResult<ItemMeta> {
        let _lock = write_begin()?;
        self.writable_check()?;
        item::version_alias_set(&self.item_found(key)?.1, version, alias)
    }

    /// what of the item itself a writer chooses, in its `item.yaml`: `lang`, `contentType`,
    /// `saveMode`, `storagePreference`, `feature`, `component`, `manager` (null removes a key that
    /// can be absent). Its name for people is the record's (`item_record_set`).
    pub fn item_meta_set(&self, key: &str, change: &Value) -> CoreResult<ItemMeta> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let record = self.record_of(key)?.ok_or_else(|| CoreError::not_found(format!("the object has no asset {key}")))?;
        let mut change = change.as_object().cloned().unwrap_or_default();
        change.shift_remove("name");
        change.shift_remove("owner");
        Ok(self.store_of(&decl).item_meta_set(&record.item_id, &Value::Object(change))?.meta)
    }

    /// the name, the paths and the kind of an item, in its record; None keeps a value
    pub fn item_record_set(&self, key: &str, name: Option<&str>, path_list: Option<&[String]>, kind: Option<&str>) -> CoreResult<ItemRecord> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (_, listing) = self.listing_read(&decl)?;
        let record = listing.record_list.iter().find(|one| one.key == key).ok_or_else(|| CoreError::not_found(format!("the object has no asset {key}")))?;
        let (name, path_list) = entry::naming_read(&listing.record_list, key, name.unwrap_or(&record.name), Some(path_list.unwrap_or(&record.path_list))).map_err(CoreError::invalid)?;
        let record_next = ItemRecord { name, path_list, kind: kind.map(str::to_string).unwrap_or_else(|| record.kind.clone()), ..record.clone() };
        let record_list_next: Vec<ItemRecord> = listing.record_list.iter().map(|one| if one.key == key { record_next.clone() } else { one.clone() }).collect();
        self.listing_write(&listing, &record_list_next)?;
        Ok(record_next)
    }

    /// The folder of an item moved to another place of the item folder (`group_path`: from the
    /// top, its partition first); its record goes to the list nearest to its new place.
    pub fn item_place_set(&self, key: &str, group_path: &str) -> CoreResult<ItemPlace> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        let record = listing.record_list.iter().find(|one| one.key == key).ok_or_else(|| CoreError::not_found(format!("the object has no asset {key}")))?.clone();
        let found = store.item_get(&record.item_id)?;
        if let Some(owner) = found.meta.owner.as_ref().filter(|owner| owner.reference != self.reference()) {
            return Err(CoreError::invalid(format!("the item declares {}: remove it from this object, or take it with attach", owner.reference)));
        }
        if found.meta.is_locked {
            return Err(CoreError::invalid("the item is locked: unlock it first"));
        }
        let group_path = store::group_path_normalize(group_path)?;
        // the place as it is said, never given a default partition
        self.partition_git_ignore_require(&self.page.type_registry(), &listing, &group_path)?;
        if found.meta.owner.is_none() {
            store.item_meta_set(&record.item_id, &json!({ "owner": { "ref": self.reference() } }))?;
        }
        store.item_move(&record.item_id, &group_path, None, Some(OBJECT_NAMESPACE))?;
        // the lists as they are now: the move may have removed a folder that held one
        let (_, listing_now) = self.listing_read(&decl)?;
        let list_next = if record.list_group_path.is_none() { None } else { Some(entry::list_group_path_get(&listing_now.list_group_path_list, &group_path)) };
        if list_next != record.list_group_path {
            let record_list_next: Vec<ItemRecord> = listing_now.record_list.iter().map(|one| if one.key == key { ItemRecord { list_group_path: list_next.clone(), ..one.clone() } } else { one.clone() }).collect();
            self.listing_write(&listing_now, &record_list_next)?;
        }
        drop(_lock);
        self.item_of(key)
    }

    /// An item taken out of the object: off its list, and marked deleted (its files stay, and a
    /// reference to it still resolves). `item_attach` brings it back.
    pub fn item_remove(&self, key: &str) -> CoreResult<()> {
        let _lock = write_begin()?;
        self.item_remove_locked(key, false)
    }

    /// The hard delete: an item taken off its list and its folder removed with every version in
    /// it. react-doc's page never removes the files of an item (its delete is a mark, removing the
    /// files "a deliberate step taken outside the page"); this is that step, for an app that owns
    /// its items: the storage driver's `itemRemove`. A locked item refuses.
    pub fn item_purge(&self, key: &str) -> CoreResult<()> {
        let _lock = write_begin()?;
        self.item_remove_locked(key, true)
    }

    fn item_remove_locked(&self, key: &str, is_purged: bool) -> CoreResult<()> {
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        let record = listing.record_list.iter().find(|one| one.key == key).ok_or_else(|| CoreError::not_found(format!("the object has no asset {key}")))?.clone();
        if record.item_id == listing.entry_found.meta.item_id {
            return Err(CoreError::invalid("the entry of an object does not leave it; delete the object"));
        }
        let found = match store.item_get(&record.item_id) {
            Ok(found) => Some(found),
            // listed and gone from the store: taking it off the list is all there is to do
            Err(error) if error.code == crate::answer::CODE_NOT_FOUND => None,
            Err(error) => return Err(error),
        };
        if let Some(found) = &found {
            if found.meta.is_locked {
                return Err(CoreError::invalid(format!("item {} is locked; unlock it first", found.meta.item_id)));
            }
            if let Some(owner) = &found.meta.owner {
                if owner.reference != self.reference() {
                    return Err(CoreError::invalid(format!("the item {} declares {}: move it out, it is not this object's to delete", found.meta.item_id, owner.reference)));
                }
            }
        }
        let record_list_next: Vec<ItemRecord> = listing.record_list.iter().filter(|one| one.key != key).cloned().collect();
        self.listing_write(&listing, &record_list_next)?;
        if let Some(found) = found {
            if is_purged {
                store.item_purge(&found.meta.item_id, Some(OBJECT_NAMESPACE))?;
            } else if !found.meta.is_deleted {
                store.item_delete(&found.meta.item_id)?;
            }
        }
        Ok(())
    }

    /// An item lying in the folder of the object recorded as one of its items: a stray the lists
    /// lost, one dropped in by hand, one taken out before and restored. It declares the object
    /// from then on. `key` empty: `{kind}-{n}`. A deleted or a locked item is refused.
    pub fn item_attach(&self, item_id: &str, kind: &str, key: &str, name: &str, path_list: &[String]) -> CoreResult<ItemPlace> {
        let _lock = write_begin()?;
        self.writable_check()?;
        let decl = self.decl()?;
        let (store, listing) = self.listing_read(&decl)?;
        if listing.record_list.iter().any(|one| one.item_id == item_id) {
            return Err(CoreError::invalid("the item is an asset of the object already"));
        }
        let found = store.item_get(item_id)?;
        if found.meta.item_id == listing.entry_found.meta.item_id {
            return Err(CoreError::invalid("the entry is not one of the assets it lists"));
        }
        if found.meta.is_locked {
            return Err(CoreError::invalid("the item is locked: unlock it first"));
        }
        if found.meta.is_deleted {
            return Err(CoreError::invalid("the item is deleted: restore it first"));
        }
        let reference = self.reference();
        if let Some(owner) = found.meta.owner.as_ref() {
            if owner.role.as_deref() == Some(OBJECT_ROLE_ENTRY) {
                return Err(CoreError::invalid(format!("the item is the entry of {}", owner.reference)));
            }
            if owner.reference != reference {
                return Err(CoreError::invalid(format!("the item belongs to {}: it is taken from there with isOwnerReplaced", owner.reference)));
            }
        }
        let registry = self.page.type_registry();
        let path_list_said: Vec<String> = path_list.iter().filter_map(|one| entry::asset_path_normalize(one).ok()).collect();
        let (kind, _) = self.kind_accept(&registry, &listing.entry.type_id, kind, &found.meta.lang, &found.meta.content_type, &found.meta.file_ext, None, &path_list_said, true)?;
        let key_next = entry::key_free(&listing.record_list, key, &kind);
        if key_next.is_empty() {
            return Err(CoreError::invalid(format!("the object has an asset of the key {key} already")));
        }
        let (name, path_list) = entry::naming_read(&listing.record_list, "", name, Some(path_list)).map_err(CoreError::invalid)?;
        if found.meta.owner.is_none() {
            store.item_meta_set(item_id, &json!({ "owner": { "ref": reference } }))?;
        }
        let record = ItemRecord { key: key_next.clone(), kind, item_id: item_id.to_string(), name, path_list, list_group_path: Some(entry::list_group_path_get(&listing.list_group_path_list, &found.group_path)) };
        let mut record_list_next = listing.record_list.clone();
        record_list_next.push(record);
        self.listing_write(&listing, &record_list_next)?;
        drop(_lock);
        self.item_of(&key_next)
    }

    /// An item taken out before (`item_remove`) brought back: its deletion mark removed, then
    /// recorded again (`item_attach`).
    pub fn item_restore(&self, item_id: &str, kind: &str, key: &str, name: &str, path_list: &[String]) -> CoreResult<ItemPlace> {
        {
            let _lock = write_begin()?;
            self.writable_check()?;
            let decl = self.decl()?;
            let store = self.store_of(&decl);
            if store.item_get(item_id)?.meta.is_deleted {
                store.item_restore(item_id)?;
            }
        }
        self.item_attach(item_id, kind, key, name, path_list)
    }
}

//! The local store (react-doc main/doc_page_impl_asset.md#the-local-store-folders-fully-reflected):
//! one store over one or more folders, the folders being the store. An item is found by its id
//! wherever its folder lies: at the top of a store folder, or in group folders of any depth.
//!
//! This store holds the storage type file-tree. A partition of an owned folder bound to another
//! storage type (`partition.yaml`) is not entered: its items are not listed, and a write into it is
//! refused with code -6 (doc/core_status.md).

use crate::answer::{CoreError, CoreResult};
use crate::asset::item::{self, Dependency, ItemEvent, ItemMeta, ItemNew, ItemUpdate, OwnerRef, SaveMode, VersionData};
use crate::file;
use crate::id::{id_ms48_create_checked, id_ms48_is};
use crate::time::time_text_get;
use crate::yaml::{text_of, yaml_read};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const STORE_ID_LOCAL: &str = "local";
pub const GROUP_DEPTH_MAX: usize = 8;
pub const STORAGE_TYPE_FILE_TREE: &str = "file-tree";
pub const PARTITION_FILE_NAME: &str = "partition.yaml";

/// One folder of the store.
#[derive(Debug, Clone, PartialEq)]
pub struct AssetFolder {
    /// the folder as the page names it: a source path (`~page:root/path`)
    pub path: String,
    pub path_abs: PathBuf,
    pub is_default: bool,
    /// the folder of a package served as a doc page: every write into it is refused (-4)
    pub is_read_only: bool,
    /// the object whose folder this is (`frontend:{id}`); None for a folder a doc page names
    pub owner: Option<OwnerRef>,
    pub doc_page_alias: String,
}

/// A partition of an owned folder said to be kept by a storage point (`partition.yaml`).
#[derive(Debug, Clone, PartialEq)]
pub struct PartitionBind {
    pub partition: String,
    pub storage_point: String,
    pub storage_type: String,
}

/// An item with where it was found.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFound {
    pub meta: ItemMeta,
    /// the store folder holding it (`AssetFolder.path`)
    pub folder: String,
    /// its folder inside the store folder, through its groups (`book/w5k1bbbbbbb`)
    pub dir_name: String,
    /// the groups it lies in (`book`, '' at the top)
    pub group_path: String,
    pub item_dir: PathBuf,
    /// the object whose folder it was found in
    pub folder_owner: Option<OwnerRef>,
}

impl ItemFound {
    /// the item as an api answers it: its metadata and where it was found
    pub fn to_value(&self) -> Value {
        let mut map = match self.meta.to_file_value() {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        // the page's order: what the file holds up to eventList, then where it was found
        map.insert("folder".into(), json!(self.folder));
        map.insert("dirName".into(), json!(self.dir_name));
        map.insert("groupPath".into(), json!(self.group_path));
        map.insert("storage".into(), json!({ "pointId": STORAGE_TYPE_FILE_TREE, "typeId": STORAGE_TYPE_FILE_TREE }));
        if let Some(owner) = &self.folder_owner {
            map.insert("folderOwner".into(), owner.to_value());
        }
        Value::Object(map)
    }
}

/// What a new item of the store is made with (itemCreate).
#[derive(Debug, Clone, Default)]
pub struct ItemCreate {
    pub name: String,
    pub lang: String,
    pub content_type: String,
    pub file_ext: String,
    pub note: String,
    /// the store folder (`AssetFolder.path`); empty: the default folder of the store
    pub folder: String,
    pub group_path: String,
    pub component: Option<Value>,
    pub owner: Option<OwnerRef>,
    pub manager: Option<OwnerRef>,
    pub save_mode: Option<SaveMode>,
    pub storage_preference: Option<String>,
    pub feature: Option<Value>,
    pub dependency_list: Vec<Dependency>,
    pub version_metadata: Option<Value>,
    /// the layer asking, for a place in a folder an object owns (`frontend`)
    pub as_layer: Option<String>,
}

/// a path of group folders: "a/b", trimmed of slashes; '' is the top
pub fn group_path_normalize(value: &str) -> CoreResult<String> {
    let text = value.trim().replace('\\', "/");
    let text = text.trim_matches('/');
    if text.is_empty() {
        return Ok(String::new());
    }
    let part_list: Vec<&str> = text.split('/').collect();
    if part_list.len() > GROUP_DEPTH_MAX {
        return Err(CoreError::invalid(format!("a group is at most {GROUP_DEPTH_MAX} folders deep")));
    }
    for part in &part_list {
        if part.is_empty() || part.starts_with('.') || part.chars().any(|one| "\\:*?\"<>|".contains(one) || (one as u32) < 0x20) {
            return Err(CoreError::invalid(format!("not a group folder name: \"{part}\"")));
        }
        if part.chars().any(|one| !(' '..='~').contains(&one)) {
            return Err(CoreError::invalid(format!("a group folder name is in ASCII only: \"{part}\"")));
        }
    }
    Ok(part_list.join("/"))
}

fn group_dir(folder_abs: &Path, group_path: &str) -> PathBuf {
    let mut out = folder_abs.to_path_buf();
    for part in group_path.split('/').filter(|one| !one.is_empty()) {
        out.push(part);
    }
    out
}

/// the partitions of a store folder said to be kept by a storage point
pub fn partition_bind_list(folder_abs: &Path) -> Vec<PartitionBind> {
    let mut out = Vec::new();
    for name in file::dir_name_list(folder_abs) {
        if let Ok(Some(content)) = yaml_read(&folder_abs.join(&name).join(PARTITION_FILE_NAME)) {
            let storage_point = content.get("storagePoint").and_then(Value::as_str).unwrap_or("").to_string();
            if storage_point.is_empty() {
                continue;
            }
            out.push(PartitionBind { partition: name, storage_point, storage_type: text_of(content.get("storageType")) });
        }
    }
    out
}

/// the items of a store folder held by file-tree: a folder before the folders inside it, in name
/// order; a folder holding `item.yaml` whose name starts with an id is an item, any other a group
/// read in turn; dot folders never. `(dir_name, item_id, group_path)`
pub fn item_place_list(folder_abs: &Path) -> Vec<(String, String, String)> {
    let skip_list: Vec<String> = partition_bind_list(folder_abs).into_iter().filter(|one| one.storage_type != STORAGE_TYPE_FILE_TREE).map(|one| one.partition).collect();
    let mut list = Vec::new();
    fn visit(folder_abs: &Path, group_path: &str, depth: usize, skip_list: &[String], list: &mut Vec<(String, String, String)>) {
        let dir_abs = group_dir(folder_abs, group_path);
        let mut group_list: Vec<String> = Vec::new();
        for name in file::dir_name_list(&dir_abs) {
            let dir_name = if group_path.is_empty() { name.clone() } else { format!("{group_path}/{name}") };
            if group_path.is_empty() && skip_list.contains(&name) {
                continue;
            }
            let item_id = item::item_id_from_dir_name(&name);
            if !item_id.is_empty() && dir_abs.join(&name).join(item::ITEM_META_NAME).is_file() {
                list.push((dir_name, item_id.to_string(), group_path.to_string()));
                continue;
            }
            group_list.push(dir_name);
        }
        if depth >= GROUP_DEPTH_MAX {
            return;
        }
        for inner in group_list {
            visit(folder_abs, &inner, depth + 1, skip_list, list);
        }
    }
    visit(folder_abs, "", 0, &skip_list, &mut list);
    list
}

fn group_empty_remove(folder_abs: &Path, group_path: &str) {
    let mut part_list: Vec<&str> = group_path.split('/').filter(|one| !one.is_empty()).collect();
    while !part_list.is_empty() {
        let dir_abs = group_dir(folder_abs, &part_list.join("/"));
        if !dir_abs.exists() || !file::dir_is_empty(&dir_abs) {
            return;
        }
        if fs::remove_dir(&dir_abs).is_err() {
            return;
        }
        part_list.pop();
    }
}

fn dir_move(dir_from: &Path, dir_to: &Path) -> CoreResult<()> {
    if fs::rename(dir_from, dir_to).is_ok() {
        return Ok(());
    }
    // folders of two disks cannot be renamed one into the other: copied, then removed
    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        fs::create_dir_all(to)?;
        for one in fs::read_dir(from)? {
            let one = one?;
            let target = to.join(one.file_name());
            if one.file_type()?.is_dir() {
                copy(&one.path(), &target)?;
            } else {
                fs::copy(one.path(), target)?;
            }
        }
        Ok(())
    }
    copy(dir_from, dir_to)?;
    fs::remove_dir_all(dir_from)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct AssetStore {
    pub folder_list: Vec<AssetFolder>,
}

impl AssetStore {
    pub fn new(folder_list: Vec<AssetFolder>) -> AssetStore {
        AssetStore { folder_list }
    }

    pub fn folder_get(&self, folder_path: &str) -> CoreResult<&AssetFolder> {
        self.folder_list.iter().find(|one| one.path == folder_path).ok_or_else(|| CoreError::not_found(format!("asset folder not in the store: {folder_path}")))
    }

    pub fn folder_default(&self) -> Option<&AssetFolder> {
        self.folder_list.iter().find(|one| one.is_default)
    }

    fn folder_writable_check(&self, folder_path: &str) -> CoreResult<()> {
        if self.folder_list.iter().any(|one| one.path == folder_path && one.is_read_only) {
            return Err(CoreError::read_only(format!("the asset folder {folder_path} is read-only: its doc page is a package")));
        }
        Ok(())
    }

    /// a place in a folder owned by an object is its layer's: `as_layer` says which layer asks
    fn folder_owner_place_check(&self, folder_path: &str, as_layer: Option<&str>, what: &str) -> CoreResult<()> {
        let Some(owner) = self.folder_list.iter().find(|one| one.path == folder_path).and_then(|one| one.owner.as_ref()) else {
            return Ok(());
        };
        if let Some(layer) = as_layer {
            if owner.reference.starts_with(&format!("{layer}:")) {
                return Ok(());
            }
        }
        Err(CoreError::owned(format!(
            "{folder_path} is owned by {}: {what} goes through the layer of that object (doc_page_impl_asset.md#folders-owned-by-an-object)",
            owner.reference
        )))
    }

    /// a place of a store folder is file-tree's unless its partition is bound to another storage type
    fn place_storage_check(&self, folder: &AssetFolder, group_path: &str) -> CoreResult<()> {
        let first = group_path.split('/').next().unwrap_or("");
        if first.is_empty() || folder.owner.is_none() {
            return Ok(());
        }
        if let Some(bind) = partition_bind_list(&folder.path_abs).into_iter().find(|one| one.partition == first) {
            if bind.storage_type != STORAGE_TYPE_FILE_TREE {
                return Err(CoreError::storage(format!(
                    "the partition {first} of {} is held by the storage point {} (type {}), which this core does not read or write",
                    folder.owner.as_ref().map(|one| one.reference.as_str()).unwrap_or(&folder.path),
                    bind.storage_point,
                    bind.storage_type
                )));
            }
        }
        Ok(())
    }

    fn found_build(&self, folder: &AssetFolder, dir_name: &str, group_path: &str) -> CoreResult<Option<ItemFound>> {
        let item_dir = group_dir(&folder.path_abs, dir_name);
        Ok(item::item_meta_read(&item_dir)?.map(|meta| ItemFound {
            meta,
            folder: folder.path.clone(),
            dir_name: dir_name.to_string(),
            group_path: group_path.to_string(),
            item_dir,
            folder_owner: folder.owner.clone(),
        }))
    }

    /// every item of every folder, deleted ones included, in the order they were created; an id
    /// present in two folders is read from the first folder that has it
    pub fn item_list(&self) -> CoreResult<Vec<ItemFound>> {
        let mut out: Vec<ItemFound> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for folder in &self.folder_list {
            for (dir_name, item_id, group_path) in item_place_list(&folder.path_abs) {
                if seen.contains(&item_id) {
                    continue;
                }
                if let Some(found) = self.found_build(folder, &dir_name, &group_path)? {
                    seen.insert(item_id);
                    out.push(found);
                }
            }
        }
        out.sort_by(|a, b| a.meta.time_created.cmp(&b.meta.time_created));
        Ok(out)
    }

    pub fn item_get(&self, item_id: &str) -> CoreResult<ItemFound> {
        if !id_ms48_is(item_id) {
            return Err(CoreError::invalid(format!("not an item id: {item_id}")));
        }
        for folder in &self.folder_list {
            if let Some((dir_name, _, group_path)) = item_place_list(&folder.path_abs).into_iter().find(|one| one.1 == item_id) {
                if let Some(found) = self.found_build(folder, &dir_name, &group_path)? {
                    return Ok(found);
                }
            }
        }
        Err(CoreError::not_found(format!("asset item not found: {item_id}")))
    }

    /// the item with that name; names are unique in the store
    pub fn item_get_by_name(&self, name: &str) -> CoreResult<ItemFound> {
        let wanted = item::name_normalize(name)?;
        if wanted.is_empty() {
            return Err(CoreError::invalid("name is required"));
        }
        self.item_list()?.into_iter().find(|one| one.meta.name == wanted).ok_or_else(|| CoreError::not_found(format!("asset item not found by name: {wanted}")))
    }

    /// by id when one is given, else by name
    pub fn item_find(&self, item_id: &str, name: &str) -> CoreResult<ItemFound> {
        if !item_id.is_empty() {
            return self.item_get(item_id);
        }
        if !name.is_empty() {
            return self.item_get_by_name(name);
        }
        Err(CoreError::invalid("itemId or name is required"))
    }

    fn id_is_used(&self, id: &str) -> bool {
        self.folder_list.iter().any(|folder| item_place_list(&folder.path_abs).iter().any(|one| one.1 == id))
    }

    /// an item does not manage itself, and no chain of managers turns back on it
    fn manager_chain_check(&self, item_id: &str, manager: &OwnerRef) -> CoreResult<()> {
        let list = self.item_list()?;
        let mut current = item::manager_item_id_of(&manager.reference).unwrap_or("").to_string();
        for _ in 0..64 {
            if current.is_empty() {
                break;
            }
            if current == item_id {
                return Err(CoreError::invalid(format!("the item {item_id} cannot be managed by {}: that would make it manage itself", manager.reference)));
            }
            current = list
                .iter()
                .find(|one| one.meta.item_id == current)
                .and_then(|one| one.meta.manager.as_ref())
                .and_then(|one| item::manager_item_id_of(&one.reference))
                .unwrap_or("")
                .to_string();
        }
        Ok(())
    }

    /// a new item with its first version. A name the store has already answers that item and
    /// creates nothing: `(item, version, is_created)`
    pub fn item_create(&self, input: &ItemCreate, data: &[u8]) -> CoreResult<(ItemFound, VersionData, bool)> {
        let group_path = group_path_normalize(&input.group_path)?;
        let name = item::name_normalize(&input.name)?;
        if !name.is_empty() {
            if let Some(existing) = self.item_list()?.into_iter().find(|one| one.meta.name == name) {
                let version = item::version_data_read(&existing.item_dir, &existing.meta, "head")?;
                return Ok((existing, version, false));
            }
        }
        let folder = if input.folder.is_empty() {
            self.folder_default().ok_or_else(|| CoreError::invalid("the local store has no folder"))?
        } else {
            self.folder_list.iter().find(|one| one.path == input.folder).ok_or_else(|| CoreError::invalid(format!("asset folder not in the store: {}", input.folder)))?
        };
        self.folder_writable_check(&folder.path)?;
        self.folder_owner_place_check(&folder.path, input.as_layer.as_deref(), "a new item")?;
        self.place_storage_check(folder, &group_path)?;
        let item_id = id_ms48_create_checked(&|id| self.id_is_used(id));
        if let Some(manager) = &input.manager {
            self.manager_chain_check(&item_id, manager)?;
        }
        let dir_name_own = item::item_dir_name_build(&item_id, &name);
        let dir_name = if group_path.is_empty() { dir_name_own } else { format!("{group_path}/{dir_name_own}") };
        let item_dir = group_dir(&folder.path_abs, &dir_name);
        let new = ItemNew {
            item_id,
            name,
            lang: input.lang.clone(),
            content_type: input.content_type.clone(),
            file_ext: input.file_ext.clone(),
            component: input.component.clone(),
            owner: input.owner.clone(),
            manager: input.manager.clone(),
            save_mode: input.save_mode,
            storage_preference: input.storage_preference.clone(),
            feature: input.feature.clone(),
            note: input.note.clone(),
            dependency_list: input.dependency_list.clone(),
            version_metadata: input.version_metadata.clone(),
        };
        let (meta, version) = item::item_create(&item_dir, &new, data)?;
        let found = ItemFound { meta, folder: folder.path.clone(), dir_name, group_path, item_dir, folder_owner: folder.owner.clone() };
        Ok((found, version, true))
    }

    fn item_for_write(&self, item_id: &str) -> CoreResult<ItemFound> {
        let found = self.item_get(item_id)?;
        self.folder_writable_check(&found.folder)?;
        Ok(found)
    }

    fn refound(&self, found: ItemFound, meta: ItemMeta) -> ItemFound {
        ItemFound { meta, ..found }
    }

    pub fn version_data_get(&self, item_id: &str, version: &str) -> CoreResult<VersionData> {
        let found = self.item_get(item_id)?;
        item::version_data_read(&found.item_dir, &found.meta, version)
    }

    /// the file holding the bytes of one version (`head`, an id, an alias)
    pub fn version_file_get(&self, item_id: &str, version: &str) -> CoreResult<PathBuf> {
        let found = self.item_get(item_id)?;
        let version_id = found.meta.version_id_resolve(version)?;
        Ok(item::version_file_of(&found.item_dir, &version_id, &found.meta.file_ext))
    }

    pub fn item_update(&self, item_id: &str, input: &ItemUpdate, data: &[u8]) -> CoreResult<(ItemFound, VersionData)> {
        let found = self.item_for_write(item_id)?;
        let (meta, version) = item::item_update(&found.item_dir, input, data)?;
        Ok((self.refound(found, meta), version))
    }

    pub fn item_delete(&self, item_id: &str) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::item_delete(&found.item_dir)?;
        Ok(self.refound(found, meta))
    }

    pub fn item_restore(&self, item_id: &str) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::item_restore(&found.item_dir)?;
        Ok(self.refound(found, meta))
    }

    pub fn item_lock_set(&self, item_id: &str, is_locked: bool) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::item_lock_set(&found.item_dir, is_locked)?;
        Ok(self.refound(found, meta))
    }

    pub fn version_checkout(&self, item_id: &str, version: &str) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::version_checkout(&found.item_dir, version)?;
        Ok(self.refound(found, meta))
    }

    pub fn version_delete(&self, item_id: &str, version: &str) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::version_delete(&found.item_dir, version)?;
        Ok(self.refound(found, meta))
    }

    pub fn version_lock_set(&self, item_id: &str, version: &str, is_locked: bool) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::version_lock_set(&found.item_dir, version, is_locked)?;
        Ok(self.refound(found, meta))
    }

    pub fn version_alias_set(&self, item_id: &str, version: &str, alias: &str) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::version_alias_set(&found.item_dir, version, alias)?;
        Ok(self.refound(found, meta))
    }

    pub fn version_metadata_set(&self, item_id: &str, version: &str, metadata: &Value) -> CoreResult<(ItemFound, VersionData)> {
        let found = self.item_for_write(item_id)?;
        let (meta, data) = item::version_metadata_set(&found.item_dir, version, metadata)?;
        Ok((self.refound(found, meta), data))
    }

    pub fn dependency_list_get(&self, item_id: &str, version: &str) -> CoreResult<(String, Vec<Dependency>)> {
        let found = self.item_get(item_id)?;
        let version_id = found.meta.version_id_resolve(version)?;
        let list = found.meta.version_get(&version_id)?.dependency_list.clone();
        Ok((version_id, list))
    }

    pub fn dependency_list_set(&self, item_id: &str, version: &str, dependency_list: Vec<Dependency>) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        let meta = item::dependency_list_set(&found.item_dir, version, dependency_list)?;
        Ok(self.refound(found, meta))
    }

    /// the versions of the store depending on an item, or on one version of it (a dependency
    /// naming no version means the head): `(item_id, version_id, dependency)`
    pub fn dependent_list_get(&self, item_id: &str, version: &str) -> CoreResult<Vec<(String, String, Dependency)>> {
        let target = self.item_get(item_id)?;
        let version_id = if version.is_empty() { String::new() } else { target.meta.version_id_resolve(version)? };
        let mut out = Vec::new();
        for one in self.item_list()? {
            if one.meta.is_deleted {
                continue;
            }
            for version_meta in &one.meta.version_list {
                for dependency in &version_meta.dependency_list {
                    let Dependency::Asset { item_id: depended, version_id: depended_version } = dependency else { continue };
                    if depended != item_id {
                        continue;
                    }
                    let is_match = version_id.is_empty()
                        || match depended_version {
                            Some(said) => target.meta.version_id_resolve(said).map(|id| id == version_id).unwrap_or(false),
                            None => target.meta.version_id_head == version_id,
                        };
                    if is_match {
                        out.push((one.meta.item_id.clone(), version_meta.version_id.clone(), dependency.clone()));
                    }
                }
            }
        }
        Ok(out)
    }

    /// what of an item a person chooses (itemMetaSet). `change` holds the keys to change: `name`,
    /// `lang`, `contentType`, `saveMode`, `storagePreference`, `feature`, `component`, `manager`,
    /// `owner`; null removes a key that can be absent. A new name renames the folder of the item
    pub fn item_meta_set(&self, item_id: &str, change: &Value) -> CoreResult<ItemFound> {
        let mut found = self.item_for_write(item_id)?;
        if found.meta.is_locked {
            return Err(CoreError::invalid(format!("item {item_id} is locked; unlock it first")));
        }
        let empty = Map::new();
        let change = change.as_object().unwrap_or(&empty);
        let mut name_next: Option<String> = None;
        if let Some(name) = change.get("name") {
            let name = item::name_normalize(&text_of(Some(name)))?;
            if name != found.meta.name {
                if !name.is_empty() {
                    if let Some(other) = self.item_list()?.into_iter().find(|one| one.meta.name == name && one.meta.item_id != item_id) {
                        return Err(CoreError::invalid(format!("the name \"{name}\" is taken by item {}", other.meta.item_id)));
                    }
                }
                name_next = Some(name);
            }
        }
        let manager = match change.get("manager") {
            Some(value) => {
                let manager = item::manager_normalize(value)?;
                if let Some(one) = &manager {
                    self.manager_chain_check(item_id, one)?;
                }
                Some(manager)
            }
            None => None,
        };
        if let Some(name) = &name_next {
            let dir_name_own = item::item_dir_name_build(item_id, name);
            let dir_name = if found.group_path.is_empty() { dir_name_own } else { format!("{}/{dir_name_own}", found.group_path) };
            if dir_name != found.dir_name {
                let folder_abs = self.folder_get(&found.folder)?.path_abs.clone();
                let dir_next = group_dir(&folder_abs, &dir_name);
                if dir_next.exists() {
                    return Err(CoreError::invalid(format!("{dir_name} exists already")));
                }
                fs::rename(&found.item_dir, &dir_next)?;
                found.item_dir = dir_next;
                found.dir_name = dir_name;
            }
        }
        let change = change.clone();
        let meta = item::item_meta_edit(&found.item_dir, &move |meta: &mut ItemMeta| {
            if let Some(name) = &name_next {
                meta.name = name.clone();
            }
            if let Some(value) = change.get("lang") {
                meta.lang = crate::asset::lang::lang_normalize(&text_of(Some(value))).map_err(CoreError::invalid)?;
            }
            if let Some(value) = change.get("contentType") {
                let text = text_of(Some(value)).trim().to_string();
                meta.content_type = if text.is_empty() { "application/octet-stream".to_string() } else { text };
            }
            if let Some(value) = change.get("saveMode") {
                meta.save_mode = match value {
                    Value::Null => None,
                    other => Some(other.as_str().and_then(SaveMode::parse).ok_or_else(|| CoreError::invalid(format!("saveMode must be inPlace or newVersion, got {other}")))?),
                };
            }
            if let Some(value) = change.get("storagePreference") {
                meta.storage_preference = match text_of(Some(value)).as_str() {
                    "" => None,
                    "database" => Some("database".to_string()),
                    "objectStorage" => Some("objectStorage".to_string()),
                    other => return Err(CoreError::invalid(format!("storagePreference must be database, objectStorage or empty, got {other}"))),
                };
            }
            if let Some(value) = change.get("feature") {
                meta.feature = match value {
                    Value::Null => None,
                    Value::Object(map) if map.is_empty() => None,
                    Value::Object(_) => Some(value.clone()),
                    _ => return Err(CoreError::invalid("feature is a mapping of feature id to declaration, or null")),
                };
            }
            if let Some(value) = change.get("component") {
                meta.component = match value {
                    Value::Null => None,
                    Value::Object(map) => {
                        let name = text_of(map.get("name")).trim().to_string();
                        if name.is_empty() {
                            return Err(CoreError::invalid("component needs a name (the tag name of the component)"));
                        }
                        Some(json!({ "name": name }))
                    }
                    _ => return Err(CoreError::invalid("component must be a mapping { name }, or null to remove it")),
                };
            }
            if let Some(one) = &manager {
                meta.manager = one.clone();
            }
            if let Some(value) = change.get("owner") {
                meta.owner = item::owner_normalize(value)?;
            }
            Ok(())
        })?;
        Ok(self.refound(found, meta))
    }

    /// the folder of an item moved into other groups ('' the top), of its store folder or of
    /// another one; the groups it needs are made, the one it left is removed when empty
    pub fn item_move(&self, item_id: &str, group_path: &str, folder: Option<&str>, as_layer: Option<&str>) -> CoreResult<ItemFound> {
        let found = self.item_get(item_id)?;
        if found.meta.is_locked {
            return Err(CoreError::invalid(format!("item {item_id} is locked; unlock it first")));
        }
        let group_path = group_path_normalize(group_path)?;
        let folder_next = folder.unwrap_or(&found.folder).to_string();
        if group_path == found.group_path && folder_next == found.folder {
            return Ok(found);
        }
        self.folder_writable_check(&folder_next)?;
        self.folder_owner_place_check(&found.folder, as_layer, "moving an item")?;
        self.folder_owner_place_check(&folder_next, as_layer, "moving an item")?;
        let folder_to = self.folder_get(&folder_next)?.clone();
        self.place_storage_check(&folder_to, &group_path)?;
        let dir_name_own = found.dir_name.rsplit('/').next().unwrap_or(&found.dir_name).to_string();
        let dir_name_next = if group_path.is_empty() { dir_name_own } else { format!("{group_path}/{dir_name_own}") };
        let dir_next = group_dir(&folder_to.path_abs, &dir_name_next);
        if dir_next.exists() {
            return Err(CoreError::invalid(format!("{dir_name_next} exists already in {folder_next}")));
        }
        if let Some(parent) = dir_next.parent() {
            file::dir_make(parent)?;
        }
        dir_move(&found.item_dir, &dir_next)?;
        let place_text = |folder: &str, group: &str| if group.is_empty() { folder.to_string() } else { format!("{folder}/{group}") };
        let mut meta = found.meta.clone();
        let mut event = ItemEvent::new("move", &time_text_get(), None);
        event.place_from = Some(place_text(&found.folder, &found.group_path));
        event.place_to = Some(place_text(&folder_next, &group_path));
        meta.event_list.push(event);
        item::item_meta_write(&dir_next, &meta)?;
        if let Ok(folder_from) = self.folder_get(&found.folder) {
            group_empty_remove(&folder_from.path_abs, &found.group_path);
        }
        Ok(ItemFound { meta, folder: folder_next, dir_name: dir_name_next, group_path, item_dir: dir_next, folder_owner: folder_to.owner.clone() })
    }

    /// a group folder renamed or moved with every item inside; refused when the target exists or
    /// a locked item is inside
    pub fn group_move(&self, folder_path: &str, group_path_from: &str, group_path_to: &str, as_layer: Option<&str>) -> CoreResult<()> {
        let from = group_path_normalize(group_path_from)?;
        let to = group_path_normalize(group_path_to)?;
        if from.is_empty() || to.is_empty() {
            return Err(CoreError::invalid("a group is named by a path of folders inside the store folder"));
        }
        if from == to {
            return Ok(());
        }
        self.folder_writable_check(folder_path)?;
        self.folder_owner_place_check(folder_path, as_layer, "moving a group")?;
        let folder = self.folder_get(folder_path)?;
        self.place_storage_check(folder, &from)?;
        self.place_storage_check(folder, &to)?;
        for (dir_name, _, group_path) in item_place_list(&folder.path_abs) {
            if group_path != from && !group_path.starts_with(&format!("{from}/")) {
                continue;
            }
            if let Some(meta) = item::item_meta_read(&group_dir(&folder.path_abs, &dir_name))? {
                if meta.is_locked {
                    return Err(CoreError::invalid(format!("the item {} in the group is locked", meta.item_id)));
                }
            }
        }
        let dir_from = group_dir(&folder.path_abs, &from);
        let dir_to = group_dir(&folder.path_abs, &to);
        if !dir_from.exists() {
            return Ok(());
        }
        if dir_to.exists() {
            return Err(CoreError::invalid(format!("the group {to} exists already")));
        }
        if let Some(parent) = dir_to.parent() {
            file::dir_make(parent)?;
        }
        fs::rename(&dir_from, &dir_to)?;
        let parent: Vec<&str> = from.split('/').collect();
        group_empty_remove(&folder.path_abs, &parent[..parent.len() - 1].join("/"));
        Ok(())
    }

    /// The hard delete of the layer: the folder of an item removed with every version, backup and
    /// metadata file in it. react-doc's page never does this (it marks an item deleted, and
    /// "removing the files is a deliberate step taken outside the page"); it is the storage
    /// driver's `itemRemove`, offered here to an app that owns its items. A locked item refuses.
    pub fn item_purge(&self, item_id: &str, as_layer: Option<&str>) -> CoreResult<ItemFound> {
        let found = self.item_for_write(item_id)?;
        if found.meta.is_locked {
            return Err(CoreError::invalid(format!("item {item_id} is locked; unlock it first")));
        }
        self.folder_owner_place_check(&found.folder, as_layer, "removing an item")?;
        fs::remove_dir_all(&found.item_dir)?;
        if let Ok(folder) = self.folder_get(&found.folder) {
            group_empty_remove(&folder.path_abs, &found.group_path);
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("react-doc-core-store-{}-{}-{}", name, std::process::id(), crate::id::id_ms48_create()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn store_of(root: &Path) -> AssetStore {
        AssetStore::new(vec![
            AssetFolder { path: "~page:docs/.doc-page/asset".into(), path_abs: root.join("asset"), is_default: true, is_read_only: false, owner: None, doc_page_alias: "page".into() },
            AssetFolder {
                path: "~page:docs/.doc-page/object-frontend/w5j7ozoijzl--Shelf/item".into(),
                path_abs: root.join("object/item"),
                is_default: false,
                is_read_only: false,
                owner: Some(OwnerRef::new("frontend:w5j7ozoijzl")),
                doc_page_alias: "page".into(),
            },
        ])
    }

    #[test]
    fn items_are_found_by_id_wherever_their_folder_lies() {
        let root = scratch("find");
        let store = store_of(&root);
        let (a, _, is_created) = store.item_create(&ItemCreate { name: "hero image".into(), lang: "yaml".into(), ..Default::default() }, b"src: a.png\n").unwrap();
        assert!(is_created);
        assert_eq!(a.dir_name, format!("{}--hero image", a.meta.item_id));
        // a name the store has answers that item and creates nothing
        let (again, _, is_created) = store.item_create(&ItemCreate { name: "hero image".into(), lang: "md".into(), ..Default::default() }, b"x").unwrap();
        assert!(!is_created);
        assert_eq!(again.meta.item_id, a.meta.item_id);
        let (b, _, _) = store.item_create(&ItemCreate { lang: "md".into(), group_path: "ordering/form".into(), ..Default::default() }, b"# b\n").unwrap();
        assert_eq!(b.group_path, "ordering/form");
        assert_eq!(store.item_get(&b.meta.item_id).unwrap().dir_name, format!("ordering/form/{}", b.meta.item_id));
        assert_eq!(store.item_get_by_name("hero image").unwrap().meta.item_id, a.meta.item_id);
        assert_eq!(store.item_list().unwrap().len(), 2);
        assert_eq!(store.item_get("zzzzzzzzzzz").unwrap_err().code, crate::answer::CODE_NOT_FOUND);

        // renamed: its folder follows; a taken name is refused
        let renamed = store.item_meta_set(&b.meta.item_id, &json!({ "name": "order form", "saveMode": "newVersion" })).unwrap();
        assert_eq!(renamed.dir_name, format!("ordering/form/{}--order form", b.meta.item_id));
        assert_eq!(renamed.meta.save_mode, Some(SaveMode::NewVersion));
        assert!(store.item_meta_set(&b.meta.item_id, &json!({ "name": "hero image" })).is_err());

        // moved: the group it left goes when empty; the move is recorded
        let moved = store.item_move(&b.meta.item_id, "", None, None).unwrap();
        assert_eq!(moved.group_path, "");
        assert!(!root.join("asset/ordering").exists());
        let event = moved.meta.event_list.last().unwrap();
        assert_eq!((event.event_type.as_str(), event.place_from.as_deref(), event.place_to.as_deref()), ("move", Some("~page:docs/.doc-page/asset/ordering/form"), Some("~page:docs/.doc-page/asset")));

        // a folder an object owns takes an item only through its layer
        let owned = "~page:docs/.doc-page/object-frontend/w5j7ozoijzl--Shelf/item";
        let refused = store.item_create(&ItemCreate { lang: "yaml".into(), folder: owned.into(), ..Default::default() }, b"a: 1\n").unwrap_err();
        assert_eq!(refused.code, crate::answer::CODE_OWNED);
        let (c, _, _) = store.item_create(&ItemCreate { lang: "yaml".into(), folder: owned.into(), group_path: "main/book".into(), as_layer: Some("frontend".into()), owner: Some(OwnerRef::new("frontend:w5j7ozoijzl")), ..Default::default() }, b"a: 1\n").unwrap();
        assert_eq!(c.folder_owner, Some(OwnerRef::new("frontend:w5j7ozoijzl")));
        assert_eq!(c.to_value()["folderOwner"]["ref"], "frontend:w5j7ozoijzl");

        // a partition bound to another storage type is not entered
        fs::write(root.join("object/item/main").join(PARTITION_FILE_NAME), "storagePoint: file-pack\nstorageType: file-pack\n").unwrap();
        assert_eq!(store.item_get(&c.meta.item_id).unwrap_err().code, crate::answer::CODE_NOT_FOUND);
        let refused = store.item_create(&ItemCreate { lang: "yaml".into(), folder: owned.into(), group_path: "main/book".into(), as_layer: Some("frontend".into()), ..Default::default() }, b"a: 1\n").unwrap_err();
        assert_eq!(refused.code, crate::answer::CODE_STORAGE);
        fs::remove_file(root.join("object/item/main").join(PARTITION_FILE_NAME)).unwrap();

        // the hard delete
        store.item_purge(&c.meta.item_id, Some("frontend")).unwrap();
        assert!(!root.join("object/item/main").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn dependents_and_managers() {
        let root = scratch("depend");
        let store = store_of(&root);
        let (image, _, _) = store.item_create(&ItemCreate { content_type: "image/png".into(), file_ext: "png".into(), ..Default::default() }, &[1, 2, 3]).unwrap();
        let (card, _, _) = store
            .item_create(&ItemCreate { lang: "yaml".into(), dependency_list: vec![Dependency::Asset { item_id: image.meta.item_id.clone(), version_id: None }], ..Default::default() }, b"src: x\n")
            .unwrap();
        let dependents = store.dependent_list_get(&image.meta.item_id, "").unwrap();
        assert_eq!(dependents.len(), 1);
        assert_eq!(dependents[0].0, card.meta.item_id);
        let managed = store.item_meta_set(&image.meta.item_id, &json!({ "manager": { "ref": format!("asset:local/{}", card.meta.item_id), "role": "file" } })).unwrap();
        assert_eq!(managed.meta.manager.as_ref().unwrap().role.as_deref(), Some("file"));
        // no chain of managers turns back
        assert!(store.item_meta_set(&card.meta.item_id, &json!({ "manager": { "ref": format!("asset:local/{}", image.meta.item_id) } })).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
}

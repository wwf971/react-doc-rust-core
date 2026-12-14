//! The folder of a doc page (react-doc main/doc_page_impl_dir.md): its documents at the top, and
//! in `.doc-page/` everything the page manages for it. This module finds its entry, makes a
//! minimal doc page where there is none, and answers its types and its frontend objects.

use crate::answer::{CoreError, CoreResult};
use crate::asset::store::{AssetFolder, AssetStore};
use crate::asset::OwnerRef;
use crate::file;
use crate::object::entry::{object_ref_build, OBJECT_FOLDER_NAME, OBJECT_ITEM_FOLDER_NAME, OBJECT_META_NAME};
use crate::type_file::{TypeRegistry, TYPE_FILE_NAME};
use crate::yaml::{list_of, text_of, yaml_read, yaml_stringify};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const DOC_PAGE_FOLDER_NAME: &str = ".doc-page";
pub const ENTRY_FILE_NAME: &str = "entry.yaml";
pub const ASSET_FOLDER_NAME: &str = "asset";

/// What a doc page is made with when its folder has no entry yet.
#[derive(Debug, Clone, Default)]
pub struct DocPageInit {
    /// the name its files carry (`~alias/guide.md`); empty: the folder name
    pub alias: String,
    pub title: String,
    /// the packages it needs, by name (`packageList` of the entry)
    pub package_list: Vec<String>,
    /// the text of its home document `index.md`; empty: a line with its title
    pub home_text: String,
}

#[derive(Debug, Clone)]
pub struct DocPage {
    pub dir: PathBuf,
    /// its entry file; None for a folder that has none yet (objects are kept all the same)
    pub entry_file: Option<PathBuf>,
    pub alias: String,
    /// the alias of the root holding the folder of the doc page, in its source rules
    pub root_alias: String,
    /// a package served as a doc page: nothing of it is written
    pub is_read_only: bool,
    /// a write into a partition its type keeps out of git asks git whether it ignores the folder,
    /// and is refused when it does not (the page does; an app owning its data folder need not)
    pub is_git_ignore_checked: bool,
    type_text_list: Vec<(String, String)>,
}

/// the entry of a doc page named by its folder: the first match of the convention
pub fn entry_file_find(dir: &Path) -> CoreResult<Option<PathBuf>> {
    for folder in [dir.join(DOC_PAGE_FOLDER_NAME), dir.to_path_buf()] {
        let direct = folder.join(ENTRY_FILE_NAME);
        if direct.is_file() {
            return Ok(Some(direct));
        }
        let mut found: Vec<PathBuf> = match std::fs::read_dir(&folder) {
            Ok(read) => read
                .filter_map(|one| one.ok())
                .map(|one| one.path())
                .filter(|path| path.is_file() && path.file_name().and_then(|name| name.to_str()).map(|name| name.ends_with("-entry.yaml")).unwrap_or(false))
                .collect(),
            Err(_) => Vec::new(),
        };
        found.sort();
        match found.len() {
            0 => {}
            1 => return Ok(found.pop()),
            _ => return Err(CoreError::invalid(format!("{} holds several entries (xxx-entry.yaml): name one", folder.display()))),
        }
    }
    Ok(None)
}

fn folder_name_of(dir: &Path) -> String {
    dir.file_name().and_then(|one| one.to_str()).unwrap_or("doc").to_string()
}

impl DocPage {
    /// The doc page of a folder, with or without an entry: what an app keeping its objects needs.
    pub fn at(dir: impl AsRef<Path>) -> DocPage {
        let dir = dir.as_ref().to_path_buf();
        let entry_file = entry_file_find(&dir).ok().flatten();
        let alias = folder_name_of(&dir);
        let mut page = DocPage { dir, entry_file, alias: alias.clone(), root_alias: alias, is_read_only: false, is_git_ignore_checked: false, type_text_list: Vec::new() };
        page.root_alias = page.root_alias_read().unwrap_or_else(|| page.alias.clone());
        page
    }

    /// The doc page of a folder that has an entry.
    pub fn open(dir: impl AsRef<Path>) -> CoreResult<DocPage> {
        let page = DocPage::at(&dir);
        entry_file_find(&page.dir)?;
        if page.entry_file.is_none() {
            return Err(CoreError::not_found(format!("{} is no doc page: it has no entry (.doc-page/entry.yaml)", page.dir.display())));
        }
        Ok(page)
    }

    /// The doc page of a folder, made when the folder has no entry: the entry, its source rules,
    /// its side panel, a home document, and the `.gitignore` of what a run writes (what
    /// `react-doc init page` writes). What is there already is never written again.
    pub fn ensure(dir: impl AsRef<Path>, init: &DocPageInit) -> CoreResult<DocPage> {
        let dir = dir.as_ref().to_path_buf();
        if entry_file_find(&dir)?.is_none() {
            let alias = if init.alias.is_empty() { folder_name_of(&dir) } else { init.alias.clone() };
            let title = if init.title.is_empty() { alias.clone() } else { init.title.clone() };
            let meta_dir = dir.join(DOC_PAGE_FOLDER_NAME);
            let write = |path: PathBuf, text: String| -> CoreResult<()> { if path.exists() { Ok(()) } else { file::file_write_atomic(&path, text.as_bytes()) } };
            let mut entry = json!({
                "docEntry": { "title": title, "homeDoc": format!("~{alias}/index.md") },
                "source": { "file": "./source.yaml" },
                "sidePanelById": { "main": { "file": "./side-panel.yaml" } },
            });
            if !init.package_list.is_empty() {
                entry["packageList"] = Value::Array(init.package_list.iter().map(|name| json!({ "name": name })).collect());
            }
            write(dir.join("index.md"), if init.home_text.is_empty() { format!("# {title}\n") } else { init.home_text.clone() })?;
            write(
                meta_dir.join("source.yaml"),
                format!(
                    "# The source rules of the doc page (main/doc_page_impl_source.md): which files are its documents.\n# Paths are relative to this file, so \"..\" is the doc page folder.\n{}",
                    yaml_stringify(&json!({ "rules": [{ "action": "addFolder", "alias": alias, "path": "..", "collect": "recursive", "exclude": [".gitignore", ".DS_Store"] }] }))
                ),
            )?;
            write(
                meta_dir.join("side-panel.yaml"),
                format!(
                    "# The side panel of the doc page (main/doc_page_impl_side_panel.md)\n{}",
                    yaml_stringify(&json!({ "sidePanelById": { "main": { "tree": [{ "doc": format!("~{alias}/index.md"), "text": title }] } } }))
                ),
            )?;
            write(
                meta_dir.join(".gitignore"),
                "# What the page and a backend write into the metadata folder while they run\n# (main/doc_page_impl_dir.md): backups of the files rewritten, the state of the service runtime.\n*.bak\n*.tmp\nservice-kernel.yaml\nservice-backup/\nservice-infra/\ndoc-managed/*/.*.deleted\n".to_string(),
            )?;
            // the entry last: it is what makes the folder a doc page
            write(
                meta_dir.join(ENTRY_FILE_NAME),
                format!("# The entry of the doc page (main/doc_page_impl_dir.md): its documents beside .doc-page/,\n# its metadata and its managed folders inside it.\n{}", yaml_stringify(&entry)),
            )?;
            let mut page = DocPage::at(&dir);
            page.alias = alias;
            return Ok(page);
        }
        let mut page = DocPage::at(&dir);
        if !init.alias.is_empty() {
            page.alias = init.alias.clone();
        }
        Ok(page)
    }

    /// the alias of the root holding the doc page folder: the first `addFolder` rule of its source
    /// rules whose path is that folder
    fn root_alias_read(&self) -> Option<String> {
        let entry_file = self.entry_file.as_ref()?;
        let entry = yaml_read(entry_file).ok()??;
        let entry_dir = entry_file.parent()?.to_path_buf();
        let (rule_value, rule_dir) = match entry.get("source") {
            Some(Value::Object(map)) if map.contains_key("file") => {
                let source_file = entry_dir.join(text_of(map.get("file")));
                let content = yaml_read(&source_file).ok()??;
                (content.get("rules").cloned().unwrap_or(content), source_file.parent()?.to_path_buf())
            }
            Some(Value::Object(map)) => (map.get("rules").cloned().unwrap_or(Value::Null), entry_dir),
            Some(Value::Array(list)) => (Value::Array(list.clone()), entry_dir),
            _ => return None,
        };
        let dir = std::fs::canonicalize(&self.dir).ok()?;
        for rule in list_of(Some(&rule_value)) {
            if rule.get("action").and_then(Value::as_str) != Some("addFolder") {
                continue;
            }
            let alias = text_of(rule.get("alias"));
            let path = rule_dir.join(text_of(rule.get("path")));
            if !alias.is_empty() && std::fs::canonicalize(path).ok().as_ref() == Some(&dir) {
                return Some(alias);
            }
        }
        None
    }

    pub fn meta_dir(&self) -> PathBuf {
        self.dir.join(DOC_PAGE_FOLDER_NAME)
    }

    /// the folder holding the folders of its frontend objects
    pub fn object_root(&self) -> PathBuf {
        self.meta_dir().join(OBJECT_FOLDER_NAME)
    }

    /// a folder inside the doc page as the page names it: a source path `~{alias}:{root}/{path}`
    pub fn source_path_of(&self, path_abs: &Path) -> String {
        let relative = path_abs.strip_prefix(&self.dir).unwrap_or(path_abs);
        let text = relative.components().map(|one| one.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/");
        format!("~{}:{}/{}", self.alias, self.root_alias, text)
    }

    // ---------- types ----------

    /// the types of a `type.yaml` text the doc page does not hold itself: those of a package it
    /// imports, of the app writing its objects. `place`: what a problem says the text is
    pub fn type_text_add(&mut self, place: &str, text: &str) {
        if !self.type_text_list.iter().any(|one| one.0 == place) {
            self.type_text_list.push((place.to_string(), text.to_string()));
        }
    }

    /// the types of a `type.yaml` file outside the doc page (the folder of a package)
    pub fn type_file_add(&mut self, path: &Path) -> CoreResult<()> {
        let text = file::text_read(path)?;
        self.type_text_add(&path.display().to_string(), &text);
        Ok(())
    }

    /// the types the doc page knows: those of `.doc-page/type.yaml` (or what the entry names
    /// under `type`), those each object brings along, those added
    pub fn type_registry(&self) -> TypeRegistry {
        let mut registry = TypeRegistry::new();
        let meta_dir = self.meta_dir();
        let section = self.entry_file.as_ref().and_then(|file| yaml_read(file).ok().flatten()).and_then(|entry| entry.get("type").cloned());
        let entry_dir = self.entry_file.as_ref().and_then(|file| file.parent().map(Path::to_path_buf)).unwrap_or_else(|| meta_dir.clone());
        let section_add = |registry: &mut TypeRegistry, one: &Value| {
            if let Some(name) = one.get("file").and_then(Value::as_str) {
                registry.file_add(&entry_dir.join(name));
            } else if one.get("typeList").is_some() {
                registry.text_add(&yaml_stringify(one), "the entry");
            }
        };
        match &section {
            Some(Value::Bool(false)) => {}
            Some(Value::Array(list)) => list.iter().for_each(|one| section_add(&mut registry, one)),
            Some(one @ Value::Object(_)) => section_add(&mut registry, one),
            _ => registry.file_add(&meta_dir.join(TYPE_FILE_NAME)),
        }
        for name in file::dir_name_list(&self.object_root()) {
            registry.file_add(&self.object_root().join(name).join(TYPE_FILE_NAME));
        }
        for (place, text) in &self.type_text_list {
            registry.text_add(text, place);
        }
        registry
    }

    // ---------- the store ----------

    /// the store of the doc page: its asset folder (the default one), then the item folder of
    /// each of its objects, deleted ones too
    pub fn asset_store(&self) -> AssetStore {
        let asset_dir = self.meta_dir().join(ASSET_FOLDER_NAME);
        let mut folder_list = vec![AssetFolder {
            path: self.source_path_of(&asset_dir),
            path_abs: asset_dir,
            is_default: true,
            is_read_only: self.is_read_only,
            owner: None,
            doc_page_alias: self.alias.clone(),
        }];
        for name in file::dir_name_list(&self.object_root()) {
            let dir = self.object_root().join(&name);
            let Ok(Some(meta)) = yaml_read(&dir.join(OBJECT_META_NAME)) else { continue };
            let id = text_of(meta.get("id"));
            if id.is_empty() || crate::asset::item::item_id_from_dir_name(&name) != id {
                continue;
            }
            let item_dir = dir.join(OBJECT_ITEM_FOLDER_NAME);
            folder_list.push(AssetFolder {
                path: self.source_path_of(&item_dir),
                path_abs: item_dir,
                is_default: false,
                is_read_only: self.is_read_only,
                owner: Some(OwnerRef::new(object_ref_build(&id))),
                doc_page_alias: self.alias.clone(),
            });
        }
        AssetStore::new(folder_list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doc_page_is_made_once_and_found_again() {
        let dir = std::env::temp_dir().join(format!("react-doc-core-page-{}-{}", std::process::id(), crate::id::id_ms48_create())).join("my-doc");
        assert!(DocPage::open(&dir).is_err());
        let page = DocPage::ensure(&dir, &DocPageInit { alias: "workspace".into(), title: "My: workspace".into(), package_list: vec!["app-config".into()], ..Default::default() }).unwrap();
        assert_eq!((page.alias.as_str(), page.root_alias.as_str()), ("workspace", "workspace"));
        let entry = yaml_read(&dir.join(".doc-page/entry.yaml")).unwrap().unwrap();
        assert_eq!(entry["docEntry"]["title"], "My: workspace");
        assert_eq!(entry["packageList"][0]["name"], "app-config");
        assert!(dir.join("index.md").is_file());
        // again: nothing is written over
        std::fs::write(dir.join("index.md"), "# mine\n").unwrap();
        let again = DocPage::ensure(&dir, &DocPageInit { alias: "workspace".into(), ..Default::default() }).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("index.md")).unwrap(), "# mine\n");
        assert_eq!(again.root_alias, "workspace");
        assert_eq!(again.source_path_of(&dir.join(".doc-page/asset")), "~workspace:workspace/.doc-page/asset");
        assert_eq!(DocPage::open(&dir).unwrap().alias, "my-doc", "named by its folder where nothing names it");
        std::fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }
}

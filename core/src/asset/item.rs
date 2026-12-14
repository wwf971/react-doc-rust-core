//! One asset item of the storage type file-tree: a folder holding `item.yaml`, the bytes of each
//! version (`{versionId}.{fileExt}`) and the metadata of a version (`{versionId}.metadata.yaml`).
//! Every function here works on the folder of one item; where that folder lies is the store's.
//! What each write does is what `plugin/doc-asset-store.ts` of react-doc does (the same checks, the
//! same events, the same key order of the file).

use crate::answer::{CoreError, CoreResult};
use crate::asset::lang;
use crate::file;
use crate::id::{id_ms48_create_checked, id_ms48_is};
use crate::time::time_text_get;
use crate::yaml::{list_of, mapping_of, text_of, yaml_parse, yaml_stringify};
use serde_json::{json, Map, Value};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::{Path, PathBuf};

pub const ITEM_META_NAME: &str = "item.yaml";
pub const DIR_SEPARATOR: &str = "--";
pub const NAME_LENGTH_MAX: usize = 80;
pub const VERSION_ALIAS_LENGTH_MAX: usize = 64;

const EVENT_TYPE_LIST: [&str; 14] = [
    "create", "updateInPlace", "versionCreate", "checkout", "versionDelete", "metaSet", "delete", "restore", "lock", "unlock",
    "dependencySet", "versionMetadataSet", "versionAliasSet", "move",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    InPlace,
    NewVersion,
}

impl SaveMode {
    pub fn as_str(self) -> &'static str {
        match self {
            SaveMode::InPlace => "inPlace",
            SaveMode::NewVersion => "newVersion",
        }
    }
    pub fn parse(text: &str) -> Option<SaveMode> {
        match text {
            "inPlace" => Some(SaveMode::InPlace),
            "newVersion" => Some(SaveMode::NewVersion),
            _ => None,
        }
    }
}

/// `{ ref, role? }`: the object an item declares (`owner`), or the item managing it (`manager`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerRef {
    pub reference: String,
    pub role: Option<String>,
}

impl OwnerRef {
    pub fn new(reference: impl Into<String>) -> OwnerRef {
        OwnerRef { reference: reference.into(), role: None }
    }
    pub fn with_role(reference: impl Into<String>, role: impl Into<String>) -> OwnerRef {
        OwnerRef { reference: reference.into(), role: Some(role.into()) }
    }
    pub fn to_value(&self) -> Value {
        match &self.role {
            Some(role) => json!({ "ref": self.reference, "role": role }),
            None => json!({ "ref": self.reference }),
        }
    }
}

/// the owner of an item as a write gives it: `{ ref: {namespace}:{local}, role? }`
pub fn owner_normalize(value: &Value) -> CoreResult<Option<OwnerRef>> {
    if value.is_null() {
        return Ok(None);
    }
    let map = value.as_object().ok_or_else(|| CoreError::invalid("owner must be a mapping { ref, role? }, or null to remove it"))?;
    let reference = text_of(map.get("ref")).trim().to_string();
    let (namespace, local) = reference.split_once(':').unwrap_or(("", ""));
    let namespace_ok = namespace.chars().next().map(|one| one.is_ascii_alphabetic()).unwrap_or(false)
        && namespace.chars().all(|one| one.is_ascii_alphanumeric() || one == '.' || one == '-');
    if !namespace_ok || local.is_empty() {
        return Err(CoreError::invalid("owner.ref must be an item reference {namespace}:{local}"));
    }
    let role = text_of(map.get("role")).trim().to_string();
    Ok(Some(OwnerRef { reference, role: if role.is_empty() { None } else { Some(role) } }))
}

/// the item id a manager reference names: `asset:{store}/{itemId}`
pub fn manager_item_id_of(reference: &str) -> Option<&str> {
    let rest = reference.strip_prefix("asset:")?;
    let (store, item_id) = rest.split_once('/')?;
    let store_ok = !store.is_empty() && store.chars().all(|one| one.is_ascii_alphanumeric() || one == '_' || one == '-');
    let item_ok = !item_id.is_empty() && item_id.bytes().all(|one| one.is_ascii_digit() || one.is_ascii_lowercase());
    if store_ok && item_ok { Some(item_id) } else { None }
}

/// the manager of an item as a write gives it: `{ ref: asset:{store}/{itemId}, role? }`
pub fn manager_normalize(value: &Value) -> CoreResult<Option<OwnerRef>> {
    if value.is_null() {
        return Ok(None);
    }
    let map = value.as_object().ok_or_else(|| CoreError::invalid("manager must be a mapping { ref, role? }, or null to remove it"))?;
    let reference = text_of(map.get("ref")).trim().to_string();
    if manager_item_id_of(&reference).is_none() {
        return Err(CoreError::invalid("manager.ref names the managing item: asset:{store}/{itemId}"));
    }
    let role = text_of(map.get("role")).trim().to_string();
    let role_ok = role.chars().next().map(|one| one.is_ascii_alphabetic()).unwrap_or(true)
        && role.chars().all(|one| one.is_ascii_alphanumeric() || one == '_' || one == '-');
    if !role_ok {
        return Err(CoreError::invalid("manager.role is one word: letters, digits, \"_\" and \"-\""));
    }
    Ok(Some(OwnerRef { reference, role: if role.is_empty() { None } else { Some(role) } }))
}

/// what the data of a version depends on
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dependency {
    /// a file of the source, by its source path (`~page:root/...`)
    Source { path: String },
    /// another item of the store: its head, or one version of it
    Asset { item_id: String, version_id: Option<String> },
}

impl Dependency {
    pub fn to_value(&self) -> Value {
        match self {
            Dependency::Source { path } => json!({ "type": "source", "path": path }),
            Dependency::Asset { item_id, version_id: None } => json!({ "type": "asset", "itemId": item_id }),
            Dependency::Asset { item_id, version_id: Some(version_id) } => json!({ "type": "asset", "itemId": item_id, "versionId": version_id }),
        }
    }
}

pub fn dependency_normalize(value: &Value) -> CoreResult<Dependency> {
    let map = value.as_object().ok_or_else(|| CoreError::invalid("a dependency must be a mapping with a type"))?;
    match text_of(map.get("type")).as_str() {
        "source" => {
            let path = text_of(map.get("path")).trim().replace('\\', "/");
            // a source path names its root: ~root/... or ~page:root/...
            if !path.starts_with('~') || !path.contains('/') {
                return Err(CoreError::invalid(format!("a source dependency names a file by its source path (~page:root/...): {}", value.get("path").unwrap_or(&Value::Null))));
            }
            Ok(Dependency::Source { path })
        }
        "asset" => {
            let item_id = text_of(map.get("itemId"));
            if !id_ms48_is(&item_id) {
                return Err(CoreError::invalid(format!("an asset dependency names an item by id: {}", value.get("itemId").unwrap_or(&Value::Null))));
            }
            let version_id = text_of(map.get("versionId"));
            Ok(Dependency::Asset { item_id, version_id: if version_id.is_empty() || version_id == "head" { None } else { Some(version_id) } })
        }
        other => Err(CoreError::invalid(format!("unknown dependency type: {other:?} (source or asset)"))),
    }
}

/// a list of dependencies as a write gives it, each once
pub fn dependency_list_normalize(value: &Value) -> CoreResult<Vec<Dependency>> {
    let list = value.as_array().ok_or_else(|| CoreError::invalid("dependencyList must be a list"))?;
    let mut out: Vec<Dependency> = Vec::new();
    for one in list {
        let dependency = dependency_normalize(one)?;
        if !out.contains(&dependency) {
            out.push(dependency);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct VersionMeta {
    pub version_id: String,
    pub version_id_prev_list: Vec<String>,
    pub time: String,
    pub note: String,
    pub size: u64,
    pub hash: String,
    pub is_locked: bool,
    pub alias: Option<String>,
    pub dependency_list: Vec<Dependency>,
}

impl VersionMeta {
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("versionId".into(), json!(self.version_id));
        map.insert("versionIdPrevList".into(), json!(self.version_id_prev_list));
        map.insert("time".into(), json!(self.time));
        map.insert("note".into(), json!(self.note));
        map.insert("size".into(), json!(self.size));
        map.insert("hash".into(), json!(self.hash));
        map.insert("isLocked".into(), json!(self.is_locked));
        if let Some(alias) = &self.alias {
            map.insert("alias".into(), json!(alias));
        }
        map.insert("dependencyList".into(), Value::Array(self.dependency_list.iter().map(Dependency::to_value).collect()));
        Value::Object(map)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEvent {
    pub event_type: String,
    pub time: String,
    pub version_id: Option<String>,
    pub user_id: Option<String>,
    pub place_from: Option<String>,
    pub place_to: Option<String>,
}

impl ItemEvent {
    pub fn new(event_type: &str, time: &str, version_id: Option<&str>) -> ItemEvent {
        ItemEvent { event_type: event_type.to_string(), time: time.to_string(), version_id: version_id.map(str::to_string), user_id: None, place_from: None, place_to: None }
    }
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("eventType".into(), json!(self.event_type));
        map.insert("time".into(), json!(self.time));
        if let Some(one) = &self.version_id {
            map.insert("versionId".into(), json!(one));
        }
        if let Some(one) = &self.user_id {
            map.insert("userId".into(), json!(one));
        }
        if let Some(one) = &self.place_from {
            map.insert("placeFrom".into(), json!(one));
        }
        if let Some(one) = &self.place_to {
            map.insert("placeTo".into(), json!(one));
        }
        Value::Object(map)
    }
}

/// The metadata of an item, as `item.yaml` holds it. Where the item was found is not part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemMeta {
    pub item_id: String,
    pub name: String,
    pub lang: String,
    pub content_type: String,
    pub file_ext: String,
    /// `{ name }`: the component the data is for
    pub component: Option<Value>,
    pub owner: Option<OwnerRef>,
    pub manager: Option<OwnerRef>,
    pub save_mode: Option<SaveMode>,
    /// `database` or `objectStorage`
    pub storage_preference: Option<String>,
    /// the features the item turns on, kept as they are written
    pub feature: Option<Value>,
    pub version_id_head: String,
    pub is_deleted: bool,
    pub is_locked: bool,
    pub time_created: String,
    pub version_list: Vec<VersionMeta>,
    pub event_list: Vec<ItemEvent>,
}

impl ItemMeta {
    /// what `item.yaml` holds: one key order whatever order the keys were set in
    pub fn to_file_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("itemId".into(), json!(self.item_id));
        map.insert("name".into(), json!(self.name));
        map.insert("lang".into(), json!(self.lang));
        map.insert("contentType".into(), json!(self.content_type));
        map.insert("fileExt".into(), json!(self.file_ext));
        if let Some(one) = &self.component {
            map.insert("component".into(), one.clone());
        }
        if let Some(one) = &self.owner {
            map.insert("owner".into(), one.to_value());
        }
        if let Some(one) = &self.manager {
            map.insert("manager".into(), one.to_value());
        }
        if let Some(one) = self.save_mode {
            map.insert("saveMode".into(), json!(one.as_str()));
        }
        if let Some(one) = &self.storage_preference {
            map.insert("storagePreference".into(), json!(one));
        }
        if let Some(one) = &self.feature {
            map.insert("feature".into(), one.clone());
        }
        map.insert("versionIdHead".into(), json!(self.version_id_head));
        map.insert("isDeleted".into(), json!(self.is_deleted));
        map.insert("isLocked".into(), json!(self.is_locked));
        map.insert("timeCreated".into(), json!(self.time_created));
        map.insert("versionList".into(), Value::Array(self.version_list.iter().map(VersionMeta::to_value).collect()));
        map.insert("eventList".into(), Value::Array(self.event_list.iter().map(ItemEvent::to_value).collect()));
        Value::Object(map)
    }

    /// the metadata as a file holds it, every key taken as far as it can be (itemMetaNormalize)
    pub fn from_file_value(content: &Value, item_id: &str) -> ItemMeta {
        let lang_text = text_of(content.get("lang"));
        let time_created = text_of(content.get("timeCreated"));
        let mut event_list: Vec<ItemEvent> = list_of(content.get("eventList")).iter().filter_map(event_read).collect();
        if event_list.is_empty() {
            event_list.push(ItemEvent::new("create", &time_created, None));
        }
        let content_type = {
            let said = text_of(content.get("contentType"));
            if !said.is_empty() { said } else { lang::content_type_of_lang(&lang_text).unwrap_or("application/octet-stream").to_string() }
        };
        let version_list = list_of(content.get("versionList"))
            .iter()
            .map(|version| VersionMeta {
                version_id: text_of(version.get("versionId")),
                version_id_prev_list: list_of(version.get("versionIdPrevList")).iter().map(|one| text_of(Some(one))).collect(),
                time: text_of(version.get("time")),
                note: text_of(version.get("note")),
                size: version.get("size").and_then(Value::as_f64).filter(|one| one.is_finite() && *one >= 0.0).map(|one| one as u64).unwrap_or(0),
                hash: text_of(version.get("hash")),
                is_locked: version.get("isLocked") == Some(&Value::Bool(true)),
                alias: version.get("alias").and_then(Value::as_str).map(str::trim).filter(|one| !one.is_empty()).map(str::to_string),
                dependency_list: list_of(version.get("dependencyList")).iter().filter_map(|one| dependency_normalize(one).ok()).collect(),
            })
            .collect();
        let feature = mapping_of(content.get("feature")).filter(|map| !map.is_empty()).map(|map| Value::Object(map.clone()));
        let component = mapping_of(content.get("component"))
            .map(|map| text_of(map.get("name")).trim().to_string())
            .filter(|name| !name.is_empty())
            .map(|name| json!({ "name": name }));
        ItemMeta {
            item_id: item_id.to_string(),
            name: text_of(content.get("name")),
            lang: lang_text,
            content_type,
            file_ext: content.get("fileExt").filter(|one| !one.is_null()).map(|one| text_of(Some(one))).unwrap_or_else(|| "bin".to_string()),
            component,
            owner: content.get("owner").and_then(|one| owner_normalize(one).ok().flatten()),
            manager: content.get("manager").and_then(|one| manager_normalize(one).ok().flatten()).filter(|one| !one.reference.ends_with(&format!("/{item_id}"))),
            save_mode: content.get("saveMode").and_then(Value::as_str).and_then(SaveMode::parse),
            storage_preference: content.get("storagePreference").and_then(Value::as_str).filter(|one| *one == "database" || *one == "objectStorage").map(str::to_string),
            feature,
            version_id_head: text_of(content.get("versionIdHead")),
            is_deleted: content.get("isDeleted") == Some(&Value::Bool(true)),
            is_locked: content.get("isLocked") == Some(&Value::Bool(true)),
            time_created,
            version_list,
            event_list,
        }
    }

    pub fn save_mode_get(&self) -> SaveMode {
        self.save_mode.unwrap_or(SaveMode::InPlace)
    }

    pub fn version_get(&self, version_id: &str) -> CoreResult<&VersionMeta> {
        self.version_list
            .iter()
            .find(|one| one.version_id == version_id)
            .ok_or_else(|| CoreError::not_found(format!("version {version_id} not found in item {}", self.item_id)))
    }

    fn version_get_mut(&mut self, version_id: &str) -> CoreResult<&mut VersionMeta> {
        let item_id = self.item_id.clone();
        self.version_list
            .iter_mut()
            .find(|one| one.version_id == version_id)
            .ok_or_else(|| CoreError::not_found(format!("version {version_id} not found in item {item_id}")))
    }

    pub fn head(&self) -> CoreResult<&VersionMeta> {
        self.version_get(&self.version_id_head)
    }

    /// the id of the version a request names: `head` or `''` the head, an id, or an alias
    pub fn version_id_resolve(&self, said: &str) -> CoreResult<String> {
        let found = if said.is_empty() || said == "head" {
            self.version_id_head.clone()
        } else if self.version_list.iter().any(|one| one.version_id == said) {
            said.to_string()
        } else {
            self.version_list.iter().find(|one| one.alias.as_deref() == Some(said)).map(|one| one.version_id.clone()).unwrap_or_default()
        };
        if found.is_empty() || !self.version_list.iter().any(|one| one.version_id == found) {
            return Err(CoreError::not_found(format!("version {said} not found in item {}", self.item_id)));
        }
        Ok(found)
    }

    fn unlocked_check(&self) -> CoreResult<()> {
        if self.is_locked {
            return Err(CoreError::invalid(format!("item {} is locked; unlock it first", self.item_id)));
        }
        Ok(())
    }

    fn version_unlocked_check(&self, version_id: &str, action: &str) -> CoreResult<()> {
        if self.version_get(version_id)?.is_locked {
            return Err(CoreError::invalid(format!("version {version_id} is locked and cannot be {action}")));
        }
        Ok(())
    }
}

fn event_read(one: &Value) -> Option<ItemEvent> {
    let map = one.as_object()?;
    let event_type = text_of(map.get("eventType"));
    if !EVENT_TYPE_LIST.contains(&event_type.as_str()) {
        return None;
    }
    let text_opt = |key: &str| map.get(key).filter(|value| !value.is_null()).map(|value| text_of(Some(value))).filter(|text| !text.is_empty());
    Some(ItemEvent {
        event_type,
        time: text_of(map.get("time")),
        version_id: text_opt("versionId"),
        user_id: text_opt("userId"),
        place_from: map.get("placeFrom").and_then(Value::as_str).map(str::to_string),
        place_to: map.get("placeTo").and_then(Value::as_str).map(str::to_string),
    })
}

/// one version read: its bytes, and its text when the bytes are text
#[derive(Debug, Clone, PartialEq)]
pub struct VersionData {
    pub version_id: String,
    pub bytes: Vec<u8>,
    pub size: u64,
    pub hash: String,
    pub is_text: bool,
    pub text: Option<String>,
    /// the metadata of the version (`{versionId}.metadata.yaml`), `{}` when it has none
    pub metadata: Value,
}

impl VersionData {
    pub fn build(version_id: &str, bytes: Vec<u8>, metadata: Value) -> VersionData {
        let text = text_decode_try(&bytes);
        VersionData { version_id: version_id.to_string(), size: bytes.len() as u64, hash: bytes_hash_get(&bytes), is_text: text.is_some(), text, bytes, metadata }
    }
}

/// sha1 of the bytes, in hexadecimal
pub fn bytes_hash_get(bytes: &[u8]) -> String {
    let digest = Sha1::digest(bytes);
    digest.iter().map(|one| format!("{one:02x}")).collect()
}

/// the text of bytes that are valid utf-8 without a NUL character; None for anything else
pub fn text_decode_try(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('\u{0}') { None } else { Some(text.to_string()) }
}

/// a name as the store accepts it: trimmed, at most 80 characters, nothing a file name cannot hold
pub fn name_normalize(name_input: &str) -> CoreResult<String> {
    let name = name_input.trim();
    if name.is_empty() {
        return Ok(String::new());
    }
    if name.encode_utf16().count() > NAME_LENGTH_MAX {
        return Err(CoreError::invalid(format!("the name is longer than {NAME_LENGTH_MAX} characters")));
    }
    if name.contains(DIR_SEPARATOR) {
        return Err(CoreError::invalid(format!("the name cannot contain \"{DIR_SEPARATOR}\"")));
    }
    if name.chars().any(|one| "/\\:*?\"<>|".contains(one) || (one as u32) < 0x20) {
        return Err(CoreError::invalid("the name cannot contain / \\ : * ? \" < > | or control characters"));
    }
    if name.ends_with('.') {
        return Err(CoreError::invalid("the name cannot end with a dot"));
    }
    Ok(name.to_string())
}

/// what of a name can go in a folder name: a name in ASCII as it is; of any other, its ASCII parts
/// joined by "-" ('' when it has none)
pub fn dir_name_ascii_build(name: &str) -> String {
    let is_printable = |one: char| (' '..='~').contains(&one);
    if name.chars().all(is_printable) {
        return name.to_string();
    }
    let mut out = String::new();
    let mut is_gap = false;
    for one in name.chars() {
        if is_printable(one) {
            if is_gap {
                out.push('-');
                is_gap = false;
            }
            out.push(one);
        } else {
            is_gap = true;
        }
    }
    if is_gap {
        out.push('-');
    }
    out.trim_matches(|one: char| one == '-' || one == '.' || one.is_whitespace()).to_string()
}

/// the folder name of an item: `{itemId}--{name}`, `{itemId}` alone without a name
pub fn item_dir_name_build(item_id: &str, name: &str) -> String {
    let ascii = dir_name_ascii_build(name);
    if ascii.is_empty() { item_id.to_string() } else { format!("{item_id}{DIR_SEPARATOR}{ascii}") }
}

/// the id part of a folder name; '' when the folder is not an item's
pub fn item_id_from_dir_name(dir_name: &str) -> &str {
    let id = dir_name.split_once(DIR_SEPARATOR).map(|one| one.0).unwrap_or(dir_name);
    if id_ms48_is(id) { id } else { "" }
}

// ---------- the files of an item ----------

pub fn version_file_of(item_dir: &Path, version_id: &str, file_ext: &str) -> PathBuf {
    item_dir.join(format!("{version_id}.{file_ext}"))
}

fn version_metadata_file_of(item_dir: &Path, version_id: &str) -> PathBuf {
    item_dir.join(format!("{version_id}.metadata.yaml"))
}

/// the item of a folder; None when the folder holds no `item.yaml`
pub fn item_meta_read(item_dir: &Path) -> CoreResult<Option<ItemMeta>> {
    let file_path = item_dir.join(ITEM_META_NAME);
    if !file_path.is_file() {
        return Ok(None);
    }
    let content = yaml_parse(&file::text_read(&file_path)?).map_err(|error| CoreError::invalid(format!("{} does not parse: {}", file_path.display(), error.message)))?;
    let dir_name = item_dir.file_name().and_then(|one| one.to_str()).unwrap_or("");
    let item_id = match item_id_from_dir_name(dir_name) {
        "" => text_of(content.get("itemId")),
        id => id.to_string(),
    };
    Ok(Some(ItemMeta::from_file_value(&content, &item_id)))
}

pub fn item_meta_require(item_dir: &Path) -> CoreResult<ItemMeta> {
    item_meta_read(item_dir)?.ok_or_else(|| CoreError::not_found(format!("asset item not found: {}", item_dir.display())))
}

pub fn item_meta_write(item_dir: &Path, meta: &ItemMeta) -> CoreResult<()> {
    file::dir_make(item_dir)?;
    file::file_write_safe(&item_dir.join(ITEM_META_NAME), yaml_stringify(&meta.to_file_value()).as_bytes())
}

fn version_write(item_dir: &Path, meta: &ItemMeta, version_id: &str, data: &[u8]) -> CoreResult<()> {
    file::dir_make(item_dir)?;
    file::file_write_safe(&version_file_of(item_dir, version_id, &meta.file_ext), data)
}

pub fn version_metadata_read(item_dir: &Path, version_id: &str) -> Value {
    let file_path = version_metadata_file_of(item_dir, version_id);
    match crate::yaml::yaml_read(&file_path) {
        Ok(Some(Value::Object(map))) => Value::Object(map),
        _ => json!({}),
    }
}

/// the metadata of one version written; an empty mapping removes its file (kept as `.bak`)
fn version_metadata_write(item_dir: &Path, version_id: &str, metadata: &Value) -> CoreResult<()> {
    let file_path = version_metadata_file_of(item_dir, version_id);
    let is_empty = metadata.as_object().map(Map::is_empty).unwrap_or(true);
    if is_empty {
        if file_path.exists() {
            fs::copy(&file_path, file::bak_of(&file_path))?;
            fs::remove_file(&file_path)?;
        }
        return Ok(());
    }
    file::file_write_safe(&file_path, yaml_stringify(metadata).as_bytes())
}

pub fn version_metadata_normalize(value: &Value) -> CoreResult<Value> {
    if !value.is_object() {
        return Err(CoreError::invalid("versionMetadata must be a mapping"));
    }
    Ok(value.clone())
}

/// one version of an item: `said` is its id, `head` (or `''`), or its alias
pub fn version_data_read(item_dir: &Path, meta: &ItemMeta, said: &str) -> CoreResult<VersionData> {
    let version_id = meta.version_id_resolve(said)?;
    let file_path = version_file_of(item_dir, &version_id, &meta.file_ext);
    if !file_path.is_file() {
        return Err(CoreError::not_found(format!("the data of version {version_id} of item {} is missing ({})", meta.item_id, item_dir.display())));
    }
    Ok(VersionData::build(&version_id, file::bytes_read(&file_path)?, version_metadata_read(item_dir, &version_id)))
}

// ---------- the writes ----------

/// what a new item is made with (itemCreate of the store, without where it lies)
#[derive(Debug, Clone, Default)]
pub struct ItemNew {
    pub item_id: String,
    pub name: String,
    pub lang: String,
    pub content_type: String,
    pub file_ext: String,
    pub component: Option<Value>,
    pub owner: Option<OwnerRef>,
    pub manager: Option<OwnerRef>,
    pub save_mode: Option<SaveMode>,
    pub storage_preference: Option<String>,
    pub feature: Option<Value>,
    pub note: String,
    pub dependency_list: Vec<Dependency>,
    pub version_metadata: Option<Value>,
}

/// a new item with its first version, written into its folder
pub fn item_create(item_dir: &Path, input: &ItemNew, data: &[u8]) -> CoreResult<(ItemMeta, VersionData)> {
    if !id_ms48_is(&input.item_id) {
        return Err(CoreError::invalid(format!("not an item id: {}", input.item_id)));
    }
    if item_dir.join(ITEM_META_NAME).exists() {
        return Err(CoreError::invalid(format!("{} exists already", item_dir.display())));
    }
    let lang_text = lang::lang_normalize(&input.lang).map_err(CoreError::invalid)?;
    let file_ext = {
        let said = lang::file_ext_normalize(&input.file_ext);
        if !said.is_empty() { said } else { lang::file_ext_of_lang(&lang_text).unwrap_or("bin").to_string() }
    };
    let content_type = {
        let said = input.content_type.trim();
        if !said.is_empty() { said.to_string() } else { lang::content_type_of_lang(&lang_text).unwrap_or("application/octet-stream").to_string() }
    };
    if let Some(manager) = &input.manager {
        if manager.reference.ends_with(&format!("/{}", input.item_id)) {
            return Err(CoreError::invalid(format!("the item {} cannot be managed by {}: that would make it manage itself", input.item_id, manager.reference)));
        }
    }
    let version_metadata = match &input.version_metadata {
        Some(one) => version_metadata_normalize(one)?,
        None => json!({}),
    };
    let version_id = id_ms48_create_checked(&|id| id == input.item_id);
    let time = time_text_get();
    let meta = ItemMeta {
        item_id: input.item_id.clone(),
        name: input.name.clone(),
        lang: lang_text,
        content_type,
        file_ext,
        component: input.component.clone(),
        owner: input.owner.clone(),
        manager: input.manager.clone(),
        save_mode: input.save_mode,
        storage_preference: input.storage_preference.clone().filter(|one| !one.is_empty()),
        feature: input.feature.clone().filter(|one| one.as_object().map(|map| !map.is_empty()).unwrap_or(false)),
        version_id_head: version_id.clone(),
        is_deleted: false,
        is_locked: false,
        time_created: time.clone(),
        version_list: vec![VersionMeta {
            version_id: version_id.clone(),
            version_id_prev_list: Vec::new(),
            time: time.clone(),
            note: input.note.clone(),
            size: data.len() as u64,
            hash: bytes_hash_get(data),
            is_locked: false,
            alias: None,
            dependency_list: input.dependency_list.clone(),
        }],
        event_list: vec![ItemEvent::new("create", &time, Some(&version_id))],
    };
    version_write(item_dir, &meta, &version_id, data)?;
    version_metadata_write(item_dir, &version_id, &version_metadata)?;
    item_meta_write(item_dir, &meta)?;
    Ok((meta, VersionData::build(&version_id, data.to_vec(), version_metadata)))
}

/// a write of the head of an item (itemUpdate of the store)
#[derive(Debug, Clone, Default)]
pub struct ItemUpdate {
    /// the hash of the head the caller started from: a different head on disk refuses the write
    /// with code -2. None: the head as it is (a writer that is the only one)
    pub hash_base: Option<String>,
    /// None: the save mode of the item, in place when it says none
    pub mode: Option<SaveMode>,
    pub note: Option<String>,
    /// None: those of the version written over or made from are kept
    pub dependency_list: Option<Vec<Dependency>>,
    /// None: that of the version written over or made from is kept
    pub version_metadata: Option<Value>,
}

pub fn item_update(item_dir: &Path, input: &ItemUpdate, data: &[u8]) -> CoreResult<(ItemMeta, VersionData)> {
    let version_metadata_next = match &input.version_metadata {
        Some(one) => Some(version_metadata_normalize(one)?),
        None => None,
    };
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    if meta.is_deleted {
        return Err(CoreError::invalid("the item is deleted; restore it first"));
    }
    let mode = input.mode.unwrap_or_else(|| meta.save_mode_get());
    if mode == SaveMode::InPlace {
        meta.version_unlocked_check(&meta.version_id_head, "rewritten in place; save as a new version")?;
    }
    let head = version_data_read(item_dir, &meta, "head")?;
    if let Some(hash_base) = &input.hash_base {
        if &head.hash != hash_base {
            return Err(CoreError::changed("the asset changed since it was loaded; the update was not applied"));
        }
    }
    let time = time_text_get();
    let mut version_id = head.version_id.clone();
    let version_metadata = version_metadata_next.clone().unwrap_or_else(|| head.metadata.clone());
    if mode == SaveMode::NewVersion {
        version_id = id_ms48_create_checked(&|id| meta.version_list.iter().any(|one| one.version_id == id));
        let dependency_list = input.dependency_list.clone().unwrap_or_else(|| meta.version_get(&head.version_id).map(|one| one.dependency_list.clone()).unwrap_or_default());
        meta.version_list.push(VersionMeta {
            version_id: version_id.clone(),
            version_id_prev_list: vec![head.version_id.clone()],
            time: time.clone(),
            note: input.note.clone().unwrap_or_default(),
            size: data.len() as u64,
            hash: bytes_hash_get(data),
            is_locked: false,
            alias: None,
            dependency_list,
        });
        meta.version_id_head = version_id.clone();
        meta.event_list.push(ItemEvent::new("versionCreate", &time, Some(&version_id)));
    } else {
        let version_head = meta.version_get_mut(&head.version_id)?;
        version_head.size = data.len() as u64;
        version_head.hash = bytes_hash_get(data);
        if let Some(note) = &input.note {
            version_head.note = note.clone();
        }
        if let Some(list) = &input.dependency_list {
            version_head.dependency_list = list.clone();
        }
        meta.event_list.push(ItemEvent::new("updateInPlace", &time, Some(&version_id)));
    }
    version_write(item_dir, &meta, &version_id, data)?;
    // a new version always gets its own file; in place, the file is written only when the update names metadata
    if mode == SaveMode::NewVersion || version_metadata_next.is_some() {
        version_metadata_write(item_dir, &version_id, &version_metadata)?;
    }
    item_meta_write(item_dir, &meta)?;
    Ok((meta, VersionData::build(&version_id, data.to_vec(), version_metadata)))
}

/// soft delete: the folder and every version stay; the item reads as deleted until it is restored
pub fn item_delete(item_dir: &Path) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    meta.is_deleted = true;
    meta.event_list.push(ItemEvent::new("delete", &time_text_get(), None));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

pub fn item_restore(item_dir: &Path) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    meta.is_deleted = false;
    meta.event_list.push(ItemEvent::new("restore", &time_text_get(), None));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// the item lock: the one write a locked item accepts is its unlock
pub fn item_lock_set(item_dir: &Path, is_locked: bool) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    if meta.is_locked == is_locked {
        return Ok(meta);
    }
    meta.is_locked = is_locked;
    meta.event_list.push(ItemEvent::new(if is_locked { "lock" } else { "unlock" }, &time_text_get(), None));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// the head moved to one of the versions of the item
pub fn version_checkout(item_dir: &Path, said: &str) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    let version_id = meta.version_id_resolve(said)?;
    meta.version_id_head = version_id.clone();
    meta.event_list.push(ItemEvent::new("checkout", &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// a version removed with its files; never the head, the only one or a locked one. The versions
/// made from it name what it was made from, so the ancestry of every version left is kept
pub fn version_delete(item_dir: &Path, said: &str) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    if said.is_empty() || said == "head" {
        return Err(CoreError::invalid("the head version cannot be deleted; set another head first"));
    }
    let version_id = meta.version_id_resolve(said)?;
    let version = meta.version_get(&version_id)?.clone();
    meta.version_unlocked_check(&version_id, "deleted")?;
    if meta.version_id_head == version_id {
        return Err(CoreError::invalid("the head version cannot be deleted; set another head first"));
    }
    if meta.version_list.len() == 1 {
        return Err(CoreError::invalid("the only version of an item cannot be deleted; delete the item"));
    }
    meta.version_list.retain(|one| one.version_id != version_id);
    for one in meta.version_list.iter_mut() {
        if !one.version_id_prev_list.contains(&version_id) {
            continue;
        }
        let mut prev_list_next: Vec<String> = Vec::new();
        for prev_id in &one.version_id_prev_list {
            let replacement_list: Vec<String> = if *prev_id == version_id { version.version_id_prev_list.clone() } else { vec![prev_id.clone()] };
            for id in replacement_list {
                if !prev_list_next.contains(&id) {
                    prev_list_next.push(id);
                }
            }
        }
        one.version_id_prev_list = prev_list_next;
    }
    meta.event_list.push(ItemEvent::new("versionDelete", &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    let data_file = version_file_of(item_dir, &version_id, &meta.file_ext);
    let metadata_file = version_metadata_file_of(item_dir, &version_id);
    for one in [data_file.clone(), file::bak_of(&data_file), metadata_file.clone(), file::bak_of(&metadata_file)] {
        if one.exists() {
            fs::remove_file(&one)?;
        }
    }
    Ok(meta)
}

/// the lock of one version: a locked version is not rewritten in place and not removed
pub fn version_lock_set(item_dir: &Path, said: &str, is_locked: bool) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    let version_id = meta.version_id_resolve(said)?;
    let version = meta.version_get_mut(&version_id)?;
    if version.is_locked == is_locked {
        return Ok(meta);
    }
    version.is_locked = is_locked;
    meta.event_list.push(ItemEvent::new(if is_locked { "lock" } else { "unlock" }, &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// an alias as it may be given to a version (assetVersionAliasCheck): a text of 1 to 64 characters,
/// trimmed, naming one version of its item alone, never the id of a version and never `head`;
/// '' takes it away
pub fn version_alias_check(alias_input: &str, version_list: &[VersionMeta], version_id: &str) -> CoreResult<String> {
    let alias = alias_input.trim();
    if alias.is_empty() {
        return Ok(String::new());
    }
    if alias.encode_utf16().count() > VERSION_ALIAS_LENGTH_MAX {
        return Err(CoreError::invalid(format!("an alias is at most {VERSION_ALIAS_LENGTH_MAX} characters")));
    }
    if alias == "head" {
        return Err(CoreError::invalid("\"head\" names the head: it is no alias"));
    }
    if version_list.iter().any(|one| one.version_id == alias) {
        return Err(CoreError::invalid(format!("\"{alias}\" is the id of a version of the item")));
    }
    if let Some(holder) = version_list.iter().find(|one| one.alias.as_deref() == Some(alias) && one.version_id != version_id) {
        return Err(CoreError::invalid(format!("the alias \"{alias}\" names the version {} already", holder.version_id)));
    }
    Ok(alias.to_string())
}

/// the alias of one version given, changed, or taken away with ''
pub fn version_alias_set(item_dir: &Path, said: &str, alias_input: &str) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    let version_id = meta.version_id_resolve(said)?;
    let alias = version_alias_check(alias_input, &meta.version_list, &version_id)?;
    let version = meta.version_get_mut(&version_id)?;
    if version.alias.clone().unwrap_or_default() == alias {
        return Ok(meta);
    }
    version.alias = if alias.is_empty() { None } else { Some(alias) };
    meta.event_list.push(ItemEvent::new("versionAliasSet", &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// the dependencies of one version replaced
pub fn dependency_list_set(item_dir: &Path, said: &str, dependency_list: Vec<Dependency>) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    let version_id = meta.version_id_resolve(said)?;
    meta.version_get_mut(&version_id)?.dependency_list = dependency_list;
    meta.event_list.push(ItemEvent::new("dependencySet", &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

/// the metadata of one version replaced; an empty mapping removes it
pub fn version_metadata_set(item_dir: &Path, said: &str, metadata: &Value) -> CoreResult<(ItemMeta, VersionData)> {
    let metadata = version_metadata_normalize(metadata)?;
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    let version_id = meta.version_id_resolve(said)?;
    version_metadata_write(item_dir, &version_id, &metadata)?;
    meta.event_list.push(ItemEvent::new("versionMetadataSet", &time_text_get(), Some(&version_id)));
    item_meta_write(item_dir, &meta)?;
    let data = version_data_read(item_dir, &meta, &version_id)?;
    Ok((meta, data))
}

/// what of an item a person chooses, changed in its file with a `metaSet` event. The name is the
/// store's to change (it renames the folder and must be free in the store); `change` edits the rest
pub fn item_meta_edit(item_dir: &Path, change: &dyn Fn(&mut ItemMeta) -> CoreResult<()>) -> CoreResult<ItemMeta> {
    let mut meta = item_meta_require(item_dir)?;
    meta.unlocked_check()?;
    change(&mut meta)?;
    meta.event_list.push(ItemEvent::new("metaSet", &time_text_get(), None));
    item_meta_write(item_dir, &meta)?;
    Ok(meta)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("react-doc-core-item-{}-{}-{}", name, std::process::id(), crate::id::id_ms48_create()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn an_item_is_created_updated_and_keeps_its_history() {
        let root = scratch("history");
        let item_id = crate::id::id_ms48_create();
        let item_dir = root.join(&item_id);
        let (meta, version) = item_create(&item_dir, &ItemNew { item_id: item_id.clone(), lang: "yaml".into(), note: "first".into(), ..Default::default() }, b"a: 1\n").unwrap();
        assert_eq!(meta.file_ext, "yaml");
        assert_eq!(meta.content_type, "text/yaml");
        assert_eq!(version.hash, bytes_hash_get(b"a: 1\n"));
        assert_eq!(version.hash.len(), 40);
        assert_eq!(fs::read_to_string(item_dir.join(format!("{}.yaml", meta.version_id_head))).unwrap(), "a: 1\n");

        // in place: the version keeps its id, the bytes before are kept beside it
        let (meta_2, version_2) = item_update(&item_dir, &ItemUpdate { hash_base: Some(version.hash.clone()), ..Default::default() }, b"a: 2\n").unwrap();
        assert_eq!(meta_2.version_id_head, meta.version_id_head);
        assert_eq!(meta_2.version_list.len(), 1);
        assert_eq!(meta_2.event_list.last().unwrap().event_type, "updateInPlace");
        assert_eq!(fs::read_to_string(item_dir.join(format!("{}.yaml.bak", meta.version_id_head))).unwrap(), "a: 1\n");

        // a head that changed meanwhile refuses the write
        let refused = item_update(&item_dir, &ItemUpdate { hash_base: Some(version.hash.clone()), ..Default::default() }, b"a: 3\n").unwrap_err();
        assert_eq!(refused.code, crate::answer::CODE_CHANGED);

        // a new version becomes the head and names what it was made from
        let (meta_3, version_3) = item_update(&item_dir, &ItemUpdate { hash_base: Some(version_2.hash.clone()), mode: Some(SaveMode::NewVersion), note: Some("second".into()), ..Default::default() }, b"a: 3\n").unwrap();
        assert_eq!(meta_3.version_list.len(), 2);
        assert_eq!(meta_3.version_list[1].version_id_prev_list, vec![meta.version_id_head.clone()]);
        assert_eq!(meta_3.event_list.last().unwrap().event_type, "versionCreate");
        assert_eq!(version_3.text.as_deref(), Some("a: 3\n"));

        // read back from the file: the same item
        let read = item_meta_require(&item_dir).unwrap();
        assert_eq!(read, meta_3);
        assert_eq!(version_data_read(&item_dir, &read, &meta.version_id_head).unwrap().text.as_deref(), Some("a: 2\n"));

        // aliases, locks, checkout, removal
        let aliased = version_alias_set(&item_dir, &meta.version_id_head, " as sent ").unwrap();
        assert_eq!(aliased.version_list[0].alias.as_deref(), Some("as sent"));
        assert_eq!(aliased.version_id_resolve("as sent").unwrap(), meta.version_id_head);
        assert!(version_alias_set(&item_dir, "head", "as sent").is_err());
        assert!(version_alias_set(&item_dir, "head", "head").is_err());
        version_lock_set(&item_dir, "as sent", true).unwrap();
        assert!(version_delete(&item_dir, "as sent").is_err(), "a locked version is not removed");
        version_lock_set(&item_dir, "as sent", false).unwrap();
        assert!(version_delete(&item_dir, "head").is_err());
        let third = item_update(&item_dir, &ItemUpdate { mode: Some(SaveMode::NewVersion), ..Default::default() }, b"a: 4\n").unwrap().0;
        let removed = version_delete(&item_dir, &meta_3.version_id_head).unwrap();
        assert_eq!(removed.version_list.len(), 2);
        assert_eq!(removed.version_list[1].version_id_prev_list, vec![meta.version_id_head.clone()], "relinked to what the removed one was made from");
        assert!(!item_dir.join(format!("{}.yaml", meta_3.version_id_head)).exists());
        let moved = version_checkout(&item_dir, "as sent").unwrap();
        assert_eq!(moved.version_id_head, meta.version_id_head);
        assert_eq!(third.version_list.len(), 3);

        // the deletion mark and the item lock
        assert!(item_delete(&item_dir).unwrap().is_deleted);
        assert!(item_update(&item_dir, &ItemUpdate::default(), b"x").is_err());
        assert!(!item_restore(&item_dir).unwrap().is_deleted);
        item_lock_set(&item_dir, true).unwrap();
        assert!(item_delete(&item_dir).is_err());
        item_lock_set(&item_dir, false).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn bytes_are_kept_as_they_are() {
        let root = scratch("bytes");
        let item_id = crate::id::id_ms48_create();
        let item_dir = root.join(&item_id);
        let data = [0x89u8, b'P', b'N', b'G', 0, 1, 2, 255];
        let (meta, version) = item_create(&item_dir, &ItemNew { item_id, content_type: "image/png".into(), file_ext: "PNG".into(), ..Default::default() }, &data).unwrap();
        assert_eq!((meta.lang.as_str(), meta.file_ext.as_str(), meta.content_type.as_str()), ("", "png", "image/png"));
        assert!(!version.is_text);
        assert_eq!(version_data_read(&item_dir, &meta, "head").unwrap().bytes, data);
        assert_eq!(bytes_hash_get(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn names_and_folders() {
        assert_eq!(item_dir_name_build("w4okcncucnu", "hero image"), "w4okcncucnu--hero image");
        assert_eq!(item_dir_name_build("w4okcncucnu", ""), "w4okcncucnu");
        assert_eq!(item_dir_name_build("w4okcncucnu", "営業 report 2"), "w4okcncucnu--report 2");
        assert_eq!(item_dir_name_build("w4okcncucnu", "データベース移行"), "w4okcncucnu");
        assert_eq!(item_id_from_dir_name("w4okcncucnu--hero image"), "w4okcncucnu");
        assert_eq!(item_id_from_dir_name("Book"), "");
        assert!(name_normalize("a--b").is_err());
        assert!(name_normalize("a/b").is_err());
        assert!(name_normalize("a.").is_err());
        assert_eq!(name_normalize("  hero image ").unwrap(), "hero image");
    }
}

//! What an object says of itself in files, read and written as text: its entry asset, its item
//! lists, the paths indexing its items (src/lib/doc-object-frontend.js of react-doc).

use crate::type_file::{folder_word_is, TypePartition, TYPE_ROOT};
use crate::yaml::{list_of, text_of, yaml_parse, yaml_stringify};
use serde_json::{json, Map, Value};

pub const OBJECT_FOLDER_NAME: &str = "object-frontend";
pub const OBJECT_META_NAME: &str = "object.yaml";
pub const OBJECT_ITEM_FOLDER_NAME: &str = "item";
pub const OBJECT_LIST_NAME: &str = "item-list.yaml";
pub const OBJECT_NAMESPACE: &str = "frontend";
pub const OBJECT_ROLE_ENTRY: &str = "entry";
pub const ASSET_PATH_SEGMENT_LENGTH_MAX: usize = 80;
const ASSET_NAME_LENGTH_MAX: usize = 200;

pub fn object_ref_build(id: &str) -> String {
    format!("{OBJECT_NAMESPACE}:{id}")
}

/// the id of an object from its id or its reference (`frontend:{id}`, with or without an inner path)
pub fn object_id_of_ref(reference: &str) -> &str {
    let text = reference.strip_prefix("frontend:").unwrap_or(reference);
    text.split('#').next().unwrap_or(text)
}

/// One record of an item list: an item of the object under its key.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRecord {
    pub key: String,
    pub kind: String,
    pub item_id: String,
    /// for people; '' when it has none
    pub name: String,
    /// the paths indexing it, each unique in the object
    pub path_list: Vec<String>,
    /// the folder of the list recording it ('' the top of the item folder); None: the entry
    /// (an object without a folder of its own, or an entry written before item lists)
    pub list_group_path: Option<String>,
}

impl ItemRecord {
    /// a record as it is written: the keys in one order, a name and paths only when there are some
    pub fn to_file_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("key".into(), json!(self.key));
        map.insert("kind".into(), json!(self.kind));
        map.insert("itemId".into(), json!(self.item_id));
        if !self.name.is_empty() {
            map.insert("name".into(), json!(self.name));
        }
        if !self.path_list.is_empty() {
            map.insert("pathList".into(), json!(self.path_list));
        }
        Value::Object(map)
    }

    pub fn to_value(&self) -> Value {
        let mut value = self.to_file_value();
        value["listGroupPath"] = match &self.list_group_path {
            Some(one) => json!(one),
            None => Value::Null,
        };
        value
    }

    /// the first path of the record, '' when it has none
    pub fn path(&self) -> &str {
        self.path_list.first().map(String::as_str).unwrap_or("")
    }
}

/// What the entry asset of an object holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub type_id: String,
    pub description: String,
    /// the type's own: anything it keeps about the object as a whole
    pub metadata: Map<String, Value>,
    /// the records of an object without a folder of its own; empty for one keeping item lists
    pub asset_list: Vec<ItemRecord>,
}

/// the records `{ key, kind, itemId, name?, pathList? }` of a list, every one read as far as it can be
fn record_list_read(value: Option<&Value>, place: &str, problem_list: &mut Vec<String>) -> Vec<ItemRecord> {
    let mut out: Vec<ItemRecord> = Vec::new();
    let Some(value) = value.filter(|one| !one.is_null()) else { return out };
    let Some(list) = value.as_array() else {
        problem_list.push(format!("{place} is not a list"));
        return out;
    };
    for (index, item) in list.iter().enumerate() {
        let item_id = item.get("itemId").and_then(Value::as_str).unwrap_or("");
        if !item.is_object() || item_id.is_empty() {
            problem_list.push(format!("{place}[{index}] is not {{ key, kind, itemId }}"));
            continue;
        }
        let key = item.get("key").and_then(Value::as_str).filter(|one| !one.is_empty()).unwrap_or(item_id).to_string();
        if out.iter().any(|one| one.key == key) {
            problem_list.push(format!("{place}[{index}]: the key {key} is used twice; this one is left out"));
            continue;
        }
        let mut path_list: Vec<String> = Vec::new();
        for path_text in list_of(item.get("pathList")) {
            match asset_path_normalize(&text_of(Some(path_text))) {
                Ok(path) => {
                    if !path.is_empty() && !path_list.contains(&path) {
                        path_list.push(path);
                    }
                }
                Err(message) => problem_list.push(format!("{place}[{index}] ({key}): the path {path_text} is left out: {message}")),
            }
        }
        if item.get("pathList").map(|one| !one.is_array() && !one.is_null()).unwrap_or(false) {
            problem_list.push(format!("{place}[{index}] ({key}): pathList is a list of paths"));
        }
        out.push(ItemRecord {
            key,
            kind: item.get("kind").and_then(Value::as_str).unwrap_or("").to_string(),
            item_id: item_id.to_string(),
            name: item.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            path_list,
            list_group_path: None,
        });
    }
    out
}

/// `(entry, problems)` of the text of an entry asset, every key taken as far as it can be
pub fn entry_parse(text: &str) -> (Entry, Vec<String>) {
    let mut entry = Entry { name: String::new(), type_id: TYPE_ROOT.to_string(), description: String::new(), metadata: Map::new(), asset_list: Vec::new() };
    let content = match yaml_parse(text) {
        Ok(Value::Null) => json!({}),
        Ok(content) => content,
        Err(error) => return (entry, vec![format!("the entry asset does not parse: {}", error.message)]),
    };
    if !content.is_object() {
        return (entry, vec!["the entry asset holds no mapping".to_string()]);
    }
    let mut problem_list = Vec::new();
    entry.name = content.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    match content.get("type").and_then(Value::as_str).map(str::trim).filter(|one| !one.is_empty()) {
        Some(type_id) => entry.type_id = type_id.to_string(),
        None => problem_list.push(format!("the entry names no type; it is a {TYPE_ROOT}")),
    }
    entry.description = content.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    match content.get("metadata") {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => entry.metadata = map.clone(),
        Some(_) => problem_list.push("metadata is not a mapping".to_string()),
    }
    entry.asset_list = record_list_read(content.get("assetList"), "assetList", &mut problem_list);
    (entry, problem_list)
}

/// the text of an entry asset: written whole, the keys in one order
pub fn entry_text_build(entry: &Entry) -> String {
    let mut map = Map::new();
    map.insert("name".into(), json!(entry.name));
    map.insert("type".into(), json!(if entry.type_id.is_empty() { TYPE_ROOT } else { &entry.type_id }));
    map.insert("description".into(), json!(entry.description));
    if !entry.asset_list.is_empty() {
        map.insert("assetList".into(), Value::Array(entry.asset_list.iter().map(ItemRecord::to_file_value).collect()));
    }
    map.insert("metadata".into(), Value::Object(entry.metadata.clone()));
    yaml_stringify(&Value::Object(map))
}

/// `(records, problems)` of the text of an item list lying at `group_path` ('' the top)
pub fn list_parse(text: &str, group_path: &str) -> (Vec<ItemRecord>, Vec<String>) {
    let place = if group_path.is_empty() { OBJECT_LIST_NAME.to_string() } else { format!("{group_path}/{OBJECT_LIST_NAME}") };
    let content = match yaml_parse(text) {
        Ok(Value::Null) => json!({}),
        Ok(content) => content,
        Err(error) => return (Vec::new(), vec![format!("{place} does not parse: {}", error.message)]),
    };
    let Some(map) = content.as_object() else {
        return (Vec::new(), vec![format!("{place} holds a mapping {{ assetList }}")]);
    };
    let mut problem_list: Vec<String> = map.keys().filter(|key| key.as_str() != "assetList").map(|key| format!("{place}: unknown key \"{key}\" (known: assetList)")).collect();
    let record_list = record_list_read(map.get("assetList"), &place, &mut problem_list);
    (record_list, problem_list)
}

pub fn list_text_build(record_list: &[ItemRecord]) -> String {
    format!(
        "# the assets of the frontend object lying in this folder and below, down to a folder with an\n# {OBJECT_LIST_NAME} of its own: written by the page (doc_page_impl_obj_frontend.md#the-item-lists)\n{}",
        yaml_stringify(&json!({ "assetList": record_list.iter().map(ItemRecord::to_file_value).collect::<Vec<_>>() }))
    )
}

/// the list an item lying at `group_path` is recorded in: the nearest folder holding a list, from
/// its own folder up to the top of the item folder; with none, a list in the first folder of its
/// path (the top for an item at the top), never above it
pub fn list_group_path_get(list_group_path_list: &[String], group_path: &str) -> String {
    let part_list: Vec<&str> = group_path.split('/').filter(|one| !one.is_empty()).collect();
    for length in (0..=part_list.len()).rev() {
        let up = part_list[..length].join("/");
        if list_group_path_list.contains(&up) {
            return up;
        }
    }
    part_list.first().map(|one| one.to_string()).unwrap_or_default()
}

/// whether a list at `list_group_path` covers an item lying at `group_path`
pub fn list_covers(list_group_path: &str, group_path: &str) -> bool {
    list_group_path.is_empty() || group_path == list_group_path || group_path.starts_with(&format!("{list_group_path}/"))
}

/// the records of an object as one list, from the list in its entry and its item lists
/// (`(group_path, records)`), each with the list it is in. A key or an item listed twice keeps its
/// first record; the entry comes first, then the lists by their folder
pub fn record_list_merge(entry_list: &[ItemRecord], list_list: &[(String, Vec<ItemRecord>)]) -> (Vec<ItemRecord>, Vec<String>) {
    let mut out: Vec<ItemRecord> = Vec::new();
    let mut problem_list = Vec::new();
    let mut sorted: Vec<&(String, Vec<ItemRecord>)> = list_list.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut source_list: Vec<(Option<String>, &[ItemRecord], String)> = vec![(None, entry_list, "the entry".to_string())];
    for (group_path, record_list) in sorted {
        let place = if group_path.is_empty() { OBJECT_LIST_NAME.to_string() } else { format!("{group_path}/{OBJECT_LIST_NAME}") };
        source_list.push((Some(group_path.clone()), record_list.as_slice(), place));
    }
    for (list_group_path, record_list, place) in source_list {
        for record in record_list {
            if out.iter().any(|one| one.key == record.key) {
                problem_list.push(format!("{place}: the key {} is listed already; this record is left out", record.key));
                continue;
            }
            if out.iter().any(|one| one.item_id == record.item_id) {
                problem_list.push(format!("{place}: the item {} is listed already; this record is left out", record.item_id));
                continue;
            }
            out.push(ItemRecord { list_group_path: list_group_path.clone(), ..record.clone() });
        }
    }
    (out, problem_list)
}

/// a key unique among the records, from what is asked for (the kind and a number when nothing is
/// asked for); '' when the key asked for is taken
pub fn key_free(record_list: &[ItemRecord], key_wanted: &str, kind: &str) -> String {
    let is_taken = |key: &str| record_list.iter().any(|one| one.key == key);
    if !key_wanted.is_empty() {
        return if is_taken(key_wanted) { String::new() } else { key_wanted.to_string() };
    }
    let base = if !kind.is_empty() && folder_word_is(kind) { kind } else { "asset" };
    let mut index = 1;
    loop {
        let key = format!("{base}-{index}");
        if !is_taken(&key) {
            return key;
        }
        index += 1;
    }
}

/// The canonical form of a path of an item, from the root of the object ('' for an empty text), or
/// why it is none. A plain path is read as an os path is (`book//sci-fi/./dune/` is
/// `/book/sci-fi/dune`). A pattern (unordered groups `{a/b/}x`, choices `[a, b]`) is kept as it is
/// written, from the root: this core does not read the pattern grammar (doc/core_status.md).
pub fn asset_path_normalize(text_input: &str) -> Result<String, String> {
    let text = text_input.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    if text.chars().any(|one| "{}[],\\".contains(one)) {
        return Ok(if text.starts_with('/') { text.to_string() } else { format!("/{text}") });
    }
    let mut part_list: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part.trim() {
            "" | "." => {}
            ".." => {
                if part_list.pop().is_none() {
                    return Err("it goes above the root of the object".to_string());
                }
            }
            one => {
                if one.encode_utf16().count() > ASSET_PATH_SEGMENT_LENGTH_MAX {
                    return Err(format!("a name of a path is at most {ASSET_PATH_SEGMENT_LENGTH_MAX} characters"));
                }
                part_list.push(one);
            }
        }
    }
    if part_list.is_empty() {
        return Err("the root of the object names no asset".to_string());
    }
    Ok(format!("/{}", part_list.join("/")))
}

/// `(name, paths)` of an item as a write gives them: the name trimmed, the paths in their canonical
/// form, each once, none another item of the object (other than `key_own`) has
pub fn naming_read(record_list: &[ItemRecord], key_own: &str, name: &str, path_list: Option<&[String]>) -> Result<(String, Vec<String>), String> {
    let name = name.trim().to_string();
    if name.encode_utf16().count() > ASSET_NAME_LENGTH_MAX {
        return Err(format!("the name of an asset is at most {ASSET_NAME_LENGTH_MAX} characters"));
    }
    let mut out: Vec<String> = Vec::new();
    for path_text in path_list.unwrap_or(&[]) {
        let path = asset_path_normalize(path_text).map_err(|message| format!("the path {path_text:?}: {message}"))?;
        if path.is_empty() || out.contains(&path) {
            continue;
        }
        if let Some(owner) = record_list.iter().find(|one| one.key != key_own && one.path_list.contains(&path)) {
            return Err(format!("the path {path} is the path of {} already", if owner.name.is_empty() { &owner.key } else { &owner.name }));
        }
        out.push(path);
    }
    Ok((name, out))
}

/// the folder a write places an item in: `group_path_inside` inside the partition named; naming
/// none, the default partition of a type that declares some (a group path already starting with a
/// declared partition is taken as it is)
pub fn partition_group_path_build(partition_declared_list: Option<&Vec<TypePartition>>, partition: &str, group_path_inside: &str) -> Result<String, String> {
    let inside = group_path_inside.split('/').filter(|one| !one.is_empty()).collect::<Vec<_>>().join("/");
    if partition.is_empty() {
        let is_placed = partition_declared_list.map(|list| list.iter().any(|one| inside == one.id || inside.starts_with(&format!("{}/", one.id)))).unwrap_or(false);
        let partition_default = if is_placed { None } else { crate::type_file::partition_default_get(partition_declared_list) };
        return Ok(match partition_default {
            None => inside,
            Some(one) => if inside.is_empty() { one.id.clone() } else { format!("{}/{inside}", one.id) },
        });
    }
    if !folder_word_is(partition) {
        return Err(format!("a partition is a folder name: letters, digits, \"_\", \"-\" and \".\" ({partition:?})"));
    }
    if let Some(list) = partition_declared_list {
        if !list.iter().any(|one| one.id == partition) {
            return Err(format!("the type declares no partition {partition} (its partitions: {})", list.iter().map(|one| one.id.as_str()).collect::<Vec<_>>().join(", ")));
        }
    }
    Ok(if inside.is_empty() { partition.to_string() } else { format!("{partition}/{inside}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_is_read_and_written_whole() {
        let (entry, problem_list) = entry_parse("name: Reading list\ntype: example.reading-list\ndescription: the books\nmetadata: { order: [a, b] }\n");
        assert!(problem_list.is_empty());
        assert_eq!((entry.name.as_str(), entry.type_id.as_str()), ("Reading list", "example.reading-list"));
        assert_eq!(entry.metadata["order"], json!(["a", "b"]));
        let (again, _) = entry_parse(&entry_text_build(&entry));
        assert_eq!(again, entry);
        let (plain, problem_list) = entry_parse("name: x\n");
        assert_eq!(plain.type_id, TYPE_ROOT);
        assert_eq!(problem_list.len(), 1);
        assert_eq!(entry_parse("- a\n").1, ["the entry asset holds no mapping"]);
    }

    #[test]
    fn lists_record_the_items_below_them() {
        let (record_list, problem_list) = list_parse(
            "assetList:\n  - key: book-1\n    kind: book\n    itemId: w5j7pmxa7fw\n    name: Dune\n    pathList: [/book/sci-fi/dune, book//sci-fi/./dune/, /author/frank-herbert/dune]\n  - { key: book-2, kind: book, itemId: w5j7pmy0gul }\n  - { key: book-2, kind: book, itemId: w5j7pmy0gum }\n  - { kind: book }\nother: 1\n",
            "book",
        );
        assert_eq!(record_list.len(), 2);
        assert_eq!(record_list[0].path_list, ["/book/sci-fi/dune", "/author/frank-herbert/dune"]);
        assert_eq!(problem_list.len(), 3, "{problem_list:?}");
        let (again, _) = list_parse(&list_text_build(&record_list), "book");
        assert_eq!(again, record_list);

        let (merged, problem_list) = record_list_merge(&[], &[("real".into(), record_list.clone()), ("example".into(), vec![ItemRecord { key: "book-1".into(), kind: "book".into(), item_id: "w5j7pmxa7fx".into(), name: String::new(), path_list: vec![], list_group_path: None }])]);
        assert_eq!(merged.iter().map(|one| (one.item_id.as_str(), one.list_group_path.as_deref())).collect::<Vec<_>>(), [("w5j7pmxa7fx", Some("example")), ("w5j7pmy0gul", Some("real"))]);
        assert_eq!(problem_list.len(), 1);

        assert_eq!(list_group_path_get(&["real".into(), "real/book".into()], "real/book/deep"), "real/book");
        assert_eq!(list_group_path_get(&["real".into()], "playground/book"), "playground");
        assert_eq!(list_group_path_get(&["".into()], "playground/book"), "");
        assert_eq!(list_group_path_get(&[], ""), "");
        assert!(list_covers("real", "real/book") && !list_covers("real", "really"));
        assert_eq!(key_free(&merged, "", "book"), "book-3");
        assert_eq!(key_free(&merged, "book-1", "book"), "");
        assert_eq!(key_free(&merged, "", "a kind"), "asset-1");
    }

    #[test]
    fn paths_and_places() {
        assert_eq!(asset_path_normalize("book//sci-fi/./dune/").unwrap(), "/book/sci-fi/dune");
        assert_eq!(asset_path_normalize("/a/../b").unwrap(), "/b");
        assert!(asset_path_normalize("../a").is_err());
        assert!(asset_path_normalize("/").is_err());
        assert_eq!(asset_path_normalize("book/{sci-fi/frank-herbert/}dune").unwrap(), "/book/{sci-fi/frank-herbert/}dune");
        let partition_list = vec![
            TypePartition { id: "example".into(), label: "Example".into(), description: String::new(), is_git_ignored: false, is_default: false, storage_point: None },
            TypePartition { id: "real".into(), label: "real".into(), description: String::new(), is_git_ignored: true, is_default: true, storage_point: None },
        ];
        assert_eq!(partition_group_path_build(Some(&partition_list), "", "book").unwrap(), "real/book");
        assert_eq!(partition_group_path_build(Some(&partition_list), "", "example/book").unwrap(), "example/book");
        assert_eq!(partition_group_path_build(Some(&partition_list), "example", "").unwrap(), "example");
        assert!(partition_group_path_build(Some(&partition_list), "other", "").is_err());
        assert_eq!(partition_group_path_build(None, "", "book").unwrap(), "book");
        assert_eq!(partition_group_path_build(None, "any", "book").unwrap(), "any/book");
        assert_eq!(object_id_of_ref("frontend:w5j7ozoijzl#/book/dune"), "w5j7ozoijzl");
    }
}

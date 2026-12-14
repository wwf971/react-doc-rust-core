//! Types as far as frontend objects need them (react-doc main/doc_page_impl_type.md): the types a
//! `type.yaml` declares, which of them are below `frontend.object`, and of a type the partitions
//! and the kinds of data items it holds (its own, or those of its nearest ancestor that says).
//! Modes, portals and the schema of a kind's content are the page's and are kept unread.

use crate::yaml::{text_of, yaml_parse};
use serde_json::Value;
use std::path::Path;

pub const TYPE_ROOT: &str = "frontend.object";
pub const TYPE_FILE_NAME: &str = "type.yaml";
const TYPE_PREFIX_RESERVED_LIST: [&str; 9] = ["core", "doc", "docPage", "docDir", "asset", "service", "serviceTemplate", "serviceConfig", "frontend"];

#[derive(Debug, Clone, PartialEq)]
pub struct TypePartition {
    pub id: String,
    pub label: String,
    pub description: String,
    pub is_git_ignored: bool,
    pub is_default: bool,
    pub storage_point: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeKind {
    pub id: String,
    pub label: String,
    /// the folder its items go to inside a partition
    pub group_path: Option<String>,
    /// what one path of an item of the kind starts with
    pub path_prefix: Option<String>,
    /// made by the modes of the type alone: an item never comes in from elsewhere
    pub is_incoming_refused: bool,
    /// its id in the registry: `{type}.{name}` of the type declaring it
    pub kind_id: String,
    /// what an item of the kind is written as
    pub content: KindContent,
}

/// The content of a kind (doc_page_impl_type.md#kinds-of-data-items): its form, and what the form
/// allows. The schema of data is the page's to check, and is not read here.
#[derive(Debug, Clone, PartialEq)]
pub struct KindContent {
    /// `data`, `text`, `bytes`, `any`
    pub form: String,
    /// of data and text: the languages; None for a text of any language
    pub lang_list: Option<Vec<String>>,
    /// of bytes: media types (`image/png`, `image/*`), extensions, the most bytes
    pub media_type_list: Option<Vec<String>>,
    pub ext_list: Option<Vec<String>>,
    pub size_max: Option<u64>,
}

const KIND_DATA_LANG_LIST: [&str; 2] = ["yaml", "json"];

impl KindContent {
    pub fn any() -> KindContent {
        KindContent { form: "any".to_string(), lang_list: None, media_type_list: None, ext_list: None, size_max: None }
    }

    /// a content as written: the short form (data, text, bytes, any) or a mapping; any when absent
    /// or when it cannot be read
    pub fn read(value: Option<&Value>) -> KindContent {
        let data_lang_list = || Some(KIND_DATA_LANG_LIST.iter().map(|one| one.to_string()).collect::<Vec<_>>());
        match value {
            Some(Value::String(form)) if ["data", "text", "bytes", "any"].contains(&form.as_str()) => {
                KindContent { form: form.clone(), lang_list: if form == "data" { data_lang_list() } else { None }, ..KindContent::any() }
            }
            Some(Value::Object(map)) => {
                let has_bytes_key = ["mediaTypeList", "extList", "sizeMax"].iter().any(|key| map.contains_key(*key));
                let form = map.get("form").and_then(Value::as_str).map(str::to_string).or_else(|| if map.contains_key("schema") { Some("data".to_string()) } else if has_bytes_key { Some("bytes".to_string()) } else { None });
                let Some(form) = form.filter(|one| ["data", "text", "bytes", "any"].contains(&one.as_str())) else { return KindContent::any() };
                let mut content = KindContent { form: form.clone(), ..KindContent::any() };
                let lang_list: Option<Vec<String>> = map.get("langList").and_then(Value::as_array).map(|list| list.iter().map(|one| text_of(Some(one)).trim().to_string()).filter(|one| !one.is_empty()).collect());
                if form == "data" {
                    let known: Vec<String> = lang_list.unwrap_or_default().into_iter().filter(|one| KIND_DATA_LANG_LIST.contains(&one.as_str())).collect();
                    content.lang_list = if known.is_empty() { data_lang_list() } else { Some(known) };
                } else if form == "text" {
                    content.lang_list = lang_list.filter(|list| !list.is_empty());
                } else if form == "bytes" {
                    content.media_type_list = map.get("mediaTypeList").and_then(Value::as_array).map(|list| list.iter().map(|one| text_of(Some(one)).to_lowercase()).filter(|one| one.contains('/')).collect::<Vec<_>>()).filter(|list| !list.is_empty());
                    content.ext_list = map.get("extList").and_then(Value::as_array).map(|list| list.iter().map(|one| text_of(Some(one)).trim().trim_start_matches('.').to_lowercase()).filter(|one| !one.is_empty()).collect::<Vec<_>>()).filter(|list| !list.is_empty());
                    content.size_max = map.get("sizeMax").and_then(size_read);
                }
                content
            }
            _ => KindContent::any(),
        }
    }

    /// whether an item fits the form of the kind: '' when it does, else why not. What the item is
    /// written as: its language ('' for bytes), and of bytes their media type, extension and size
    pub fn check(&self, lang: &str, content_type: &str, file_ext: &str, size: Option<u64>) -> String {
        match self.form.as_str() {
            "data" => {
                let lang_list: Vec<String> = self.lang_list.clone().unwrap_or_else(|| KIND_DATA_LANG_LIST.iter().map(|one| one.to_string()).collect());
                if lang_list.iter().any(|one| one == lang) { String::new() } else { format!("it is data in {}, not {}", lang_list.join(" or "), if lang.is_empty() { "bytes" } else { lang }) }
            }
            "text" => {
                if lang.is_empty() {
                    return "it is a text, not bytes".to_string();
                }
                match &self.lang_list {
                    Some(list) if !list.iter().any(|one| one == lang) => format!("it is a text in {}, not {lang}", list.join(", ")),
                    _ => String::new(),
                }
            }
            "bytes" => {
                if !lang.is_empty() {
                    return format!("it is a file (bytes), not a text in {lang}");
                }
                let media_type = content_type.to_lowercase().split(';').next().unwrap_or("").trim().to_string();
                if let Some(list) = &self.media_type_list {
                    let is_one = list.iter().any(|pattern| if pattern.ends_with("/*") { media_type.starts_with(&pattern[..pattern.len() - 1]) } else { &media_type == pattern });
                    if !media_type.is_empty() && !is_one {
                        return format!("it is a file of {}, not {media_type}", list.join(", "));
                    }
                }
                let ext = file_ext.trim_start_matches('.').to_lowercase();
                if let Some(list) = &self.ext_list {
                    if !ext.is_empty() && !list.contains(&ext) {
                        return format!("it is a file {}, not .{ext}", list.iter().map(|one| format!(".{one}")).collect::<Vec<_>>().join(", "));
                    }
                }
                if let (Some(max), Some(size)) = (self.size_max, size) {
                    if size > max {
                        return format!("it is a file of at most {}, not {}", size_text(max), size_text(size));
                    }
                }
                String::new()
            }
            _ => String::new(),
        }
    }
}

/// 5MB -> 5242880; a number is bytes; None when it is no size
fn size_read(value: &Value) -> Option<u64> {
    if let Some(number) = value.as_f64() {
        return if number.is_finite() && number >= 0.0 { Some(number.floor() as u64) } else { None };
    }
    let text = value.as_str()?.trim().to_lowercase();
    let split = text.find(|one: char| !(one.is_ascii_digit() || one == '.')).unwrap_or(text.len());
    let number: f64 = text[..split].parse().ok()?;
    let unit = match text[split..].trim() {
        "" | "b" => 1.0,
        "kb" => 1024.0,
        "mb" => 1024.0 * 1024.0,
        "gb" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((number * unit).floor() as u64)
}

fn size_text(size: u64) -> String {
    let round = |value: f64| { let rounded = (value * 10.0).round() / 10.0; if rounded.fract() == 0.0 { format!("{}", rounded as u64) } else { format!("{rounded}") } };
    if size >= 1024 * 1024 {
        format!("{}MB", round(size as f64 / (1024.0 * 1024.0)))
    } else if size >= 1024 {
        format!("{}KB", round(size as f64 / 1024.0))
    } else {
        format!("{size}B")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeDeclared {
    pub id: String,
    pub label: String,
    pub description: String,
    pub extend_list: Vec<String>,
    pub kind_list: Option<Vec<TypeKind>>,
    pub partition_list: Option<Vec<TypePartition>>,
}

/// a type id: dotted, lowercase, `{prefix}.{name}`
pub fn type_id_is(id: &str) -> bool {
    let part_list: Vec<&str> = id.split('.').collect();
    if part_list.len() < 2 {
        return false;
    }
    part_list.iter().enumerate().all(|(index, part)| {
        let mut chars = part.chars();
        let first_ok = chars.next().map(|one| if index == 0 { one.is_ascii_lowercase() } else { one.is_ascii_lowercase() || one.is_ascii_digit() }).unwrap_or(false);
        first_ok && part.chars().all(|one| one.is_ascii_lowercase() || one.is_ascii_digit() || one == '-')
    })
}

/// a partition id, a key of an item: letters, digits, "_", "-" and ".", starting with a letter or digit
pub fn folder_word_is(text: &str) -> bool {
    text.chars().next().map(|one| one.is_ascii_alphanumeric()).unwrap_or(false) && text.chars().all(|one| one.is_ascii_alphanumeric() || one == '_' || one == '.' || one == '-')
}

fn partition_list_read(value: &Value, place: &str, problem_list: &mut Vec<String>) -> Vec<TypePartition> {
    let Some(list) = value.as_array() else {
        problem_list.push(format!("{place}: a list of partitions {{ id, label, description, isGitIgnored, isDefault, storagePoint }}"));
        return Vec::new();
    };
    let mut out: Vec<TypePartition> = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        if !item.is_object() || !folder_word_is(id) {
            problem_list.push(format!("{place}[{index}]: a partition is a mapping whose \"id\" is its folder: letters, digits, \"_\", \"-\" and \".\""));
            continue;
        }
        if out.iter().any(|one| one.id == id) {
            problem_list.push(format!("{place}[{index}]: the partition {id} is declared twice; this one is left out"));
            continue;
        }
        out.push(TypePartition {
            id: id.to_string(),
            label: item.get("label").and_then(Value::as_str).filter(|one| !one.is_empty()).unwrap_or(id).to_string(),
            description: item.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
            is_git_ignored: item.get("isGitIgnored") == Some(&Value::Bool(true)),
            is_default: item.get("isDefault") == Some(&Value::Bool(true)),
            storage_point: item.get("storagePoint").and_then(Value::as_str).filter(|one| !one.is_empty()).map(str::to_string),
        });
    }
    out
}

fn kind_list_read(value: &Value, type_id: &str, place: &str, problem_list: &mut Vec<String>) -> Vec<TypeKind> {
    let Some(list) = value.as_array() else {
        problem_list.push(format!("{place}: a list of kinds {{ id, label, content, groupPath, pathPrefix }}"));
        return Vec::new();
    };
    let mut out: Vec<TypeKind> = Vec::new();
    for (index, item) in list.iter().enumerate() {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        if !item.is_object() || id.is_empty() {
            problem_list.push(format!("{place}[{index}]: a kind is a mapping with an \"id\""));
            continue;
        }
        if out.iter().any(|one| one.id == id) {
            problem_list.push(format!("{place}[{index}]: the kind {id} is declared twice; this one is left out"));
            continue;
        }
        // a kind another type declares is named by its id there; one left out of what the object holds
        let kind_ref = item.get("kind").and_then(Value::as_str);
        if kind_ref.is_none() && item.get("isHeld") == Some(&Value::Bool(false)) {
            continue;
        }
        out.push(TypeKind {
            id: id.to_string(),
            label: item.get("label").and_then(Value::as_str).filter(|one| !one.is_empty()).unwrap_or(id).to_string(),
            group_path: item.get("groupPath").and_then(Value::as_str).filter(|one| !one.is_empty()).map(str::to_string),
            path_prefix: item.get("pathPrefix").and_then(Value::as_str).filter(|one| !one.is_empty()).map(str::to_string),
            is_incoming_refused: item.get("isIncomingRefused") == Some(&Value::Bool(true)),
            kind_id: kind_ref.map(str::to_string).unwrap_or_else(|| format!("{type_id}.{id}")),
            content: if kind_ref.is_some() { KindContent::any() } else { KindContent::read(item.get("content")) },
        });
    }
    out
}

/// The types a doc page knows: those of its files, of its objects, of its packages.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypeRegistry {
    pub type_list: Vec<TypeDeclared>,
    pub problem_list: Vec<String>,
}

impl TypeRegistry {
    pub fn new() -> TypeRegistry {
        TypeRegistry::default()
    }

    /// the types of a `type.yaml` text added; a type declared already keeps its first declaration.
    /// `place`: what a problem says the text is
    pub fn text_add(&mut self, text: &str, place: &str) {
        let content = match yaml_parse(text) {
            Ok(content) => content,
            Err(error) => {
                self.problem_list.push(format!("{place} does not parse: {}", error.message));
                return;
            }
        };
        if content.is_null() {
            return;
        }
        let Some(list) = content.get("typeList").and_then(Value::as_array) else {
            self.problem_list.push(format!("{place}: holds a mapping {{ typeList }}"));
            return;
        };
        for (index, item) in list.iter().enumerate() {
            let place_one = format!("{place}: typeList[{index}]");
            let id = text_of(item.get("id"));
            if !item.is_object() || !type_id_is(&id) {
                self.problem_list.push(format!("{place_one}: \"id\" is dotted, lowercase: {{prefix}}.{{name}} (example.reading-list)"));
                continue;
            }
            let prefix = id.split('.').next().unwrap_or("");
            if TYPE_PREFIX_RESERVED_LIST.contains(&prefix) {
                self.problem_list.push(format!("{place_one}: the prefix \"{prefix}\" of {id} is the page's own; choose a prefix of your own"));
                continue;
            }
            if self.type_list.iter().any(|one| one.id == id) {
                continue;
            }
            let is_relation = item.get("kind").and_then(Value::as_str) == Some("relation");
            let kind_value = item.get("kindList");
            let is_of_frontend = item.get("modeList").is_some() || kind_value.is_some() || item.get("partitionList").is_some() || item.get("portalList").is_some();
            let extend_default = if is_relation { "core.relation" } else if is_of_frontend { TYPE_ROOT } else { "core.object" };
            let mut problem_list = Vec::new();
            let declared = TypeDeclared {
                label: item.get("label").and_then(Value::as_str).filter(|one| !one.is_empty()).unwrap_or(&id).to_string(),
                description: item.get("description").and_then(Value::as_str).unwrap_or("").to_string(),
                extend_list: match item.get("extendList").and_then(Value::as_array) {
                    Some(list) => list.iter().map(|one| text_of(Some(one))).collect(),
                    None => vec![extend_default.to_string()],
                },
                kind_list: kind_value.map(|value| kind_list_read(value, &id, &format!("{place_one}.kindList"), &mut problem_list)),
                partition_list: item.get("partitionList").map(|value| partition_list_read(value, &format!("{place_one}.partitionList"), &mut problem_list)),
                id,
            };
            self.problem_list.append(&mut problem_list);
            self.type_list.push(declared);
        }
    }

    /// the types of a `type.yaml` file added; a file that is not there adds nothing
    pub fn file_add(&mut self, path: &Path) {
        if let Ok(text) = std::fs::read_to_string(path) {
            self.text_add(&text, &path.display().to_string());
        }
    }

    pub fn type_get(&self, type_id: &str) -> Option<&TypeDeclared> {
        self.type_list.iter().find(|one| one.id == type_id)
    }

    /// whether a type is `frontend.object` or declared below it
    pub fn is_frontend(&self, type_id: &str) -> bool {
        fn visit(registry: &TypeRegistry, type_id: &str, seen: &mut Vec<String>) -> bool {
            if type_id == TYPE_ROOT {
                return true;
            }
            if seen.iter().any(|one| one == type_id) {
                return false;
            }
            seen.push(type_id.to_string());
            match registry.type_get(type_id) {
                Some(one) => one.extend_list.iter().any(|parent| visit(registry, parent, seen)),
                None => false,
            }
        }
        visit(self, type_id, &mut Vec::new())
    }

    fn resolve<'a, T>(&'a self, type_id: &str, pick: impl Fn(&'a TypeDeclared) -> Option<&'a Vec<T>>) -> Option<&'a Vec<T>> {
        let mut visited: Vec<String> = Vec::new();
        let mut queue: Vec<String> = vec![type_id.to_string()];
        while !queue.is_empty() {
            let id = queue.remove(0);
            if visited.contains(&id) {
                continue;
            }
            visited.push(id.clone());
            let Some(one) = self.type_get(&id) else { continue };
            if let Some(list) = pick(one) {
                return Some(list);
            }
            queue.extend(one.extend_list.iter().cloned());
        }
        None
    }

    /// the partitions a type declares, or its nearest ancestor that declares some; None when none says
    pub fn partition_list_resolve(&self, type_id: &str) -> Option<&Vec<TypePartition>> {
        self.resolve(type_id, |one| one.partition_list.as_ref())
    }

    /// the kinds of data items a type holds, or its nearest ancestor's; None when none says. A
    /// kind another type declares (`{ id, kind: {type}.{name} }`) has the content declared there
    pub fn kind_list_resolve(&self, type_id: &str) -> Option<Vec<TypeKind>> {
        let list = self.resolve(type_id, |one| one.kind_list.as_ref())?;
        Some(
            list.iter()
                .map(|kind| {
                    let declared = self.type_list.iter().filter_map(|one| one.kind_list.as_ref()).flatten().find(|one| one.kind_id == kind.kind_id && one.content.form != "any");
                    match declared {
                        Some(declared) if kind.content.form == "any" => TypeKind { content: declared.content.clone(), ..kind.clone() },
                        _ => kind.clone(),
                    }
                })
                .collect(),
        )
    }
}

/// the partition a write naming none goes to: the one declared `isDefault`, else the first
pub fn partition_default_get(partition_list: Option<&Vec<TypePartition>>) -> Option<&TypePartition> {
    let list = partition_list?;
    list.iter().find(|one| one.is_default).or_else(|| list.first())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_say_their_partitions_and_kinds() {
        let mut registry = TypeRegistry::new();
        registry.text_add(
            "typeList:\n  - id: demo.shelf\n    label: Shelf\n    partitionList:\n      - { id: example, label: Example }\n      - { id: real, isGitIgnored: true, isDefault: true }\n    kindList:\n      - { id: book, groupPath: book, pathPrefix: /book/, content: { form: data, langList: [yaml] } }\n      - { id: cover, isIncomingRefused: true }\n  - id: demo.shelf-special\n    extendList: [demo.shelf]\n  - id: core.taken\n  - id: demo.plain\n",
            "type.yaml",
        );
        assert_eq!(registry.type_list.iter().map(|one| one.id.as_str()).collect::<Vec<_>>(), ["demo.shelf", "demo.shelf-special", "demo.plain"]);
        assert!(registry.problem_list.iter().any(|one| one.contains("the prefix \"core\"")));
        assert!(registry.is_frontend("demo.shelf-special"));
        assert!(registry.is_frontend(TYPE_ROOT));
        assert!(!registry.is_frontend("demo.plain"), "nothing of a frontend object: below core.object");
        assert!(!registry.is_frontend("demo.unknown"));
        let partition_list = registry.partition_list_resolve("demo.shelf-special");
        assert_eq!(partition_default_get(partition_list).unwrap().id, "real");
        let kind_list = registry.kind_list_resolve("demo.shelf-special").unwrap();
        assert_eq!(kind_list[0].group_path.as_deref(), Some("book"));
        assert_eq!(kind_list[0].content.lang_list.as_deref(), Some(&["yaml".to_string()][..]));
        assert_eq!(kind_list[0].kind_id, "demo.shelf.book");
        assert_eq!(kind_list[0].content.check("md", "", "", None), "it is data in yaml, not md");
        assert_eq!(kind_list[0].content.check("", "", "", None), "it is data in yaml, not bytes");
        let cover = KindContent::read(Some(&serde_json::json!({ "mediaTypeList": ["image/*"], "extList": [".PNG"], "sizeMax": "1KB" })));
        assert_eq!(cover.form, "bytes");
        assert_eq!(cover.check("yaml", "", "", None), "it is a file (bytes), not a text in yaml");
        assert_eq!(cover.check("", "text/plain", "png", None), "it is a file of image/*, not text/plain");
        assert_eq!(cover.check("", "image/png", "jpg", None), "it is a file .png, not .jpg");
        assert_eq!(cover.check("", "image/png", "png", Some(2048)), "it is a file of at most 1KB, not 2KB");
        assert_eq!(cover.check("", "image/png", "png", Some(10)), "");
        assert!(kind_list[1].is_incoming_refused);
        assert!(registry.kind_list_resolve(TYPE_ROOT).is_none());
        assert!(type_id_is("example.reading-list") && !type_id_is("Example.x") && !type_id_is("plain"));
    }
}

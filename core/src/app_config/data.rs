//! The config layers of an app, stacked (`AppConfigData.js` of the package app-config). Pure: no
//! store, no files.
//!
//!   a layer      one item of kind config-layer: { label, order, isDisabled, value: nested mapping }
//!   a declare    one item of kind config-declare: { app, keyList: [{ key (dotted), type, default,
//!                label?, description?, valueList?, min?, max? }] }
//!   the stack    partitions in their order, layers in a partition by order then key; a later layer
//!                wins; a value is taken only for a declared key, of its type

use serde_json::{json, Map, Value};

pub const APP_CONFIG_TYPE_ID: &str = "app-config.config";
pub const APP_CONFIG_KIND_LAYER: &str = "config-layer";
pub const APP_CONFIG_KIND_DECLARE: &str = "config-declare";
pub const APP_CONFIG_VALUE_TYPE_LIST: [&str; 5] = ["boolean", "number", "string", "enum", "string-list"];
/// the layer a write makes when the default partition has none
pub const LAYER_FIRST_NAME: &str = "main";
pub const LAYER_FIRST_PARTITION: &str = "local";
pub const LAYER_FIRST_LABEL: &str = "Local";

/// The types of the package app-config as far as a writer needs them: the partitions and the kinds
/// of `app-config.config` (`package/app-config/type.yaml`; its modes are the page's).
pub const APP_CONFIG_TYPE_TEXT: &str = "typeList:
  - id: app-config.config
    label: App config
    description: the settings of an app as config layers, stacked into the final config; each value said with the layer it came from
    partitionList:
      - { id: shared, label: Shared, description: \"layers kept with the workspace, tracked by git\" }
      - { id: local, label: Local, description: \"layers of this checkout or machine, kept out of git\", isGitIgnored: true, isDefault: true }
    kindList:
      - { id: config-layer, label: Config layer, content: { form: data, langList: [yaml] }, pathPrefix: /layer/, groupPath: layer }
      - { id: config-declare, label: Declared keys, content: { form: data, langList: [yaml] }, pathPrefix: /declare/, groupPath: declare }
";

pub fn layer_key_build(partition: &str, name: &str) -> String {
    format!("{partition}.{name}")
}
pub fn layer_path_build(partition: &str, name: &str) -> String {
    format!("/layer/{partition}/{name}")
}
pub fn declare_key_build(app: &str) -> String {
    format!("declare.{app}")
}

fn is_unset(value: Option<&Value>) -> bool {
    matches!(value, None | Some(Value::Null))
}

fn number_of(value: &Value) -> Option<f64> {
    value.as_f64().filter(|one| one.is_finite())
}

/// two plain values the same, a number by what it counts (1 is 1.0)
fn value_is_same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => a.as_f64() == b.as_f64(),
        _ => a == b,
    }
}

/// One layer as the stack takes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigLayer {
    /// its record key: `{partition}.{name}`
    pub key: String,
    pub partition: String,
    pub label: String,
    pub order: f64,
    pub is_disabled: bool,
    pub value: Map<String, Value>,
    /// '' or why its data is not a layer
    pub message: String,
}

impl ConfigLayer {
    /// a layer from its data: every key taken as far as it can be
    pub fn parse(key: &str, partition: &str, data: &Value) -> ConfigLayer {
        let mut message = String::new();
        if !data.is_null() && !data.is_object() {
            message = "a layer is a mapping".to_string();
        }
        let value = data.get("value");
        if message.is_empty() && !is_unset(value) && !value.map(Value::is_object).unwrap_or(false) {
            message = "the value of a layer is a mapping".to_string();
        }
        ConfigLayer {
            key: key.to_string(),
            partition: partition.to_string(),
            label: data.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
            order: data.get("order").and_then(number_of).unwrap_or(0.0),
            is_disabled: data.get("isDisabled") == Some(&Value::Bool(true)),
            value: value.and_then(Value::as_object).cloned().unwrap_or_default(),
            message,
        }
    }

    /// the data of the layer as its item holds it
    pub fn to_data(&self) -> Value {
        let order = if self.order.fract() == 0.0 { json!(self.order as i64) } else { json!(self.order) };
        json!({ "label": self.label, "order": order, "isDisabled": self.is_disabled, "value": self.value })
    }
}

/// the keys of a declaration from its data: `(app, keys, message)`; an entry without a key or of a
/// type not listed is left out, and said
pub fn declare_parse(data: &Value) -> (String, Vec<Value>, String) {
    let mut key_list = Vec::new();
    let mut left_list: Vec<String> = Vec::new();
    for entry in data.get("keyList").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
        let key = entry.get("key").and_then(Value::as_str).unwrap_or("");
        let type_ok = entry.get("type").and_then(Value::as_str).map(|one| APP_CONFIG_VALUE_TYPE_LIST.contains(&one)).unwrap_or(false);
        if entry.is_object() && !key.is_empty() && type_ok {
            key_list.push(entry.clone());
        } else {
            left_list.push(if entry.is_object() { entry.get("key").map(|one| crate::yaml::text_of(Some(one))).filter(|one| !one.is_empty()).unwrap_or_else(|| "?".to_string()) } else { "?".to_string() });
        }
    }
    let message = if left_list.is_empty() { String::new() } else { format!("left out (no key, or a type not among {}): {}", APP_CONFIG_VALUE_TYPE_LIST.join(", "), left_list.join(", ")) };
    (data.get("app").and_then(Value::as_str).unwrap_or("").to_string(), key_list, message)
}

/// the keys of several declarations as one list: a key declared twice, the first wins
pub fn declare_list_merge(key_list_list: &[Vec<Value>]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for key_list in key_list_list {
        for entry in key_list {
            let Some(key) = entry.get("key").and_then(Value::as_str) else { continue };
            if !out.iter().any(|one| one.get("key").and_then(Value::as_str) == Some(key)) {
                out.push(entry.clone());
            }
        }
    }
    out
}

/// '' when the value is one of the declared key, else the kind of problem: type | range | enum
pub fn value_check(declare: &Value, value: &Value) -> &'static str {
    match declare.get("type").and_then(Value::as_str).unwrap_or("") {
        "boolean" => if value.is_boolean() { "" } else { "type" },
        "number" => {
            let Some(number) = (if value.is_number() { number_of(value) } else { None }) else { return "type" };
            if declare.get("min").and_then(number_of).map(|min| number < min).unwrap_or(false) {
                return "range";
            }
            if declare.get("max").and_then(number_of).map(|max| number > max).unwrap_or(false) {
                return "range";
            }
            ""
        }
        "string" => if value.is_string() { "" } else { "type" },
        "enum" => {
            if !(value.is_string() || value.is_number() || value.is_boolean()) {
                return "type";
            }
            let is_listed = declare.get("valueList").and_then(Value::as_array).map(|list| list.iter().any(|one| value_is_same(one, value))).unwrap_or(false);
            if is_listed { "" } else { "enum" }
        }
        "string-list" => if value.as_array().map(|list| list.iter().all(Value::is_string)).unwrap_or(false) { "" } else { "type" },
        _ => "type",
    }
}

fn problem_message(kind: &str, declare: &Value, value: &Value) -> String {
    let bound = |key: &str| declare.get(key).filter(|one| !one.is_null()).map(|one| one.to_string()).unwrap_or_else(|| "…".to_string());
    match kind {
        "type" => format!("{value} is not a {}: the layer below gives the value", declare.get("type").and_then(Value::as_str).unwrap_or("")),
        "range" => format!("{value} is outside {} – {}: the layer below gives the value", bound("min"), bound("max")),
        "enum" => format!(
            "{value} is not one of {}: the layer below gives the value",
            declare.get("valueList").and_then(Value::as_array).map(|list| list.iter().map(|one| crate::yaml::text_of(Some(one))).collect::<Vec<_>>().join(", ")).unwrap_or_default()
        ),
        other => other.to_string(),
    }
}

/// the value at a dotted key of a nested mapping; None when the way there breaks
pub fn value_at<'a>(tree: &'a Map<String, Value>, dotted_key: &str) -> Option<&'a Value> {
    let mut node: Option<&Value> = None;
    let mut map = Some(tree);
    for part in dotted_key.split('.') {
        node = map?.get(part);
        map = node.and_then(Value::as_object);
        node?;
    }
    node
}

/// the order of the partitions: `partition_order` (the metadata of the object's entry) when given,
/// the partitions it does not name after it in the order the type declares them, then any other
/// alphabetically
pub fn partition_order_build(partition_order: Option<&[String]>, partition_declared_list: &[String], partition_present_list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |one: &String| {
        if !one.is_empty() && !out.contains(one) {
            out.push(one.clone());
        }
    };
    partition_order.unwrap_or(&[]).iter().for_each(&mut add);
    partition_declared_list.iter().for_each(&mut add);
    let mut rest: Vec<String> = partition_present_list.to_vec();
    rest.sort();
    rest.dedup();
    rest.iter().for_each(&mut add);
    out
}

/// the layers in the order they stack: by the rank of their partition, then order, then key
pub fn layer_sort(layer_list: &[ConfigLayer], partition_rank_list: &[String]) -> Vec<ConfigLayer> {
    let rank_of = |layer: &ConfigLayer| partition_rank_list.iter().position(|one| *one == layer.partition).unwrap_or(usize::MAX);
    let mut out = layer_list.to_vec();
    out.sort_by(|a, b| rank_of(a).cmp(&rank_of(b)).then(a.order.partial_cmp(&b.order).unwrap_or(std::cmp::Ordering::Equal)).then(a.key.cmp(&b.key)));
    out
}

/// every leaf of a nested mapping by its dotted path (a list is a leaf; null is not set)
fn leaf_list_of(tree: &Map<String, Value>, path: &str, out: &mut Vec<(String, Value)>) {
    for (part, value) in tree {
        let key = if path.is_empty() { part.clone() } else { format!("{path}.{part}") };
        match value {
            Value::Null => {}
            Value::Object(map) => leaf_list_of(map, &key, out),
            other => out.push((key, other.clone())),
        }
    }
}

/// what of a layer's value no declared key takes: the topmost such path, never walked into
fn stale_list_of(tree: &Map<String, Value>, declared_list: &[String], prefix_list: &[String], path: &str, out: &mut Vec<(String, &'static str)>) {
    for (part, value) in tree {
        let key = if path.is_empty() { part.clone() } else { format!("{path}.{part}") };
        if value.is_null() || declared_list.contains(&key) {
            continue;
        }
        if prefix_list.contains(&key) {
            match value {
                Value::Object(map) => stale_list_of(map, declared_list, prefix_list, &key, out),
                _ => out.push((key, "type")),
            }
        } else {
            out.push((key, "stale"));
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigProblem {
    pub layer: String,
    pub partition: String,
    pub key: String,
    /// stale | type | range | enum
    pub kind: String,
    pub message: String,
}

/// The stack answered.
#[derive(Debug, Clone, PartialEq)]
pub struct ConfigStack {
    /// `{ dottedKey: final value }` for every declared key (its default when no layer sets it);
    /// untyped (no declaration at all): every key a layer sets
    pub value: Map<String, Value>,
    /// `{ key: { layer, partition } }` where a layer gave it, `{ isDefault: true }` else
    pub source_by_key: Map<String, Value>,
    /// every layer key in stack order, disabled ones too
    pub layer_order: Vec<String>,
    pub problem_list: Vec<ConfigProblem>,
    /// the layers in stack order
    pub layer_list: Vec<ConfigLayer>,
    /// the declared keys, merged
    pub declare_list: Vec<Value>,
}

pub fn stack(declare_list: &[Value], layer_list: &[ConfigLayer], partition_order: Option<&[String]>, partition_declared_list: &[String]) -> ConfigStack {
    let declared = declare_list_merge(&[declare_list.to_vec()]);
    let present_list: Vec<String> = layer_list.iter().map(|one| one.partition.clone()).collect();
    let rank_list = partition_order_build(partition_order, partition_declared_list, &present_list);
    let sorted = layer_sort(layer_list, &rank_list);
    let mut value = Map::new();
    let mut source_by_key = Map::new();
    let mut problem_list = Vec::new();
    if declared.is_empty() {
        for layer in sorted.iter().filter(|one| !one.is_disabled) {
            let mut leaf_list = Vec::new();
            leaf_list_of(&layer.value, "", &mut leaf_list);
            for (key, leaf) in leaf_list {
                value.insert(key.clone(), leaf);
                source_by_key.insert(key, json!({ "layer": layer.key, "partition": layer.partition }));
            }
        }
    } else {
        let key_of = |one: &Value| one.get("key").and_then(Value::as_str).unwrap_or("").to_string();
        let declared_key_list: Vec<String> = declared.iter().map(key_of).collect();
        let mut prefix_list: Vec<String> = Vec::new();
        for key in &declared_key_list {
            let part_list: Vec<&str> = key.split('.').collect();
            for length in 1..part_list.len() {
                let prefix = part_list[..length].join(".");
                if !prefix_list.contains(&prefix) {
                    prefix_list.push(prefix);
                }
            }
        }
        for one in &declared {
            value.insert(key_of(one), one.get("default").cloned().unwrap_or(Value::Null));
            source_by_key.insert(key_of(one), json!({ "isDefault": true }));
        }
        for layer in sorted.iter().filter(|one| !one.is_disabled) {
            let mut stale_list = Vec::new();
            stale_list_of(&layer.value, &declared_key_list, &prefix_list, "", &mut stale_list);
            for (key, kind) in stale_list {
                let message = if kind == "stale" { "no declared key has this name: it is not used" } else { "the keys declared below it need a mapping here" };
                problem_list.push(ConfigProblem { layer: layer.key.clone(), partition: layer.partition.clone(), key, kind: kind.to_string(), message: message.to_string() });
            }
            for one in &declared {
                let key = key_of(one);
                let Some(found) = value_at(&layer.value, &key).filter(|found| !found.is_null()) else { continue };
                let kind = value_check(one, found);
                if !kind.is_empty() {
                    problem_list.push(ConfigProblem { layer: layer.key.clone(), partition: layer.partition.clone(), key, kind: kind.to_string(), message: problem_message(kind, one, found) });
                    continue;
                }
                value.insert(key.clone(), found.clone());
                source_by_key.insert(key, json!({ "layer": layer.key, "partition": layer.partition }));
            }
        }
    }
    ConfigStack { value, source_by_key, layer_order: sorted.iter().map(|one| one.key.clone()).collect(), problem_list, layer_list: sorted, declare_list: declared }
}

/// a layer's value with one key set: a new nested mapping; null removes the key, and the mappings
/// it leaves empty
pub fn value_set(layer_value: &Map<String, Value>, dotted_key: &str, value: &Value) -> Map<String, Value> {
    let part_list: Vec<&str> = dotted_key.split('.').filter(|one| !one.is_empty()).collect();
    fn set(node: Option<&Value>, part_list: &[&str], index: usize, value: &Value) -> Map<String, Value> {
        let mut out = node.and_then(Value::as_object).cloned().unwrap_or_default();
        let part = part_list[index];
        if index == part_list.len() - 1 {
            if value.is_null() {
                out.shift_remove(part);
            } else {
                out.insert(part.to_string(), value.clone());
            }
            return out;
        }
        let child = set(out.get(part), part_list, index + 1, value);
        if child.is_empty() {
            out.shift_remove(part);
        } else {
            out.insert(part.to_string(), Value::Object(child));
        }
        out
    }
    if part_list.is_empty() {
        return layer_value.clone();
    }
    set(Some(&Value::Object(layer_value.clone())), &part_list, 0, value)
}

/// where a write naming no layer goes: the top-most enabled layer of the default partition; None
/// when the writer makes the first layer (`local.main`)
pub fn layer_write_target<'a>(layer_order: &[String], layer_list: &'a [ConfigLayer], partition_default: &str) -> Option<&'a ConfigLayer> {
    layer_order.iter().rev().filter_map(|key| layer_list.iter().find(|one| &one.key == key)).find(|one| one.partition == partition_default && !one.is_disabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_set_and_removed_in_a_nested_mapping() {
        let value = json!({ "example": { "isHidden": true }, "plan": { "rangeCount": 32 } }).as_object().unwrap().clone();
        let set = value_set(&value, "view.theme", &json!("dark"));
        assert_eq!(Value::Object(set.clone()), json!({ "example": { "isHidden": true }, "plan": { "rangeCount": 32 }, "view": { "theme": "dark" } }));
        let removed = value_set(&set, "example.isHidden", &Value::Null);
        assert_eq!(Value::Object(removed), json!({ "plan": { "rangeCount": 32 }, "view": { "theme": "dark" } }));
        assert_eq!(value_at(&set, "view.theme"), Some(&json!("dark")));
        assert_eq!(value_at(&set, "view.theme.deep"), None);
        assert_eq!(value_check(&json!({ "type": "number", "min": 1, "max": 256 }), &json!(300)), "range");
        assert_eq!(value_check(&json!({ "type": "enum", "valueList": ["auto", "dark"] }), &json!("light")), "enum");
        assert_eq!(value_check(&json!({ "type": "string-list" }), &json!(["a", 1])), "type");
    }
}

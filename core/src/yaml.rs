//! YAML read into `serde_json::Value` (keys in their order) and written in block style. The writer
//! is this module's own: a text is written plain only when every reader (YAML 1.2 of the page,
//! YAML 1.1 of a python backend) reads it back as the same text, and quoted otherwise.

use crate::answer::{CoreError, CoreResult};
use crate::file;
use serde_json::{Map, Number, Value};
use std::path::Path;

// ---------- reading ----------

fn value_from_yaml(value: serde_yaml::Value) -> Value {
    match value {
        serde_yaml::Value::Null => Value::Null,
        serde_yaml::Value::Bool(one) => Value::Bool(one),
        serde_yaml::Value::Number(one) => {
            if let Some(int) = one.as_i64() {
                Value::Number(int.into())
            } else if let Some(int) = one.as_u64() {
                Value::Number(int.into())
            } else {
                one.as_f64().and_then(Number::from_f64).map(Value::Number).unwrap_or(Value::Null)
            }
        }
        serde_yaml::Value::String(one) => Value::String(one),
        serde_yaml::Value::Sequence(list) => Value::Array(list.into_iter().map(value_from_yaml).collect()),
        serde_yaml::Value::Mapping(map) => {
            let mut out = Map::new();
            for (key, one) in map {
                let key = match key {
                    serde_yaml::Value::String(text) => text,
                    serde_yaml::Value::Null => "null".to_string(),
                    serde_yaml::Value::Bool(flag) => flag.to_string(),
                    serde_yaml::Value::Number(number) => number.to_string(),
                    other => serde_yaml::to_string(&other).unwrap_or_default().trim().to_string(),
                };
                out.insert(key, value_from_yaml(one));
            }
            Value::Object(out)
        }
        serde_yaml::Value::Tagged(tagged) => value_from_yaml(tagged.value),
    }
}

/// the data of a YAML text; Null for an empty one
pub fn yaml_parse(text: &str) -> CoreResult<Value> {
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    let value: serde_yaml::Value = serde_yaml::from_str(text).map_err(|error| CoreError::invalid(format!("not yaml: {error}")))?;
    Ok(value_from_yaml(value))
}

/// the data of a YAML file; None when there is no such file
pub fn yaml_read(path: &Path) -> CoreResult<Option<Value>> {
    if !path.is_file() {
        return Ok(None);
    }
    let text = file::text_read(path)?;
    yaml_parse(&text).map(Some).map_err(|error| CoreError::invalid(format!("{} does not parse: {}", path.display(), error.message)))
}

// ---------- writing ----------

const WORD_RESERVED_LIST: [&str; 13] = ["null", "true", "false", "yes", "no", "on", "off", "y", "n", "~", ".inf", ".nan", "-.inf"];

fn text_looks_like_number(text: &str) -> bool {
    let body = text.trim_start_matches(['+', '-']);
    if body.is_empty() {
        return true;
    }
    let first = body.as_bytes()[0];
    if !(first.is_ascii_digit() || first == b'.') {
        return false;
    }
    if text.parse::<f64>().is_ok() {
        return true;
    }
    // what YAML 1.1 reads as a number: digits with "_", hexadecimal and octal, sexagesimal, a date
    let is_only = |allowed: &str| body.chars().all(|one| one.is_ascii_digit() || allowed.contains(one));
    if is_only("_") || is_only("_.") || is_only(":") || is_only(":.") {
        return true;
    }
    let lower = body.to_ascii_lowercase();
    if (lower.starts_with("0x") && lower[2..].chars().all(|one| one.is_ascii_hexdigit() || one == '_'))
        || (lower.starts_with("0o") && lower[2..].chars().all(|one| one.is_digit(8) || one == '_'))
        || (lower.starts_with("0b") && lower[2..].chars().all(|one| one == '0' || one == '1' || one == '_'))
    {
        return true;
    }
    // 2026-12-12 and what follows it: a timestamp of YAML 1.1
    let bytes = body.as_bytes();
    bytes.len() >= 8 && bytes[..4].iter().all(u8::is_ascii_digit) && bytes[4] == b'-' && bytes[5].is_ascii_digit()
}

fn text_is_plain_safe(text: &str) -> bool {
    if text.is_empty() || text != text.trim() {
        return false;
    }
    if WORD_RESERVED_LIST.contains(&text.to_ascii_lowercase().as_str()) {
        return false;
    }
    let first = text.chars().next().unwrap_or(' ');
    if "-?:,[]{}#&*!|>'\"%@`=<".contains(first) && !(first == '-' && text.len() > 1 && !text[1..].starts_with(' ') && !text_looks_like_number(text)) {
        return false;
    }
    if text_looks_like_number(text) {
        return false;
    }
    if text.contains(": ") || text.contains(" #") || text.ends_with(':') {
        return false;
    }
    !text.chars().any(|one| one.is_control() || one == '\u{feff}' || one == '\u{2028}' || one == '\u{2029}' || one == '\u{85}')
}

fn text_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for one in text.chars() {
        match one {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{85}' => out.push_str("\\N"),
            '\u{2028}' => out.push_str("\\L"),
            '\u{2029}' => out.push_str("\\P"),
            '\u{feff}' => out.push_str("\\uFEFF"),
            other if other.is_control() => out.push_str(&format!("\\x{:02x}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(one) => one.to_string(),
        Value::Number(one) => {
            if let Some(float) = one.as_f64().filter(|_| one.is_f64()) {
                if float.fract() == 0.0 && float.abs() < 1e15 {
                    return format!("{float:.1}");
                }
                return float.to_string();
            }
            one.to_string()
        }
        Value::String(one) => {
            if text_is_plain_safe(one) {
                one.clone()
            } else {
                text_quote(one)
            }
        }
        Value::Array(_) => "[]".to_string(),
        Value::Object(_) => "{}".to_string(),
    }
}

fn is_empty_collection(value: &Value) -> bool {
    match value {
        Value::Array(list) => list.is_empty(),
        Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::Array(_) | Value::Object(_)) || is_empty_collection(value)
}

fn key_text(key: &str) -> String {
    if text_is_plain_safe(key) && !key.contains(' ') { key.to_string() } else { text_quote(key) }
}

fn block_write(out: &mut String, value: &Value, indent: usize) {
    let pad = " ".repeat(indent);
    match value {
        Value::Object(map) => {
            for (key, one) in map {
                out.push_str(&pad);
                out.push_str(&key_text(key));
                out.push(':');
                if is_scalar(one) {
                    out.push(' ');
                    out.push_str(&scalar_text(one));
                    out.push('\n');
                } else {
                    out.push('\n');
                    block_write(out, one, indent + 2);
                }
            }
        }
        Value::Array(list) => {
            for one in list {
                out.push_str(&pad);
                out.push('-');
                if is_scalar(one) {
                    out.push(' ');
                    out.push_str(&scalar_text(one));
                    out.push('\n');
                } else {
                    // the first line of what it holds stands beside the dash
                    let mut inner = String::new();
                    block_write(&mut inner, one, indent + 2);
                    out.push(' ');
                    out.push_str(inner.trim_start_matches(' '));
                }
            }
        }
        _ => {
            out.push_str(&pad);
            out.push_str(&scalar_text(value));
            out.push('\n');
        }
    }
}

/// the YAML text of a value, in block style, ending with a newline
pub fn yaml_stringify(value: &Value) -> String {
    if is_scalar(value) {
        return format!("{}\n", scalar_text(value));
    }
    let mut out = String::new();
    block_write(&mut out, value, 0);
    out
}

/// a header of comment lines before the text of a value
pub fn yaml_stringify_with_header(header: &str, value: &Value) -> String {
    let mut out = String::new();
    for line in header.lines() {
        if line.is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str("# ");
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&yaml_stringify(value));
    out
}

// ---------- values ----------

/// a value as the page reads a text of a file (`String(value ?? '')`): a number written without
/// quotes is its digits
pub fn text_of(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(one)) => one.clone(),
        Some(Value::Bool(one)) => one.to_string(),
        Some(Value::Number(one)) => one.to_string(),
        Some(other) => other.to_string(),
    }
}

pub fn mapping_of(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

pub fn list_of(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_value_written_is_read_back_the_same() {
        let value = json!({
            "itemId": "w5j7pmxa7fw",
            "name": "",
            "digits": "12345678901",
            "float text": "1e5",
            "hash": "123e4567",
            "date": "2026-12-12",
            "time": "20261212_02252200+09",
            "clock": "12:30",
            "word": "yes",
            "nothing": "null",
            "tilde": "~docs/a.md",
            "colon": "a: b",
            "dash": "- a",
            "minus": "-a",
            "negative": "-12",
            "jp": "データベース移行",
            "multi": "line one\nline two\t\"quoted\" \\ end",
            "space": " padded ",
            "flag": true,
            "count": 3,
            "ratio": 0.5,
            "whole": 2.0,
            "none": null,
            "emptyList": [],
            "emptyMap": {},
            "list": ["a", 1, { "k": "v", "deep": { "x": [1, 2, { "y": "#z" }] } }, ["nested", ["more"]]],
            "map": { "inner": { "leaf": "x" }, "0123": "0123", "key with space": 1 },
        });
        let text = yaml_stringify(&value);
        let back = yaml_parse(&text).unwrap();
        assert_eq!(back, value, "{text}");
        // the same text is what a YAML 1.1 reader keeps a text too: nothing it reads otherwise is plain
        for line in ["digits: \"12345678901\"", "word: \"yes\"", "date: \"2026-12-12\"", "clock: \"12:30\"", "time: 20261212_02252200+09", "tilde: ~docs/a.md"] {
            assert!(text.contains(line), "{line} in\n{text}");
        }
    }

    #[test]
    fn a_text_of_the_page_is_read() {
        let value = yaml_parse("# a comment\nassetList:\n  - { key: book-2, kind: book, itemId: w5j7pmy0gul }\n  - key: a\n    itemId: 123\n").unwrap();
        assert_eq!(value["assetList"][0]["kind"], "book");
        assert_eq!(text_of(value["assetList"][1].get("itemId")), "123");
        assert_eq!(yaml_parse("").unwrap(), Value::Null);
        assert!(yaml_parse("a: [").is_err());
        assert_eq!(yaml_stringify_with_header("one\n\ntwo", &json!({"a": 1})), "# one\n#\n# two\na: 1\n");
    }
}

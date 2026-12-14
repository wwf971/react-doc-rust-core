//! The config layers: the stack held to the cases of the package app-config, and the layers kept
//! in an object.

mod common;

use react_doc_core::app_config::data::{self, ConfigLayer};
use react_doc_core::app_config::AppConfig;
use react_doc_core::answer::{CODE_INVALID, CODE_NOT_FOUND};
use react_doc_core::yaml::{yaml_parse, yaml_read};
use react_doc_core::{DocPage, DocPageInit};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

fn case_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/app-config-case.json")
}

/// numbers by what they count: 16 and 16.0 are the same value
fn normalized(value: &Value) -> Value {
    match value {
        Value::Number(one) => json!(one.as_f64()),
        Value::Array(list) => Value::Array(list.iter().map(normalized).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(key, one)| (key.clone(), normalized(one))).collect()),
        other => other.clone(),
    }
}

#[test]
fn the_stack_answers_every_case_of_the_package() {
    let content: Value = serde_json::from_str(&fs::read_to_string(case_file()).unwrap()).unwrap();
    let case_list = content["caseList"].as_array().unwrap();
    assert!(case_list.len() >= 17);
    for case in case_list {
        let name = case["name"].as_str().unwrap();
        let input = &case["input"];
        let layer_list: Vec<ConfigLayer> = input["layerList"]
            .as_array()
            .unwrap()
            .iter()
            .map(|layer| ConfigLayer {
                key: layer["key"].as_str().unwrap().to_string(),
                partition: layer["partition"].as_str().unwrap_or("").to_string(),
                label: layer["label"].as_str().unwrap_or("").to_string(),
                order: layer["order"].as_f64().unwrap_or(0.0),
                is_disabled: layer["isDisabled"] == true,
                value: layer["value"].as_object().cloned().unwrap_or_default(),
                message: String::new(),
            })
            .collect();
        let text_list = |value: &Value| -> Option<Vec<String>> { value.as_array().map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect()) };
        let partition_order = text_list(&input["partitionOrder"]);
        let stack = data::stack(input["declareList"].as_array().map(Vec::as_slice).unwrap_or(&[]), &layer_list, partition_order.as_deref(), &text_list(&input["partitionDeclaredList"]).unwrap_or_default());
        let expect = &case["expect"];
        assert_eq!(normalized(&Value::Object(stack.value.clone())), normalized(&expect["value"]), "{name}: value");
        assert_eq!(Value::Object(stack.source_by_key.clone()), expect["sourceByKey"], "{name}: sourceByKey");
        assert_eq!(json!(stack.layer_order), expect["layerOrder"], "{name}: layerOrder");
        let problem_list: Vec<Value> = stack.problem_list.iter().map(|one| json!({ "layer": one.layer, "key": one.key, "kind": one.kind })).collect();
        let expect_list: Vec<Value> = expect["problemList"].as_array().unwrap().iter().map(|one| json!({ "layer": one["layer"], "key": one["key"], "kind": one["kind"] })).collect();
        assert_eq!(problem_list, expect_list, "{name}: problemList");
    }
}

#[test]
fn the_cases_and_the_type_are_those_of_the_checkout() {
    let Some(react_doc) = common::react_doc_dir() else {
        eprintln!("no checkout of react-doc beside this repository (REACT_DOC_DIR): the copy of the cases is not compared");
        return;
    };
    let package = react_doc.join("package/app-config");
    assert_eq!(
        fs::read_to_string(case_file()).unwrap(),
        fs::read_to_string(package.join("comp-mdx/app-config/app-config-case.json")).unwrap(),
        "tests/fixture/app-config-case.json is no longer the contract of the package: copy it again, make the cases pass, and align (react-doc-align.yaml)"
    );
    // the partitions and the kinds this core writes by are those the package declares
    let theirs = yaml_read(&package.join("type.yaml")).unwrap().unwrap();
    let ours = yaml_parse(data::APP_CONFIG_TYPE_TEXT).unwrap();
    let (theirs, ours) = (&theirs["typeList"][0], &ours["typeList"][0]);
    assert_eq!(theirs["id"], ours["id"]);
    assert_eq!(theirs["partitionList"], ours["partitionList"]);
    for (kind_theirs, kind_ours) in theirs["kindList"].as_array().unwrap().iter().zip(ours["kindList"].as_array().unwrap()) {
        for key in ["id", "label", "pathPrefix", "groupPath"] {
            assert_eq!(kind_theirs[key], kind_ours[key]);
        }
        assert_eq!(kind_theirs["content"]["form"], kind_ours["content"]["form"]);
        assert_eq!(kind_theirs["content"]["langList"], kind_ours["content"]["langList"]);
    }
}

#[test]
fn the_config_of_an_app_is_its_defaults_until_something_is_set() {
    let dir = common::scratch("config").join("workspace");
    let page = DocPage::ensure(&dir, &DocPageInit { alias: "workspace".into(), package_list: vec!["app-config".into()], ..Default::default() }).unwrap();
    let key_list = vec![
        json!({ "key": "capture.format", "type": "enum", "default": "png", "valueList": ["png", "jpg"], "label": "Image format" }),
        json!({ "key": "capture.quality", "type": "number", "default": 90, "min": 1, "max": 100 }),
        json!({ "key": "save.nameFormat", "type": "string", "default": "YYYYmmdd" }),
        json!({ "key": "view.isToolbarShown", "type": "boolean", "default": true }),
    ];
    let config = AppConfig::new(&page, "Config", "demo-app", key_list.clone());
    assert!(config.object().unwrap().is_none());
    assert_eq!(config.value_get("capture.format").unwrap(), "png");
    assert_eq!(config.value_get("nope").unwrap_err().code, CODE_NOT_FOUND);
    assert!(page.object_list().unwrap().is_empty(), "reading makes nothing");

    // the first change makes the object, the declaration and local.main
    assert_eq!(config.value_set("capture.format", &json!("jpg")).unwrap(), "local.main");
    let object = config.object().unwrap().unwrap();
    assert_eq!(object.record_list().unwrap().iter().map(|one| (one.key.clone(), one.list_group_path.clone().unwrap())).collect::<Vec<_>>(), [("local.main".to_string(), "local".to_string()), ("declare.demo-app".to_string(), "shared".to_string())]);
    assert_eq!(object.item_data_read("local.main").unwrap(), json!({ "label": "Local", "order": 0, "isDisabled": false, "value": { "capture": { "format": "jpg" } } }));
    assert_eq!(object.item_data_read("declare.demo-app").unwrap()["keyList"].as_array().unwrap().len(), 4);
    assert!(object.item_dir().unwrap().join("local/layer").is_dir() && object.item_dir().unwrap().join("shared/declare").is_dir());
    config.value_set("capture.quality", &json!(80)).unwrap();
    config.value_set("view.isToolbarShown", &json!(false)).unwrap();
    assert_eq!(config.value_set("capture.quality", &json!(500)).unwrap_err().code, CODE_INVALID);
    assert_eq!(config.value_set("capture.format", &json!("gif")).unwrap_err().code, CODE_INVALID);
    assert_eq!(config.value_set("nope", &json!(1)).unwrap_err().code, CODE_NOT_FOUND);
    let stack = config.stack().unwrap();
    assert_eq!(Value::Object(stack.value.clone()), json!({ "capture.format": "jpg", "capture.quality": 80, "save.nameFormat": "YYYYmmdd", "view.isToolbarShown": false }));
    assert_eq!(stack.source_by_key["capture.quality"], json!({ "layer": "local.main", "partition": "local" }));
    assert_eq!(stack.source_by_key["save.nameFormat"], json!({ "isDefault": true }));
    assert!(stack.problem_list.is_empty());

    // null takes a key out of the layer: its default again
    config.value_set("capture.format", &Value::Null).unwrap();
    assert_eq!(config.value_get("capture.format").unwrap(), "png");

    // a layer of the shared partition is below local; a second handle (another run of the app) reads the same
    let shared = object.item_create(
        &{
            let mut input = react_doc_core::ObjectItemCreate::text("config-layer", "shared.team", "yaml");
            input.partition = "shared".into();
            input.path_list = vec!["/layer/shared/team".into()];
            input
        },
        b"label: Team\norder: 10\nvalue:\n  capture: { quality: 70 }\n  save: { nameFormat: YYYY }\n  stale: 1\n",
    );
    assert!(shared.is_ok(), "{shared:?}");
    let again = AppConfig::new(&DocPage::open(&dir).unwrap(), "Config", "demo-app", key_list);
    let stack = again.stack().unwrap();
    assert_eq!(stack.layer_order, ["shared.team", "local.main"]);
    assert_eq!(stack.value["capture.quality"], 80);
    assert_eq!(stack.value["save.nameFormat"], "YYYY");
    assert_eq!(stack.problem_list.iter().map(|one| (one.layer.as_str(), one.key.as_str(), one.kind.as_str())).collect::<Vec<_>>(), [("shared.team", "stale", "stale")]);
    // a declaration unchanged writes no version; without its own keys the app reads the object's
    again.declare_write().unwrap();
    assert_eq!(object.version_list_of("declare.demo-app").unwrap().len(), 1);
    let unread = AppConfig::new(&page, "Config", "", Vec::new());
    assert_eq!(unread.stack().unwrap().declare_list.len(), 4);
    fs::remove_dir_all(dir.parent().unwrap()).unwrap();
}

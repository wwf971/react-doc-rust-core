//! The config of an app kept in a frontend object of type `app-config.config`: its declaration
//! (`declare.{app}`, partition shared) and its layers (`{partition}.{name}`), written as items of
//! the object (react-doc main/doc_page_impl_desktop.md#the-config). With no object the config is
//! its defaults; the object is made by the first change.

use crate::answer::{CoreError, CoreResult};
use crate::app_config::data::{self, ConfigLayer, ConfigStack};
use crate::asset::SaveMode;
use crate::doc_page::DocPage;
use crate::object::frontend::{ItemWrite, ObjectCreate, ObjectFrontend, ObjectItemCreate};
use crate::yaml::yaml_stringify;
use serde_json::{json, Value};

#[derive(Debug, Clone)]
pub struct AppConfig {
    page: DocPage,
    /// the name of the config object in the doc page
    name: String,
    /// the app declaring the keys: its declaration is the item `declare.{app}`
    app: String,
    /// the keys the app declares: `[{ key, type, default, label?, description?, valueList?, min?, max?, group? }]`
    key_list: Vec<Value>,
}

impl AppConfig {
    /// The config of an app in a doc page. Nothing is read or written yet. `key_list`: what the
    /// app declares; empty: the declarations the object holds are used.
    pub fn new(page: &DocPage, name: &str, app: &str, key_list: Vec<Value>) -> AppConfig {
        let mut page = page.clone();
        page.type_text_add("the package app-config", data::APP_CONFIG_TYPE_TEXT);
        AppConfig { page, name: name.to_string(), app: app.to_string(), key_list }
    }

    /// the config object; None while nothing was set
    pub fn object(&self) -> CoreResult<Option<ObjectFrontend>> {
        self.page.object_find(data::APP_CONFIG_TYPE_ID, &self.name)
    }

    fn object_ensure(&self) -> CoreResult<ObjectFrontend> {
        self.page.object_ensure(&ObjectCreate {
            type_id: data::APP_CONFIG_TYPE_ID.to_string(),
            name: self.name.clone(),
            description: format!("the settings of {}, as config layers", if self.app.is_empty() { "the app" } else { &self.app }),
            ..Default::default()
        })
    }

    fn partition_declared_list(&self) -> Vec<String> {
        self.page.type_registry().partition_list_resolve(data::APP_CONFIG_TYPE_ID).map(|list| list.iter().map(|one| one.id.clone()).collect()).unwrap_or_default()
    }

    fn partition_default(&self) -> String {
        let registry = self.page.type_registry();
        crate::type_file::partition_default_get(registry.partition_list_resolve(data::APP_CONFIG_TYPE_ID)).map(|one| one.id.clone()).unwrap_or_else(|| data::LAYER_FIRST_PARTITION.to_string())
    }

    /// The stack as it stands: the declared keys with their final values and where each came
    /// from, the layers in stack order, what of them is not used.
    pub fn stack(&self) -> CoreResult<ConfigStack> {
        let mut layer_list: Vec<ConfigLayer> = Vec::new();
        let mut declare_list_list: Vec<Vec<Value>> = if self.key_list.is_empty() { Vec::new() } else { vec![self.key_list.clone()] };
        let mut partition_order: Option<Vec<String>> = None;
        if let Some(object) = self.object()? {
            partition_order = object.entry()?.metadata.get("partitionOrder").and_then(Value::as_array).map(|list| list.iter().filter_map(Value::as_str).map(str::to_string).collect());
            for place in object.item_list()? {
                if !place.is_found() {
                    continue;
                }
                let item_data = object.item_data_read(&place.record.key).unwrap_or(Value::Null);
                if place.record.kind == data::APP_CONFIG_KIND_LAYER {
                    layer_list.push(ConfigLayer::parse(&place.record.key, &place.partition, &item_data));
                } else if place.record.kind == data::APP_CONFIG_KIND_DECLARE && self.key_list.is_empty() {
                    declare_list_list.push(data::declare_parse(&item_data).1);
                }
            }
        }
        let declare_list = data::declare_list_merge(&declare_list_list);
        Ok(data::stack(&declare_list, &layer_list, partition_order.as_deref(), &self.partition_declared_list()))
    }

    /// the final value of a declared key; -3 for a key nothing declares
    pub fn value_get(&self, key: &str) -> CoreResult<Value> {
        self.stack()?.value.get(key).cloned().ok_or_else(|| CoreError::not_found(format!("no config key {key}")))
    }

    /// The declaration of the app written into the object as the item `declare.{app}` (partition
    /// shared), so the object explains itself to a doc page that has never seen the app: made when
    /// missing, a new version when the declaration changed. The object is made when missing.
    pub fn declare_write(&self) -> CoreResult<()> {
        if self.key_list.is_empty() || self.app.is_empty() {
            return Ok(());
        }
        let object = self.object_ensure()?;
        let key = data::declare_key_build(&self.app);
        let text = yaml_stringify(&json!({ "app": self.app, "keyList": self.key_list }));
        if object.record_of(&key)?.is_some() {
            if object.item_text_read(&key).map(|held| held == text).unwrap_or(false) {
                return Ok(());
            }
            object.item_write(&key, text.as_bytes(), &ItemWrite { mode: Some(SaveMode::NewVersion), note: Some(format!("the keys {} declares", self.app)), ..Default::default() })?;
            return Ok(());
        }
        let partition = if self.partition_declared_list().iter().any(|one| one == "shared") { "shared".to_string() } else { String::new() };
        let mut input = ObjectItemCreate::text(data::APP_CONFIG_KIND_DECLARE, &key, "yaml");
        input.partition = partition;
        input.name = format!("Keys of {}", self.app);
        input.path_list = vec![format!("/declare/{}", self.app)];
        input.note = format!("the keys {} declares", self.app);
        object.item_create(&input, text.as_bytes())?;
        Ok(())
    }

    /// A value set for a declared key (null removes it from the layer written into): into the
    /// top-most enabled layer of the default partition, or into `local.main`, made with it. The
    /// value is one of its key (-1 says why it is not). Answers the key of the layer written.
    pub fn value_set(&self, key: &str, value: &Value) -> CoreResult<String> {
        let stack = self.stack()?;
        if !stack.declare_list.is_empty() {
            let declare = stack.declare_list.iter().find(|one| one.get("key").and_then(Value::as_str) == Some(key)).ok_or_else(|| CoreError::not_found(format!("no config key {key}")))?;
            if !value.is_null() {
                let kind = data::value_check(declare, value);
                if !kind.is_empty() {
                    return Err(CoreError::invalid(format!("{value} is not a value of {key}: {}", match kind {
                        "range" => "outside its declared range",
                        "enum" => "not one of its declared values",
                        _ => "not of its declared type",
                    })));
                }
            }
        }
        let object = self.object_ensure()?;
        self.declare_write()?;
        let partition_default = self.partition_default();
        match data::layer_write_target(&stack.layer_order, &stack.layer_list, &partition_default) {
            Some(target) => {
                let layer = ConfigLayer { value: data::value_set(&target.value, key, value), ..target.clone() };
                object.item_write(&layer.key, yaml_stringify(&layer.to_data()).as_bytes(), &ItemWrite { note: Some(format!("{key} set")), ..Default::default() })?;
                Ok(layer.key)
            }
            None => {
                let layer_key = data::layer_key_build(&partition_default, data::LAYER_FIRST_NAME);
                let layer = ConfigLayer {
                    key: layer_key.clone(),
                    partition: partition_default.clone(),
                    label: data::LAYER_FIRST_LABEL.to_string(),
                    order: 0.0,
                    is_disabled: false,
                    value: data::value_set(&serde_json::Map::new(), key, value),
                    message: String::new(),
                };
                let text = yaml_stringify(&layer.to_data());
                if object.record_of(&layer_key)?.is_some() {
                    // the first layer is there, disabled: a write naming no layer goes to it, enabled again
                    object.item_write(&layer_key, text.as_bytes(), &ItemWrite::default())?;
                    return Ok(layer_key);
                }
                let mut input = ObjectItemCreate::text(data::APP_CONFIG_KIND_LAYER, &layer_key, "yaml");
                input.partition = partition_default.clone();
                input.name = data::LAYER_FIRST_LABEL.to_string();
                input.path_list = vec![data::layer_path_build(&partition_default, data::LAYER_FIRST_NAME)];
                input.note = format!("the first layer of {partition_default}, made by setting {key}");
                object.item_create(&input, text.as_bytes())?;
                Ok(layer_key)
            }
        }
    }
}

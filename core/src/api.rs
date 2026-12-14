//! Every capability as an api of one registry: `call(route, args) -> Answer`. A transport (the
//! command line, the http server, an app calling in process) adds no logic. Where react-doc's
//! development server has a route for the same thing (`plugin/doc-asset-server.ts`), the api has
//! its name and takes its arguments; `page` names the folder of the doc page.

use crate::answer::{Answer, CoreError, CoreResult};
use crate::app_config::AppConfig;
use crate::asset::item::{self, ItemUpdate, SaveMode, VersionData};
use crate::asset::store::{AssetStore, ItemCreate, ItemFound, STORE_ID_LOCAL};
use crate::doc_page::{DocPage, DocPageInit};
use crate::object::frontend::{ItemWrite, ObjectCreate, ObjectFrontend, ObjectItemCreate};
use crate::yaml::text_of;
use base64::Engine;
use serde_json::{json, Map, Value};
use std::path::Path;

type Handler = fn(&Value) -> CoreResult<Value>;

pub struct Api {
    pub route: &'static str,
    /// GET for a read, POST for a write, as the development server takes it
    pub method: &'static str,
    pub about: &'static str,
    handler: Handler,
}

const API_LIST: &[Api] = &[
    Api { route: "doc-page/ensure", method: "POST", about: "the doc page of a folder, made when it has no entry: { page, pageAlias?, title?, packageList? }", handler: doc_page_ensure },
    Api { route: "doc-page/get", method: "GET", about: "{ dir, entryFile, alias, rootAlias, typeList, problemList } of a doc page", handler: doc_page_get },
    Api { route: "item/list", method: "GET", about: "every item of the store: { store }", handler: item_list },
    Api { route: "item/get", method: "GET", about: "{ item, version } of one item: { store, itemId | name, versionId? }", handler: item_get },
    Api { route: "item/get/list", method: "POST", about: "several reads, each an answer of its own: { store, requestList: [{ itemId, versionId? }] }", handler: item_get_list },
    Api { route: "item/data", method: "GET", about: "the bytes of one version: { store, itemId | name, versionId? } -> { contentType, size, dataBase64 }", handler: item_data },
    Api { route: "item/create", method: "POST", about: "a new item: { store, name?, lang?, text | dataBase64, contentType?, fileExt?, folder?, groupPath?, note?, … }", handler: item_create },
    Api { route: "item/update", method: "POST", about: "the head written: { store, itemId, hashBase, text | dataBase64, mode?, note?, dependencyList?, versionMetadata? }", handler: item_update },
    Api { route: "item/delete", method: "POST", about: "the deletion mark set: { store, itemId }", handler: item_delete },
    Api { route: "item/restore", method: "POST", about: "the deletion mark removed: { store, itemId }", handler: item_restore },
    Api { route: "item/meta/set", method: "POST", about: "{ store, itemId, name?, lang?, contentType?, saveMode?, storagePreference?, feature?, component?, owner?, manager? }", handler: item_meta_set },
    Api { route: "item/move", method: "POST", about: "the folder of an item moved: { store, itemId, groupPath, folder? }", handler: item_move },
    Api { route: "item/lock/set", method: "POST", about: "{ store, itemId, isLocked }", handler: item_lock_set },
    Api { route: "version/checkout", method: "POST", about: "the head moved: { store, itemId, versionId }", handler: version_checkout },
    Api { route: "version/delete", method: "POST", about: "{ store, itemId, versionId }", handler: version_delete },
    Api { route: "version/lock/set", method: "POST", about: "{ store, itemId, versionId, isLocked }", handler: version_lock_set },
    Api { route: "version/alias/set", method: "POST", about: "{ store, itemId, versionId, alias }", handler: version_alias_set },
    Api { route: "version/metadata/set", method: "POST", about: "{ store, itemId, versionId, versionMetadata }", handler: version_metadata_set },
    Api { route: "dependency/list", method: "GET", about: "{ store, itemId | name, versionId? } -> { versionId, dependencyList }", handler: dependency_list },
    Api { route: "dependency/set", method: "POST", about: "{ store, itemId, versionId, dependencyList }", handler: dependency_set },
    Api { route: "dependency/add", method: "POST", about: "{ store, itemId, versionId, dependency }", handler: dependency_add },
    Api { route: "dependency/remove", method: "POST", about: "{ store, itemId, versionId, dependency }", handler: dependency_remove },
    Api { route: "dependent/list", method: "GET", about: "{ store, itemId | name, versionId? } -> { dependentList }", handler: dependent_list },
    Api { route: "object-frontend/list", method: "GET", about: "the objects of the doc page: { objectList }", handler: object_list },
    Api { route: "object-frontend/get", method: "GET", about: "one object: { id } -> { object, entry, partitionList, assetList, problemList }", handler: object_get },
    Api { route: "object-frontend/create", method: "POST", about: "{ typeId, name, description?, metadata?, id? } -> { id, itemList }", handler: object_create },
    Api { route: "object-frontend/delete", method: "POST", about: "{ id, isAssetKept? }", handler: object_delete },
    Api { route: "object-frontend/meta/set", method: "POST", about: "{ id, name?, description?, typeId?, metadata? }", handler: object_meta_set },
    Api { route: "object-frontend/asset/create", method: "POST", about: "{ id, kind?, key?, name?, pathList?, lang?, text | dataBase64, contentType?, fileExt?, partition?, groupPath?, note?, saveMode? } -> { id, itemList, key, itemId }", handler: asset_create },
    Api { route: "object-frontend/asset/read", method: "GET", about: "the head (or a version) of an asset by its key: { id, key, versionId? } -> { asset, version }", handler: asset_read },
    Api { route: "object-frontend/asset/write", method: "POST", about: "the head of an asset written by its key: { id, key, text | dataBase64, mode?, note?, hashBase? } -> { version, isNew, isChanged }", handler: asset_write },
    Api { route: "object-frontend/asset/remove", method: "POST", about: "{ id, key }: off its list, marked deleted", handler: asset_remove },
    Api { route: "object-frontend/asset/purge", method: "POST", about: "{ id, key }: off its list, its folder removed", handler: asset_purge },
    Api { route: "object-frontend/asset/attach", method: "POST", about: "an item of the folder of the object recorded: { id, itemId, kind?, key?, name?, pathList? }", handler: asset_attach },
    Api { route: "object-frontend/asset/move", method: "POST", about: "{ id, key, groupPath }", handler: asset_move },
    Api { route: "object-frontend/asset/meta/set", method: "POST", about: "{ id, key, name?, pathList?, kind? }", handler: asset_meta_set },
    Api { route: "object-frontend/partition/create", method: "POST", about: "{ id, partition }", handler: partition_create },
    Api { route: "object-frontend/partition/rename", method: "POST", about: "{ id, partitionFrom, partitionTo }", handler: partition_rename },
    Api { route: "object-frontend/partition/delete", method: "POST", about: "{ id, partition }", handler: partition_delete },
    Api { route: "object-frontend/list/ensure", method: "POST", about: "a folder inside a partition given an item list of its own: { id, groupPath } (the core's own)", handler: list_ensure },
    Api { route: "app-config/stack", method: "GET", about: "the final config: { name, app?, keyList? } -> { value, sourceByKey, layerOrder, problemList }", handler: config_stack },
    Api { route: "app-config/value/set", method: "POST", about: "{ name, app?, keyList?, key, value } -> { layer }", handler: config_value_set },
];

pub fn api_list() -> &'static [Api] {
    API_LIST
}

/// One api called: what it answers, or why it refuses, in one shape.
pub fn call(route: &str, args: &Value) -> Answer {
    let route = route.trim_matches('/');
    match API_LIST.iter().find(|one| one.route == route) {
        Some(api) => Answer::of((api.handler)(args)),
        None => Answer::error(&CoreError::invalid(format!("unknown api route: {route}"))),
    }
}

// ---------- what the arguments say ----------

fn text_arg(args: &Value, key: &str) -> String {
    text_of(args.get(key))
}

fn text_opt<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn text_list_arg(args: &Value, key: &str) -> Option<Vec<String>> {
    args.get(key).and_then(Value::as_array).map(|list| list.iter().map(|one| text_of(Some(one))).collect())
}

/// the doc page a call names: `page` its folder, `pageAlias` what its files are called, `typeFileList`
/// the type files of the packages it imports, `isGitIgnoreChecked` the check of the page
fn page_of(args: &Value) -> CoreResult<DocPage> {
    let dir = text_arg(args, "page");
    if dir.is_empty() {
        return Err(CoreError::invalid("page is required: the folder of the doc page"));
    }
    let mut page = DocPage::at(&dir);
    if let Some(alias) = text_opt(args, "pageAlias").filter(|one| !one.is_empty()) {
        page.alias = alias.to_string();
    }
    page.is_git_ignore_checked = args.get("isGitIgnoreChecked") == Some(&Value::Bool(true));
    for one in text_list_arg(args, "typeFileList").unwrap_or_default() {
        page.type_file_add(Path::new(&one))?;
    }
    page.type_text_add("the package app-config", crate::app_config::data::APP_CONFIG_TYPE_TEXT);
    Ok(page)
}

/// the api serves the local store only
fn store_of(args: &Value) -> CoreResult<AssetStore> {
    match args.get("store") {
        None | Some(Value::Null) => return Err(CoreError::invalid("store is required")),
        Some(Value::String(one)) if one.is_empty() => return Err(CoreError::invalid("store is required")),
        Some(Value::String(one)) if one == STORE_ID_LOCAL => {}
        Some(other) => return Err(CoreError::not_found(format!("unknown asset store: {}", text_of(Some(other))))),
    }
    Ok(page_of(args)?.asset_store())
}

fn object_of(args: &Value) -> CoreResult<ObjectFrontend> {
    page_of(args)?.object_open(&text_arg(args, "id"))
}

/// the data of a write: text (utf-8) or dataBase64 (any bytes)
fn data_arg(args: &Value) -> CoreResult<Vec<u8>> {
    if let Some(text) = text_opt(args, "text") {
        return Ok(text.as_bytes().to_vec());
    }
    if let Some(encoded) = text_opt(args, "dataBase64") {
        return base64::engine::general_purpose::STANDARD.decode(encoded.trim()).map_err(|_| CoreError::invalid("dataBase64 is not base64"));
    }
    Err(CoreError::invalid("text or dataBase64 is required"))
}

fn save_mode_arg(args: &Value, key: &str) -> CoreResult<Option<SaveMode>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().and_then(SaveMode::parse).map(Some).ok_or_else(|| CoreError::invalid(format!("{key} must be inPlace or newVersion, got {value}"))),
    }
}

fn owner_arg(args: &Value, key: &str, normalize: fn(&Value) -> CoreResult<Option<item::OwnerRef>>) -> CoreResult<Option<item::OwnerRef>> {
    match args.get(key) {
        None => Ok(None),
        Some(value) => normalize(value),
    }
}

/// the version without its bytes; the bytes are read through item/data
fn version_value(version: &VersionData) -> Value {
    let mut map = Map::new();
    map.insert("versionId".into(), json!(version.version_id));
    map.insert("size".into(), json!(version.size));
    map.insert("hash".into(), json!(version.hash));
    map.insert("isText".into(), json!(version.is_text));
    if let Some(text) = &version.text {
        map.insert("text".into(), json!(text));
    }
    map.insert("metadata".into(), version.metadata.clone());
    Value::Object(map)
}

fn item_only(found: ItemFound) -> Value {
    json!({ "item": found.to_value() })
}

fn found_of(store: &AssetStore, args: &Value) -> CoreResult<ItemFound> {
    store.item_find(&text_arg(args, "itemId"), &text_arg(args, "name"))
}

fn version_said(args: &Value) -> String {
    text_opt(args, "versionId").unwrap_or("head").to_string()
}

// ---------- the doc page ----------

fn doc_page_ensure(args: &Value) -> CoreResult<Value> {
    let dir = text_arg(args, "page");
    if dir.is_empty() {
        return Err(CoreError::invalid("page is required: the folder of the doc page"));
    }
    DocPage::ensure(&dir, &DocPageInit { alias: text_arg(args, "pageAlias"), title: text_arg(args, "title"), package_list: text_list_arg(args, "packageList").unwrap_or_default(), home_text: text_arg(args, "homeText") })?;
    doc_page_get(args)
}

fn doc_page_get(args: &Value) -> CoreResult<Value> {
    let page = page_of(args)?;
    let registry = page.type_registry();
    Ok(json!({
        "dir": page.dir.display().to_string(),
        "entryFile": page.entry_file.as_ref().map(|one| one.display().to_string()),
        "alias": page.alias,
        "rootAlias": page.root_alias,
        "typeList": registry.type_list.iter().map(|one| json!({ "id": one.id, "label": one.label, "extendList": one.extend_list, "isFrontend": registry.is_frontend(&one.id) })).collect::<Vec<_>>(),
        "problemList": registry.problem_list,
    }))
}

// ---------- the store ----------

fn item_list(args: &Value) -> CoreResult<Value> {
    Ok(json!({ "itemList": store_of(args)?.item_list()?.iter().map(ItemFound::to_value).collect::<Vec<_>>() }))
}

fn item_get(args: &Value) -> CoreResult<Value> {
    let found = found_of(&store_of(args)?, args)?;
    let version = item::version_data_read(&found.item_dir, &found.meta, &version_said(args))?;
    Ok(json!({ "item": found.to_value(), "version": version_value(&version) }))
}

fn item_get_list(args: &Value) -> CoreResult<Value> {
    let store = store_of(args)?;
    let request_list = args.get("requestList").and_then(Value::as_array).ok_or_else(|| CoreError::invalid("requestList is required"))?;
    let answer_list: Vec<Value> = request_list
        .iter()
        .map(|one| {
            let read = || -> CoreResult<Value> {
                let found = store.item_find(&text_arg(one, "itemId"), "")?;
                let version = item::version_data_read(&found.item_dir, &found.meta, &version_said(one))?;
                Ok(json!({ "item": found.to_value(), "version": version_value(&version) }))
            };
            match read() {
                Ok(data) => json!({ "code": 0, "data": data, "message": "" }),
                Err(error) => json!({ "code": error.code, "data": null, "message": error.message }),
            }
        })
        .collect();
    Ok(json!({ "answerList": answer_list }))
}

fn item_data(args: &Value) -> CoreResult<Value> {
    let found = found_of(&store_of(args)?, args)?;
    let version = item::version_data_read(&found.item_dir, &found.meta, &version_said(args))?;
    Ok(json!({
        "contentType": if found.meta.content_type.is_empty() { "application/octet-stream" } else { &found.meta.content_type },
        "size": version.size,
        "dataBase64": base64::engine::general_purpose::STANDARD.encode(&version.bytes),
    }))
}

fn item_create(args: &Value) -> CoreResult<Value> {
    let store = store_of(args)?;
    let data = data_arg(args)?;
    let input = ItemCreate {
        name: text_arg(args, "name"),
        lang: text_arg(args, "lang"),
        content_type: text_arg(args, "contentType"),
        file_ext: text_arg(args, "fileExt"),
        note: text_arg(args, "note"),
        folder: text_arg(args, "folder"),
        group_path: text_arg(args, "groupPath"),
        component: args.get("component").filter(|one| !one.is_null()).cloned(),
        owner: owner_arg(args, "owner", item::owner_normalize)?,
        manager: owner_arg(args, "manager", item::manager_normalize)?,
        save_mode: save_mode_arg(args, "saveMode")?,
        storage_preference: text_opt(args, "storagePreference").map(str::to_string),
        feature: args.get("feature").filter(|one| !one.is_null()).cloned(),
        dependency_list: match args.get("dependencyList") {
            Some(list) => item::dependency_list_normalize(list)?,
            None => Vec::new(),
        },
        version_metadata: args.get("versionMetadata").cloned(),
        as_layer: None,
    };
    let (found, version, is_created) = store.item_create(&input, &data)?;
    Ok(json!({ "item": found.to_value(), "version": version_value(&version), "isCreated": is_created }))
}

fn item_update(args: &Value) -> CoreResult<Value> {
    let store = store_of(args)?;
    let data = data_arg(args)?;
    // every update carries the hash of the head it started from
    let hash_base = text_opt(args, "hashBase").map(str::to_string).unwrap_or_default();
    let input = ItemUpdate {
        hash_base: Some(hash_base),
        mode: save_mode_arg(args, "mode")?,
        note: text_opt(args, "note").map(str::to_string),
        dependency_list: match args.get("dependencyList") {
            Some(list) => Some(item::dependency_list_normalize(list)?),
            None => None,
        },
        version_metadata: args.get("versionMetadata").cloned(),
    };
    let (found, version) = store.item_update(&text_arg(args, "itemId"), &input, &data)?;
    Ok(json!({ "item": found.to_value(), "version": version_value(&version) }))
}

fn item_delete(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.item_delete(&text_arg(args, "itemId"))?))
}

fn item_restore(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.item_restore(&text_arg(args, "itemId"))?))
}

fn item_meta_set(args: &Value) -> CoreResult<Value> {
    let mut change = Map::new();
    for key in ["name", "lang", "contentType", "saveMode", "storagePreference", "feature", "component", "owner", "manager"] {
        if let Some(value) = args.get(key) {
            change.insert(key.to_string(), value.clone());
        }
    }
    Ok(item_only(store_of(args)?.item_meta_set(&text_arg(args, "itemId"), &Value::Object(change))?))
}

fn item_move(args: &Value) -> CoreResult<Value> {
    let folder = text_opt(args, "folder").filter(|one| !one.is_empty());
    Ok(item_only(store_of(args)?.item_move(&text_arg(args, "itemId"), &text_arg(args, "groupPath"), folder, None)?))
}

fn bool_arg(args: &Value, key: &str) -> CoreResult<bool> {
    args.get(key).and_then(Value::as_bool).ok_or_else(|| CoreError::invalid(format!("{key} must be true or false")))
}

fn item_lock_set(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.item_lock_set(&text_arg(args, "itemId"), bool_arg(args, "isLocked")?)?))
}

fn version_checkout(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.version_checkout(&text_arg(args, "itemId"), &text_arg(args, "versionId"))?))
}

fn version_delete(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.version_delete(&text_arg(args, "itemId"), &text_arg(args, "versionId"))?))
}

fn version_lock_set(args: &Value) -> CoreResult<Value> {
    Ok(item_only(store_of(args)?.version_lock_set(&text_arg(args, "itemId"), &text_arg(args, "versionId"), bool_arg(args, "isLocked")?)?))
}

fn version_alias_set(args: &Value) -> CoreResult<Value> {
    match args.get("alias") {
        None | Some(Value::Null) | Some(Value::String(_)) => {}
        Some(_) => return Err(CoreError::invalid("an alias is a text")),
    }
    Ok(item_only(store_of(args)?.version_alias_set(&text_arg(args, "itemId"), &text_arg(args, "versionId"), &text_arg(args, "alias"))?))
}

fn version_metadata_set(args: &Value) -> CoreResult<Value> {
    let (found, version) = store_of(args)?.version_metadata_set(&text_arg(args, "itemId"), &text_arg(args, "versionId"), args.get("versionMetadata").unwrap_or(&Value::Null))?;
    Ok(json!({ "item": found.to_value(), "version": version_value(&version) }))
}

fn dependency_list(args: &Value) -> CoreResult<Value> {
    let store = store_of(args)?;
    let found = found_of(&store, args)?;
    let (version_id, list) = store.dependency_list_get(&found.meta.item_id, &version_said(args))?;
    Ok(json!({ "versionId": version_id, "dependencyList": list.iter().map(item::Dependency::to_value).collect::<Vec<_>>() }))
}

fn dependency_set(args: &Value) -> CoreResult<Value> {
    let list = item::dependency_list_normalize(args.get("dependencyList").unwrap_or(&Value::Null))?;
    Ok(item_only(store_of(args)?.dependency_list_set(&text_arg(args, "itemId"), &text_arg(args, "versionId"), list)?))
}

/// one dependency added to, or taken off, the list of a version
fn dependency_change(args: &Value, is_added: bool) -> CoreResult<Value> {
    let store = store_of(args)?;
    let item_id = text_arg(args, "itemId");
    let dependency = item::dependency_normalize(args.get("dependency").unwrap_or(&Value::Null))?;
    let (version_id, mut list) = store.dependency_list_get(&item_id, &text_arg(args, "versionId"))?;
    if is_added == list.contains(&dependency) {
        return Ok(item_only(store.item_get(&item_id)?));
    }
    if is_added {
        list.push(dependency);
    } else {
        list.retain(|one| one != &dependency);
    }
    Ok(item_only(store.dependency_list_set(&item_id, &version_id, list)?))
}

fn dependency_add(args: &Value) -> CoreResult<Value> {
    dependency_change(args, true)
}

fn dependency_remove(args: &Value) -> CoreResult<Value> {
    dependency_change(args, false)
}

fn dependent_list(args: &Value) -> CoreResult<Value> {
    let store = store_of(args)?;
    let found = found_of(&store, args)?;
    let list = store.dependent_list_get(&found.meta.item_id, text_opt(args, "versionId").unwrap_or(""))?;
    Ok(json!({ "dependentList": list.iter().map(|one| json!({ "itemId": one.0, "versionId": one.1, "dependency": one.2.to_value() })).collect::<Vec<_>>() }))
}

// ---------- frontend objects ----------

/// what a write of the object layer answers: the items it wrote or removed, as they are now
fn write_result(page: &DocPage, id: &str, item_id_list: &[&str]) -> CoreResult<Value> {
    let store = page.asset_store();
    let item_list: Vec<Value> = item_id_list.iter().filter_map(|item_id| store.item_get(item_id).ok()).map(|found| found.to_value()).collect();
    Ok(json!({ "id": id, "itemList": item_list }))
}

fn entry_id_of(object: &ObjectFrontend) -> CoreResult<String> {
    Ok(object.info()?.entry_id)
}

fn object_list(args: &Value) -> CoreResult<Value> {
    Ok(json!({ "objectList": page_of(args)?.object_list()?.iter().map(|one| one.to_value()).collect::<Vec<_>>() }))
}

fn object_get(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let entry = object.entry()?;
    Ok(json!({
        "object": object.info()?.to_value(),
        "entry": { "name": entry.name, "type": entry.type_id, "description": entry.description, "metadata": entry.metadata },
        "partitionList": object.partition_list()?.iter().map(|one| json!({
            "id": one.id, "label": one.label, "description": one.description, "isGitIgnored": one.is_git_ignored, "isDefault": one.is_default,
            "isDeclared": one.is_declared, "isPresent": one.is_present, "assetCount": one.item_count, "storage": { "typeId": one.storage_type },
        })).collect::<Vec<_>>(),
        "assetList": object.item_list()?.iter().map(|one| one.to_value()).collect::<Vec<_>>(),
        "problemList": object.problem_list()?,
    }))
}

fn object_create(args: &Value) -> CoreResult<Value> {
    let page = page_of(args)?;
    let object = page.object_create(&ObjectCreate {
        type_id: text_arg(args, "typeId"),
        name: text_arg(args, "name"),
        description: text_arg(args, "description"),
        metadata: args.get("metadata").and_then(Value::as_object).cloned().unwrap_or_default(),
        id: text_opt(args, "id").map(str::to_string),
    })?;
    write_result(&page, object.id(), &[&entry_id_of(&object)?])
}

fn object_delete(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let page = object.page().clone();
    let deleted_list = object.delete(args.get("isAssetKept") == Some(&Value::Bool(true)))?;
    write_result(&page, object.id(), &deleted_list.iter().map(String::as_str).collect::<Vec<_>>())
}

fn object_meta_set(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    if args.get("metadata").map(|one| !one.is_object()).unwrap_or(false) {
        return Err(CoreError::invalid("metadata is a mapping"));
    }
    object.entry_set(text_opt(args, "name"), text_opt(args, "description"), text_opt(args, "typeId"), args.get("metadata").and_then(Value::as_object).cloned())?;
    // every item declaring the object, as it is now
    let reference = object.reference();
    let item_list: Vec<Value> = object.page().asset_store().item_list()?.iter().filter(|one| one.meta.owner.as_ref().map(|owner| owner.reference == reference).unwrap_or(false)).map(ItemFound::to_value).collect();
    Ok(json!({ "id": object.id(), "itemList": item_list }))
}

fn asset_create(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    // the data: a text, or bytes (dataBase64) with their media type and extension; the language as
    // it is said ('' for bytes), yaml when none is said
    let is_bytes = text_opt(args, "dataBase64").is_some();
    let data = if is_bytes { data_arg(args)? } else { text_arg(args, "text").into_bytes() };
    let input = ObjectItemCreate {
        kind: text_arg(args, "kind"),
        key: text_arg(args, "key"),
        name: text_arg(args, "name"),
        path_list: text_list_arg(args, "pathList").unwrap_or_default(),
        partition: text_arg(args, "partition"),
        group_path: text_opt(args, "groupPath").map(str::to_string),
        lang: match args.get("lang") {
            None | Some(Value::Null) => "yaml".to_string(),
            Some(value) => text_of(Some(value)),
        },
        content_type: text_arg(args, "contentType"),
        file_ext: text_arg(args, "fileExt"),
        note: text_arg(args, "note"),
        save_mode: save_mode_arg(args, "saveMode")?,
        manager: None,
        dependency_list: Vec::new(),
        version_metadata: args.get("versionMetadata").cloned(),
        storage_preference: text_opt(args, "storagePreference").map(str::to_string),
    };
    let place = object.item_create(&input, &data)?;
    let mut result = write_result(object.page(), object.id(), &[&place.record.item_id, &entry_id_of(&object)?])?;
    result["key"] = json!(place.record.key);
    result["itemId"] = json!(place.record.item_id);
    Ok(result)
}

fn asset_read(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let key = text_arg(args, "key");
    let version = object.version_read(&key, &version_said(args))?;
    let mut version_out = version_value(&version);
    if !version.is_text {
        version_out["dataBase64"] = json!(base64::engine::general_purpose::STANDARD.encode(&version.bytes));
    }
    Ok(json!({ "asset": object.item_of(&key)?.to_value(), "version": version_out }))
}

fn asset_write(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let written = object.item_write(
        &text_arg(args, "key"),
        &data_arg(args)?,
        &ItemWrite { mode: save_mode_arg(args, "mode")?, note: text_opt(args, "note").map(str::to_string), hash_base: text_opt(args, "hashBase").map(str::to_string), dependency_list: None, version_metadata: args.get("versionMetadata").cloned() },
    )?;
    Ok(json!({ "version": written.version.to_value(), "isNew": written.is_new, "isChanged": written.is_changed }))
}

fn asset_remove(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    if args.get("isAssetKept") == Some(&Value::Bool(true)) {
        return Err(CoreError::invalid("an asset released into another folder (isAssetKept) is not done by this core"));
    }
    let key = text_arg(args, "key");
    let item_id = object.record_of(&key)?.map(|one| one.item_id).unwrap_or_default();
    object.item_remove(&key)?;
    write_result(object.page(), object.id(), &[&entry_id_of(&object)?, &item_id])
}

fn asset_purge(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    object.item_purge(&text_arg(args, "key"))?;
    write_result(object.page(), object.id(), &[&entry_id_of(&object)?])
}

fn asset_attach(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let place = object.item_attach(&text_arg(args, "itemId"), &text_arg(args, "kind"), &text_arg(args, "key"), &text_arg(args, "name"), &text_list_arg(args, "pathList").unwrap_or_default())?;
    write_result(object.page(), object.id(), &[&place.record.item_id, &entry_id_of(&object)?])
}

fn asset_move(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let place = object.item_place_set(&text_arg(args, "key"), &text_arg(args, "groupPath"))?;
    write_result(object.page(), object.id(), &[&place.record.item_id, &entry_id_of(&object)?])
}

fn asset_meta_set(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let name = match args.get("name") {
        Some(Value::Null) => Some(String::new()),
        Some(value) => Some(text_of(Some(value))),
        None => None,
    };
    let path_list = text_list_arg(args, "pathList");
    object.item_record_set(&text_arg(args, "key"), name.as_deref(), path_list.as_deref(), text_opt(args, "kind"))?;
    write_result(object.page(), object.id(), &[&entry_id_of(&object)?])
}

fn partition_create(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    object.partition_create(&text_arg(args, "partition"))?;
    Ok(json!({ "id": object.id(), "itemList": [] }))
}

fn list_ensure(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    object.list_ensure(&text_arg(args, "groupPath"))?;
    Ok(json!({ "id": object.id(), "itemList": [] }))
}

fn partition_rename(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    object.partition_rename(&text_arg(args, "partitionFrom"), &text_arg(args, "partitionTo"))?;
    Ok(json!({ "id": object.id(), "itemList": [] }))
}

fn partition_delete(args: &Value) -> CoreResult<Value> {
    let object = object_of(args)?;
    let deleted_list = object.partition_delete(&text_arg(args, "partition"))?;
    write_result(object.page(), object.id(), &deleted_list.iter().map(String::as_str).collect::<Vec<_>>())
}

// ---------- the config layers ----------

fn config_of(args: &Value) -> CoreResult<AppConfig> {
    let name = text_arg(args, "name");
    if name.is_empty() {
        return Err(CoreError::invalid("name is required: the name of the config object"));
    }
    Ok(AppConfig::new(&page_of(args)?, &name, &text_arg(args, "app"), args.get("keyList").and_then(Value::as_array).cloned().unwrap_or_default()))
}

fn config_stack(args: &Value) -> CoreResult<Value> {
    let stack = config_of(args)?.stack()?;
    Ok(json!({
        "value": stack.value,
        "sourceByKey": stack.source_by_key,
        "layerOrder": stack.layer_order,
        "problemList": stack.problem_list.iter().map(|one| json!({ "layer": one.layer, "partition": one.partition, "key": one.key, "kind": one.kind, "message": one.message })).collect::<Vec<_>>(),
        "layerList": stack.layer_list.iter().map(|one| json!({ "key": one.key, "partition": one.partition, "label": one.label, "order": one.order, "isDisabled": one.is_disabled, "value": one.value })).collect::<Vec<_>>(),
        "declareList": stack.declare_list,
    }))
}

fn config_value_set(args: &Value) -> CoreResult<Value> {
    let layer = config_of(args)?.value_set(&text_arg(args, "key"), args.get("value").unwrap_or(&Value::Null))?;
    Ok(json!({ "layer": layer }))
}

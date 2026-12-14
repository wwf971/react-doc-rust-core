<!-- The library as an app embeds it: a doc page folder, frontend objects, items of text and of bytes, the config layers. The public api with its signatures, and an example. Parent document: core.md -->

# Embedding the core

An app with a Rust backend keeps its data as react-doc keeps it, with no react-doc process: a doc page folder holding frontend objects, each item a folder of plain files with its versions (`@react-doc/main/doc_page_impl_desktop.md#the-semantic-model-is-frontend-objects`). The crate `react-doc-core` (library `react_doc_core`) writes exactly those files, the storage type file-tree, and a doc page served by react-doc reads them like any object.

```toml
# Cargo.toml of the app
[dependencies]
react-doc-core = { path = "../../react-doc-core-rust/core" }     # the path from the app's crate
serde_json = { version = "1", features = ["preserve_order"] }
```

The library has no feature to turn on for this, starts no thread and no process, and keeps nothing read between two calls: **every call reads the folder as it stands**, so what another process wrote (a second window, react-doc's development server) is seen at once.

## What an app does, in order

```rust
use react_doc_core::{AppConfig, DocPage, DocPageInit, ItemWrite, ObjectCreate, ObjectItemCreate};
use react_doc_core::asset::SaveMode;
use serde_json::json;

// 1. the doc page of the data folder: made when the folder has no entry, found otherwise
let mut page = DocPage::ensure("/data/workspace", &DocPageInit {
    alias: "workspace".into(),
    title: "Workspace".into(),
    package_list: vec!["app-config".into()],      // the packages a served page needs for these objects
    ..Default::default()
})?;

// 2. the types of the app (the type.yaml of its react-doc package), so the layer knows its
//    partitions and kinds; a doc page serving the folder finds them in the package itself
page.type_text_add("my-app/type.yaml", include_str!("../package/type.yaml"));

// 3. an object: found by its type and name, made the first time
let object = page.object_ensure(&ObjectCreate {
    type_id: "my-app.library".into(),
    name: "Library".into(),
    description: "what the app keeps".into(),
    ..Default::default()
})?;

// 4. a text item (yaml): key unique in the object, placed in the folder of its kind, in the
//    default partition of the type
let mut input = ObjectItemCreate::text("record", "record-1", "yaml");
input.name = "First".into();
input.path_list = vec!["/record/first".into()];
object.item_create(&input, b"title: First\ncount: 1\n")?;

// 5. a bytes item: a file with its media type and extension
let mut input = ObjectItemCreate::bytes("picture", "", "image/png", "png");   // key: picture-1
input.partition = "real".into();
let picture = object.item_create(&input, &png_bytes)?;

// 6. read
let data = object.item_data_read("record-1")?;                  // serde_json::Value
let text = object.item_text_read("record-1")?;
let bytes = object.item_bytes_read(&picture.record.key)?;
let file = object.item_file_of(&picture.record.key, "head")?;   // the path of the version file
for item in object.item_list()? { /* item.record.key, item.partition, item.meta */ }

// 7. write: unchanged data writes nothing; in place by default, a new version when asked
object.item_text_write("record-1", "title: First\ncount: 2\n")?;
object.item_write("record-1", b"title: First\ncount: 3\n",
    &ItemWrite { mode: Some(SaveMode::NewVersion), note: Some("counted".into()), ..Default::default() })?;

// 8. remove: a mark (its files stay), or for good
object.item_remove("record-1")?;
object.item_purge(&picture.record.key)?;

// 9. the config of the app: its defaults until something is set
let config = AppConfig::new(&page, "Config", "my-app", vec![
    json!({ "key": "view.theme", "type": "enum", "default": "auto", "valueList": ["auto", "light", "dark"] }),
    json!({ "key": "save.quality", "type": "number", "default": 90, "min": 1, "max": 100 }),
]);
let theme = config.value_get("view.theme")?;                    // "auto": nothing was written
config.value_set("view.theme", &json!("dark"))?;                // makes the object, declare.my-app, local.main
```

Every function answers `CoreResult<T>` (`Result<T, CoreError>`); `CoreError { code, message, data }` carries the code of react-doc's asset layer:

| code | constant (`react_doc_core::answer`) | |
| --- | --- | --- |
| -1 | `CODE_INVALID` | the request is wrong: a value of the wrong form, a key taken, a lock in the way |
| -2 | `CODE_CHANGED` | the data changed since it was read (`hash_base`): nothing was overwritten |
| -3 | `CODE_NOT_FOUND` | what is named does not exist |
| -4 | `CODE_READ_ONLY` | a read-only doc page (a package) |
| -5 | `CODE_OWNED` | a place in a folder an object owns, asked by another layer |
| -6 | `CODE_STORAGE` | a partition held by a storage type this core does not hold (anything but file-tree) |
| -9 | `CODE_INTERNAL` | a file that cannot be read or written |

`Answer::of(result)` turns a `CoreResult<Value>` into `{ code, message?, data? }` for a transport.

## The api

### The doc page: `react_doc_core::DocPage`

```rust
DocPage::at(dir) -> DocPage                                   // with or without an entry: objects are kept all the same
DocPage::open(dir) -> CoreResult<DocPage>                     // -3 when the folder has no entry
DocPage::ensure(dir, &DocPageInit) -> CoreResult<DocPage>     // entry, source rules, side panel, index.md, .gitignore made when missing

pub struct DocPageInit { alias, title, package_list: Vec<String>, home_text }
pub struct DocPage { dir, entry_file: Option<PathBuf>, alias, root_alias, is_read_only, is_git_ignore_checked, .. }

page.type_text_add(place: &str, text: &str)                   // a type.yaml text the folder does not hold (a package's)
page.type_file_add(path: &Path) -> CoreResult<()>
page.type_registry() -> TypeRegistry                          // .doc-page/type.yaml, each object's type.yaml, what was added

page.object_list() -> CoreResult<Vec<ObjectInfo>>             // { id, entry_id, dir, name, type_id, description }
page.object_open(id_or_ref: &str) -> CoreResult<ObjectFrontend>
page.object_find(type_id: &str, name: &str) -> CoreResult<Option<ObjectFrontend>>
page.object_create(&ObjectCreate) -> CoreResult<ObjectFrontend>
page.object_ensure(&ObjectCreate) -> CoreResult<ObjectFrontend>   // found by type and name, else made

pub struct ObjectCreate { type_id, name, description, metadata: Map<String, Value>, id: Option<String> }

page.asset_store() -> AssetStore                              // the store of the whole doc page (asset/ and every object)
```

- **A type is known before an object of it is made**: `object_create` refuses a type that is not `frontend.object` or declared below it (-1), as react-doc does. The app adds the `type.yaml` of its package with `type_text_add`.
- `is_git_ignore_checked` (default false): a write into a partition its type keeps out of git (`isGitIgnored`) asks `git check-ignore` first and is refused while git does not ignore the folder, as the page does. An app owning its data folder leaves it off.

### An object: `react_doc_core::ObjectFrontend`

```rust
object.id() -> &str                 object.reference() -> String        // frontend:{id}
object.dir() -> CoreResult<PathBuf>                                     // {id}--{name}: it follows the name
object.item_dir() -> CoreResult<PathBuf>
object.info() -> CoreResult<ObjectInfo>
object.entry() -> CoreResult<Entry>                                     // { name, type_id, description, metadata, asset_list }
object.entry_set(name: Option<&str>, description: Option<&str>, type_id: Option<&str>,
                 metadata: Option<Map<String, Value>>) -> CoreResult<Entry>     // in place; a new name renames the folder
object.metadata_merge(patch: &Map<String, Value>) -> CoreResult<Entry>          // a null value removes its key
object.problem_list() -> CoreResult<Vec<String>>                        // what its files say that does not read
object.delete(is_asset_kept: bool) -> CoreResult<Vec<String>>           // object.yaml says isDeleted; the folder stays; the items marked deleted

// partitions
object.partition_list() -> CoreResult<Vec<PartitionInfo>>   // { id, label, is_git_ignored, is_default, is_declared, is_present, item_count, storage_type }
object.partition_create(partition) / partition_ensure(partition) -> CoreResult<()>
object.list_ensure(group_path) -> CoreResult<()>            // a folder inside a partition with a list of its own (the core's own)
object.partition_rename(from, to) -> CoreResult<()>
object.partition_delete(partition) -> CoreResult<Vec<String>>           // the items marked deleted

// reading
object.record_list() -> CoreResult<Vec<ItemRecord>>         // { key, kind, item_id, name, path_list, list_group_path }
object.record_of(key) -> CoreResult<Option<ItemRecord>>
object.item_list() -> CoreResult<Vec<ItemPlace>>            // record + partition, group_path, item_dir, meta: one pass
object.item_of(key) -> CoreResult<ItemPlace>                // -3 for no such key
object.item_text_read(key) -> CoreResult<String>
object.item_data_read(key) -> CoreResult<Value>             // json for an item in json, yaml otherwise
object.item_bytes_read(key) -> CoreResult<Vec<u8>>
object.item_file_of(key, version) -> CoreResult<PathBuf>    // the file of a version: "head", an id, an alias
object.version_read(key, version) -> CoreResult<VersionData>   // { version_id, bytes, size, hash, is_text, text, metadata }
object.version_list_of(key) -> CoreResult<Vec<VersionMeta>>    // in the order they were made

// writing
object.item_create(&ObjectItemCreate, data: &[u8]) -> CoreResult<ItemPlace>
object.item_write(key, data: &[u8], &ItemWrite) -> CoreResult<ItemWritten>   // { version, is_new, is_changed }
object.item_text_write(key, text: &str) -> CoreResult<ItemWritten>
object.item_record_set(key, name: Option<&str>, path_list: Option<&[String]>, kind: Option<&str>) -> CoreResult<ItemRecord>
object.item_meta_set(key, change: &Value) -> CoreResult<ItemMeta>            // lang, contentType, saveMode, manager, feature, …
object.item_place_set(key, group_path) -> CoreResult<ItemPlace>              // moved: "example/book"; its record follows
object.item_remove(key) -> CoreResult<()>                                    // off its list, marked deleted, files kept
object.item_attach(item_id, kind, key, name, path_list: &[String]) -> CoreResult<ItemPlace>   // an item lying in the folder recorded
object.item_restore(item_id, kind, key, name, path_list: &[String]) -> CoreResult<ItemPlace>  // one removed before: its mark taken off, recorded again
object.item_purge(key) -> CoreResult<()>                                     // off its list, its folder removed

object.version_head_set(key, version) -> CoreResult<ItemMeta>                // the head moved (checkout)
object.version_remove(key, version) -> CoreResult<ItemMeta>                  // never the head, the only one, a locked one
object.version_lock_set(key, version, is_locked: bool) -> CoreResult<ItemMeta>
object.version_alias_set(key, version, alias: &str) -> CoreResult<ItemMeta>  // '' takes it away

pub struct ObjectItemCreate {
    kind, key, name, path_list: Vec<String>, partition, group_path: Option<String>,
    lang, content_type, file_ext, note, save_mode: Option<SaveMode>, manager: Option<OwnerRef>,
    dependency_list: Vec<Dependency>, version_metadata: Option<Value>, storage_preference: Option<String>,
}
ObjectItemCreate::text(kind, key, lang)                        // a text in a language: yaml, json, md, …
ObjectItemCreate::bytes(kind, key, content_type, file_ext)     // a file: lang '' (data in no language)

pub struct ItemWrite {
    mode: Option<SaveMode>,          // None: the save mode of the item (in place); a locked head: a new version
    note: Option<String>,
    hash_base: Option<String>,       // the head the writer started from: -2 when it changed meanwhile
    dependency_list: Option<Vec<Dependency>>, version_metadata: Option<Value>,
}
```

What each write does, in the words of react-doc:

| here | react-doc (the route of its asset api) | |
| --- | --- | --- |
| `page.object_create` | `object-frontend/create` | the entry asset first, `object.yaml` last: it makes the object exist |
| `entry_set`, `metadata_merge` | `object-frontend/meta/set` | the entry rewritten in place |
| `delete` | `object-frontend/delete` | |
| `item_create` | `object-frontend/asset/create` | the kind checked against the type (declared, its form: text or bytes, its languages, its path prefix), the key free, the paths unique, the partition one the type declares; the item in `item/{partition}/{groupPath of the kind}/{itemId}/`, declaring the object (`owner`); its record in the list nearest to it |
| `item_write` | `item/update` of the store | plus: data the head holds already writes nothing |
| `item_record_set` | `object-frontend/asset/meta/set` | |
| `item_place_set` | `object-frontend/asset/move` | |
| `item_remove` | `object-frontend/asset/remove` | soft: `isDeleted` in `item.yaml` |
| `item_attach` | `object-frontend/asset/attach`, for an item lying in the folder of the object | a deleted or locked item is refused, as by the page; an item coming from another folder is not moved in by this core |
| `item_restore` | `item/restore` of the store, then `asset/attach` | what brings back an item `item_remove` took out |
| `item_purge` | none: the page never removes the files of an item | the hard delete of the layer, the storage driver's `itemRemove`: for an app that owns its items |
| `list_ensure` | none: the page makes a list only in the first folder of a path | an app keeping a set of its assets apart in a folder inside a partition (`real/…`, `example/{set}`): the list there says which they are, and the assets created below it are recorded in it. Made empty; react-doc removes a list it leaves empty |
| `version_head_set` / `version_remove` / `version_lock_set` / `version_alias_set` | `version/checkout`, `version/delete`, `version/lock/set`, `version/alias/set` | |
| `partition_create` / `_rename` / `_delete` | `object-frontend/partition/create`, `/rename`, `/delete` | |

- **Keys**: letters, digits, `_`, `.`, `-`; a create naming none gets `{kind}-{n}`. A key never changes: relations between items are written in the data, by key.
- **`lang` says what the data is**: a language for a text (`yaml`, `json`, `md`, …), `''` for bytes. `ObjectItemCreate::default()` has `''`: a text item made without the helper names its language. A kind of the type checks it (a kind of data or text refuses bytes, a kind of bytes refuses a language).
- **Kinds and partitions come from the type.** With `kind` empty the only kind of the type is taken; with `partition` empty, its default partition; `group_path` None places the item in the folder its kind declares (`groupPath`).
- **Save modes**: a write naming no mode rewrites the head in place (the bytes before kept as `{versionId}.{ext}.bak`) unless the item says `saveMode: newVersion` (`ObjectItemCreate.save_mode`) or the head is locked. `SaveMode::NewVersion` keeps every state as a version.
- **`item.yaml.bak` and `{file}.bak`** are written before every rewrite, as the page does; a doc page's `.gitignore` keeps them out.

### The config layers: `react_doc_core::AppConfig`

The package app-config of react-doc (`@react-doc/package/app-config/doc/README.md`): an object of type `app-config.config` holding the declaration of the app (`declare.{app}`, partition `shared`) and its layers (`{partition}.{name}`); the stack is held to the cases of the package (`core/tests/fixture/app-config-case.json`).

```rust
AppConfig::new(page: &DocPage, name: &str, app: &str, key_list: Vec<Value>) -> AppConfig   // nothing read or written
config.stack() -> CoreResult<ConfigStack>       // { value, source_by_key, layer_order, problem_list, layer_list, declare_list }
config.value_get(key) -> CoreResult<Value>      // the final value; -3 for a key nothing declares
config.value_set(key, &Value) -> CoreResult<String>   // the layer written into; Value::Null removes the key from it
config.declare_write() -> CoreResult<()>        // declare.{app} made, or a new version when the declaration changed
config.object() -> CoreResult<Option<ObjectFrontend>>
```

- `key_list`: `[{ key (dotted), type: boolean | number | string | enum | string-list, default, label?, description?, valueList?, min?, max?, group? }]`.
- With no object the config is its defaults, and reading makes nothing. **The first `value_set` makes the object, the declaration and the layer `local.main`.**
- A write goes to the top-most enabled layer of the default partition (`local`). A value that is not one of its key is refused (-1) and nothing is written.
- The type `app-config.config` is known to the core itself (`app_config::data::APP_CONFIG_TYPE_TEXT`); name the package in `DocPageInit.package_list` (`app-config`) so that a served doc page draws the object.

### Below the objects

```rust
react_doc_core::asset::AssetStore       // the local store over folders: item_create, item_update, item_get, item_list,
                                        // item_meta_set, item_move, group_move, item_delete / item_restore / item_purge,
                                        // version_checkout / _delete / _lock_set / _alias_set / _metadata_set,
                                        // dependency_list_get / _set, dependent_list_get
react_doc_core::asset::item             // one item folder: item_meta_read, version_data_read, the same writes
react_doc_core::id                      // id_ms48_create(), id_ms48_is(), id_ms48_time_get()
react_doc_core::time                    // time_text_get(): 20261212_02252200+09
react_doc_core::yaml                    // yaml_parse, yaml_read, yaml_stringify (keys in their order)
react_doc_core::file                    // file_write_safe (.bak, .tmp, rename), file_write_atomic
react_doc_core::lock                    // write_guard_set(Some(Arc::new(|| …))): asked before every write of the object layer
```

**One writer at a time in a process**: every write of the object layer takes one lock (`lock::write_begin`), so two threads never rewrite one item list at once. Between processes there is no lock, as in react-doc: an app whose several windows write one data folder puts its lease in the guard (`write_guard_set`), which refuses a write before anything is written.

## What the core does not do for an app

- **A partition bound to another storage type** (`partition.yaml` naming file-pack or a remote point) is not entered: its items are not listed, and a write into it answers -6.
- **The content of a kind is checked by its form alone** (data, text or bytes; its languages; of bytes the media types, extensions and size; its path prefix): the schema a kind declares for its data is the page's to check when it reads the item.
- **Asset path patterns** (`/book/{sci-fi/frank-herbert/}dune`, `[a, b]`) are kept as they are written and compared as texts; a plain path is put in its canonical form.

The state of every other part of react-doc's local backend: [core_status.md](core_status.md).

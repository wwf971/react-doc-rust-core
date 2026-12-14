//! The frontend object layer as an app embeds it: an object made, items written, read, moved,
//! removed, and the files left on disk as react-doc keeps them.

mod common;

use react_doc_core::answer::{CODE_CHANGED, CODE_INVALID, CODE_NOT_FOUND};
use react_doc_core::asset::SaveMode;
use react_doc_core::yaml::yaml_read;
use react_doc_core::{DocPage, DocPageInit, ItemWrite, ObjectCreate, ObjectItemCreate};
use serde_json::{json, Map};
use std::fs;

fn page_of(name: &str) -> DocPage {
    let dir = common::scratch(name).join("workspace");
    let mut page = DocPage::ensure(&dir, &DocPageInit { alias: "workspace".into(), title: "Workspace".into(), ..Default::default() }).unwrap();
    page.type_text_add("the test", common::TYPE_TEXT);
    page
}

#[test]
fn an_object_keeps_its_items_as_the_asset_layer_keeps_them() {
    let page = page_of("object");
    assert!(page.object_list().unwrap().is_empty());
    assert_eq!(page.object_create(&ObjectCreate { type_id: "demo.unknown".into(), name: "x".into(), ..Default::default() }).unwrap_err().code, CODE_INVALID);
    let mut metadata = Map::new();
    metadata.insert("order".into(), json!(["a"]));
    let object = page.object_create(&ObjectCreate { type_id: "demo.shelf".into(), name: "Reading list".into(), description: "the books".into(), metadata, id: None }).unwrap();
    let dir = object.dir().unwrap();
    assert_eq!(dir.file_name().unwrap().to_str().unwrap(), format!("{}--Reading list", object.id()));
    let object_yaml = yaml_read(&dir.join("object.yaml")).unwrap().unwrap();
    assert_eq!(object_yaml["id"], object.id());
    let entry = object.entry().unwrap();
    assert_eq!((entry.name.as_str(), entry.type_id.as_str(), entry.description.as_str()), ("Reading list", "demo.shelf", "the books"));
    // the entry asset: an item at the top of the item folder, declaring the object as its entry
    let entry_meta = yaml_read(&dir.join("item").join(object_yaml["entry"].as_str().unwrap()).join("item.yaml")).unwrap().unwrap();
    assert_eq!(entry_meta["owner"], json!({ "ref": object.reference(), "role": "entry" }));
    assert_eq!(entry_meta["lang"], "yaml");

    // a text item: in the default partition, in the folder of its kind, recorded in the list of its partition
    let mut input = ObjectItemCreate::text("book", "", "yaml");
    input.name = "Dune".into();
    input.path_list = vec!["book//sci-fi/dune".into()];
    let book = object.item_create(&input, b"title: Dune\nyear: 1965\n").unwrap();
    assert_eq!((book.record.key.as_str(), book.partition.as_str(), book.group_path.as_str()), ("book-1", "real", "real/book"));
    assert_eq!(book.record.path_list, ["/book/sci-fi/dune"]);
    let list = yaml_read(&dir.join("item/real/item-list.yaml")).unwrap().unwrap();
    assert_eq!(list, json!({ "assetList": [{ "key": "book-1", "kind": "book", "itemId": book.record.item_id, "name": "Dune", "pathList": ["/book/sci-fi/dune"] }] }));
    let item_yaml = yaml_read(&dir.join("item/real/book").join(&book.record.item_id).join("item.yaml")).unwrap().unwrap();
    assert_eq!(item_yaml["owner"], json!({ "ref": object.reference() }));
    assert_eq!(item_yaml["versionList"][0]["dependencyList"], json!([]));
    assert_eq!(object.item_data_read("book-1").unwrap(), json!({ "title": "Dune", "year": 1965 }));

    // what the type does not take is refused before anything is written
    assert_eq!(object.item_create(&ObjectItemCreate::text("film", "", "yaml"), b"a: 1\n").unwrap_err().code, CODE_INVALID);
    assert_eq!(object.item_create(&ObjectItemCreate::text("book", "book-1", "yaml"), b"a: 1\n").unwrap_err().code, CODE_INVALID);
    assert_eq!(object.item_create(&ObjectItemCreate::text("book", "", "md"), b"a").unwrap_err().code, CODE_INVALID, "a book is yaml");
    assert_eq!(object.item_create(&ObjectItemCreate::bytes("book", "", "image/png", "png"), b"a").unwrap_err().code, CODE_INVALID, "a book is no file");
    let mut taken = ObjectItemCreate::text("book", "", "yaml");
    taken.path_list = vec!["/book/sci-fi/dune".into()];
    assert_eq!(object.item_create(&taken, b"a: 1\n").unwrap_err().code, CODE_INVALID, "a path names one item");
    let mut elsewhere = ObjectItemCreate::text("book", "", "yaml");
    elsewhere.partition = "other".into();
    assert_eq!(object.item_create(&elsewhere, b"a: 1\n").unwrap_err().code, CODE_INVALID, "a partition its type declares");

    // bytes: a file with its media type and extension, in another partition
    let mut input = ObjectItemCreate::bytes("cover", "cover-dune", "image/png", "png");
    input.partition = "example".into();
    let png = [0x89u8, b'P', b'N', b'G', 0, 255, 1, 2];
    let cover = object.item_create(&input, &png).unwrap();
    assert_eq!((cover.partition.as_str(), cover.group_path.as_str()), ("example", "example"));
    assert_eq!(object.item_bytes_read("cover-dune").unwrap(), png);
    let file = object.item_file_of("cover-dune", "head").unwrap();
    assert_eq!(file.extension().unwrap(), "png");
    assert_eq!(fs::read(&file).unwrap(), png);
    assert_eq!(object.item_text_read("cover-dune").unwrap_err().code, CODE_INVALID);

    // writes: unchanged data writes nothing; in place by default; a new version when asked
    let unchanged = object.item_text_write("book-1", "title: Dune\nyear: 1965\n").unwrap();
    assert!(!unchanged.is_changed && !unchanged.is_new);
    let in_place = object.item_text_write("book-1", "title: Dune\nyear: 1966\n").unwrap();
    assert!(in_place.is_changed && !in_place.is_new);
    assert_eq!(object.version_list_of("book-1").unwrap().len(), 1);
    let stale = object.item_write("book-1", b"x: 1\n", &ItemWrite { hash_base: Some(unchanged.version.hash.clone()), ..Default::default() }).unwrap_err();
    assert_eq!(stale.code, CODE_CHANGED);
    let new = object.item_write("book-1", b"title: Dune\nyear: 1965\nread: true\n", &ItemWrite { mode: Some(SaveMode::NewVersion), note: Some("read it".into()), ..Default::default() }).unwrap();
    assert!(new.is_new);
    let version_list = object.version_list_of("book-1").unwrap();
    assert_eq!(version_list.len(), 2);
    assert_eq!(version_list[1].note, "read it");
    assert_eq!(object.version_read("book-1", &version_list[0].version_id).unwrap().text.unwrap(), "title: Dune\nyear: 1966\n");

    // a locked head makes a new version of a write naming no mode
    object.version_lock_set("book-1", "head", true).unwrap();
    assert!(object.item_text_write("book-1", "title: Dune\n").unwrap().is_new);
    object.version_alias_set("book-1", &version_list[1].version_id, "as read").unwrap();
    assert_eq!(object.version_read("book-1", "as read").unwrap().version_id, version_list[1].version_id);
    object.version_lock_set("book-1", "as read", false).unwrap();
    object.version_head_set("book-1", "as read").unwrap();
    assert_eq!(object.item_data_read("book-1").unwrap()["read"], true);
    let head_before = object.item_of("book-1").unwrap().meta.unwrap().version_list[2].version_id.clone();
    object.version_remove("book-1", &head_before).unwrap();
    assert_eq!(object.version_list_of("book-1").unwrap().len(), 2);

    // the record: a name, paths, each unique in the object
    let record = object.item_record_set("book-1", Some("Dune (1965)"), Some(&["/book/sci-fi/dune".to_string(), "/author/frank-herbert/dune".to_string()]), None).unwrap();
    assert_eq!(record.path_list.len(), 2);
    assert_eq!(object.record_of("book-1").unwrap().unwrap().name, "Dune (1965)");

    // moved to another partition: the folder moves, the record follows to the list of its new place
    let moved = object.item_place_set("book-1", "example/book").unwrap();
    assert_eq!((moved.partition.as_str(), moved.record.list_group_path.as_deref()), ("example", Some("example")));
    assert!(!dir.join("item/real").exists(), "a folder left with nothing goes, its list too");
    assert_eq!(object.record_list().unwrap().iter().map(|one| one.key.as_str()).collect::<Vec<_>>(), ["cover-dune", "book-1"]);

    // partitions as the object has them
    let partition_list = object.partition_list().unwrap();
    assert_eq!(partition_list.iter().map(|one| (one.id.as_str(), one.is_present, one.item_count, one.is_default)).collect::<Vec<_>>(), [("example", true, 2, false), ("real", false, 0, true)]);
    object.partition_ensure("real").unwrap();
    assert!(dir.join("item/real/item-list.yaml").is_file());
    assert_eq!(object.partition_create("real").unwrap_err().code, CODE_INVALID);

    // removed: off its list, marked deleted, its files kept; attached again; purged for good
    object.item_remove("cover-dune").unwrap();
    assert!(object.record_of("cover-dune").unwrap().is_none());
    let cover_dir = dir.join("item/example").join(&cover.record.item_id);
    assert_eq!(yaml_read(&cover_dir.join("item.yaml")).unwrap().unwrap()["isDeleted"], true);
    assert_eq!(object.item_attach(&cover.record.item_id, "cover", "cover-dune", "", &[]).unwrap_err().code, CODE_INVALID, "a deleted item is restored first");
    let again = object.item_restore(&cover.record.item_id, "cover", "cover-dune", "", &[]).unwrap();
    assert!(again.is_found());
    assert_eq!(object.item_bytes_read("cover-dune").unwrap(), png);
    object.item_purge("cover-dune").unwrap();
    assert!(!cover_dir.exists());
    assert_eq!(object.item_of("cover-dune").unwrap_err().code, CODE_NOT_FOUND);

    // the entry: metadata merged, a new name renames the folder
    let mut patch = Map::new();
    patch.insert("order".into(), serde_json::Value::Null);
    patch.insert("shown".into(), json!(true));
    assert_eq!(serde_json::Value::Object(object.metadata_merge(&patch).unwrap().metadata), json!({ "shown": true }));
    object.entry_set(Some("データ"), None, None, None).unwrap();
    assert_eq!(object.dir().unwrap().file_name().unwrap().to_str().unwrap(), format!("{}--demo.shelf", object.id()), "a name with no ASCII gives way to the type");
    assert_eq!(page.object_find("demo.shelf", "データ").unwrap().unwrap().id(), object.id());
    assert!(object.problem_list().unwrap().is_empty());

    // found again by a second handle, and by the store of the whole doc page
    let second = page.object_open(&object.reference()).unwrap();
    assert_eq!(second.item_data_read("book-1").unwrap()["title"], "Dune");
    let store = page.asset_store();
    assert_eq!(store.item_get(&book.record.item_id).unwrap().folder_owner.unwrap().reference, object.reference());

    // deleted: its folder stays, saying so; its items are marked
    let deleted = object.delete(false).unwrap();
    assert!(deleted.len() == 2 && deleted.contains(&book.record.item_id), "the entry and the book: every item declaring the object");
    assert!(page.object_list().unwrap().is_empty());
    assert_eq!(page.object_open(object.id()).unwrap_err().code, CODE_NOT_FOUND);
    assert!(store.item_get(&book.record.item_id).unwrap().meta.is_deleted);
    fs::remove_dir_all(page.dir.parent().unwrap()).unwrap();
}

#[test]
fn what_another_process_wrote_is_read() {
    let page = page_of("other-process");
    let object = page.object_ensure(&ObjectCreate { type_id: "demo.shelf".into(), name: "Shelf".into(), ..Default::default() }).unwrap();
    assert_eq!(page.object_ensure(&ObjectCreate { type_id: "demo.shelf".into(), name: "Shelf".into(), ..Default::default() }).unwrap().id(), object.id());
    let note = object.item_create(&ObjectItemCreate::text("note", "note-a", "md"), b"# a\n").unwrap();
    // a list written by hand, as another process (or a person) would: a second record of the same item is left out and said
    let list_file = object.item_dir().unwrap().join("real/item-list.yaml");
    let text = fs::read_to_string(&list_file).unwrap();
    fs::write(&list_file, format!("{text}  - {{ key: note-b, kind: note, itemId: {} }}\n  - {{ key: gone, kind: note, itemId: w5j7pmy0gul }}\n", note.record.item_id)).unwrap();
    assert_eq!(object.record_list().unwrap().iter().map(|one| one.key.as_str()).collect::<Vec<_>>(), ["note-a", "gone"]);
    assert_eq!(object.problem_list().unwrap().len(), 1);
    let gone = object.item_of("gone").unwrap();
    assert!(!gone.is_found() && gone.item_dir.is_none());
    // listed and gone from the folder: taking it off the list is all there is to do
    object.item_remove("gone").unwrap();
    assert_eq!(object.record_list().unwrap().len(), 1);
    fs::remove_dir_all(page.dir.parent().unwrap()).unwrap();
}

#[test]
fn a_folder_inside_a_partition_keeps_a_list_of_its_own() {
    let page = page_of("list-ensure");
    let object = page.object_ensure(&ObjectCreate { type_id: "demo.shelf".into(), name: "Shelf".into(), ..Default::default() }).unwrap();
    object.list_ensure("example/set-1").unwrap();
    // made empty, beside the partition's own; asked again, nothing changes
    let item_dir = object.item_dir().unwrap();
    assert!(item_dir.join("example/item-list.yaml").is_file() && item_dir.join("example/set-1/item-list.yaml").is_file());
    object.list_ensure("example/set-1").unwrap();
    // an asset created below it is recorded there, one beside it in the partition's list
    let mut input = ObjectItemCreate::text("book", "in-set", "yaml");
    input.partition = "example".into();
    input.group_path = Some("set-1/book".into());
    assert_eq!(object.item_create(&input, b"title: a\n").unwrap().record.list_group_path.as_deref(), Some("example/set-1"));
    let mut input = ObjectItemCreate::text("book", "in-partition", "yaml");
    input.partition = "example".into();
    assert_eq!(object.item_create(&input, b"title: b\n").unwrap().record.list_group_path.as_deref(), Some("example"));
    // a partition the type does not declare, a folder inside an item: refused
    assert_eq!(object.list_ensure("elsewhere/set-1").unwrap_err().code, CODE_INVALID);
    let inside = object.item_of("in-set").unwrap().item_dir.unwrap();
    let relative = inside.strip_prefix(&item_dir).unwrap().to_string_lossy().replace('\\', "/");
    assert_eq!(object.list_ensure(&format!("{relative}/x")).unwrap_err().code, CODE_INVALID);
    fs::remove_dir_all(page.dir.parent().unwrap()).unwrap();
}

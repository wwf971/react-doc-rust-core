#![allow(dead_code)]
use std::path::PathBuf;

/// a folder of its own for one test, removed by the test when it passed
pub fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("react-doc-core-{}-{}-{}", name, std::process::id(), react_doc_core::id::id_ms48_create()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// the checkout of react-doc this core is aligned to: REACT_DOC_DIR, else the folder beside the
/// folder holding this repository; None when it is not there
pub fn react_doc_dir() -> Option<PathBuf> {
    let said = std::env::var("REACT_DOC_DIR").ok().map(PathBuf::from);
    let beside = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../react-doc");
    said.into_iter().chain([beside]).find(|dir| dir.join("main/frontend/plugin/doc-asset-store.ts").is_file())
}

pub const TYPE_TEXT: &str = "typeList:
  - id: demo.shelf
    label: Shelf
    partitionList:
      - { id: example, label: Example }
      - { id: real, label: My data, isGitIgnored: true, isDefault: true }
    kindList:
      - { id: book, label: Book, content: { form: data, langList: [yaml] }, pathPrefix: /book/, groupPath: book }
      - { id: cover, label: Cover, content: { form: bytes } }
      - { id: note, label: Note, content: { form: text, langList: [md] } }
";

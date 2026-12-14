//! The asset layer (react-doc main/doc_page_impl_asset.md): items with versions, kept as files of
//! the storage type file-tree, one folder per item.

pub mod item;
pub mod lang;
pub mod store;

pub use item::{Dependency, ItemEvent, ItemMeta, ItemNew, ItemUpdate, OwnerRef, SaveMode, VersionData, VersionMeta};
pub use store::{AssetFolder, AssetStore, ItemCreate};

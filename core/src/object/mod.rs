//! Frontend objects (react-doc main/doc_page_impl_obj_frontend.md): an object is a folder of a doc
//! page holding `object.yaml`, its entry asset, and its items with the item lists recording them.

pub mod entry;
pub mod frontend;

pub use entry::{Entry, ItemRecord};
pub use frontend::{ItemPlace, ItemWrite, ItemWritten, ObjectCreate, ObjectFrontend, ObjectInfo, ObjectItemCreate, PartitionInfo};

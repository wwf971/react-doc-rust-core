//! The local backend of react-doc in Rust. What it holds, and what of react-doc it does not yet:
//! `doc/core.md`, `doc/core_status.md`; the library as an app embeds it: `doc/core_embed.md`.

pub mod answer;
pub mod api;
pub mod app_config;
pub mod asset;
pub mod doc_page;
pub mod file;
pub mod id;
pub mod lock;
pub mod object;
#[cfg(feature = "server")]
pub mod server;
pub mod time;
pub mod type_file;
pub mod yaml;

pub use answer::{Answer, CoreError, CoreResult};
pub use app_config::AppConfig;
pub use doc_page::{DocPage, DocPageInit};
pub use object::{ItemPlace, ItemRecord, ItemWrite, ItemWritten, ObjectCreate, ObjectFrontend, ObjectInfo, ObjectItemCreate, PartitionInfo};

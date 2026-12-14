//! The settings of an app as config layers of a frontend object, stacked into the final config
//! (the package app-config of react-doc: `package/app-config/doc/README.md`). `data` is the stack,
//! pure, held to the cases of the package (`app-config-case.json`); `object` keeps the layers in an
//! object of type `app-config.config`.

pub mod data;
pub mod object;

pub use data::{ConfigLayer, ConfigProblem, ConfigStack};
pub use object::AppConfig;

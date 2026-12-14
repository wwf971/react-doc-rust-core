//! One shape for every answer: `{ code, message?, data? }`. Code 0 is success; a negative code says
//! what kind of refusal, as react-doc's asset layer numbers them (doc_page_impl_asset.md#the-store-api).

use serde::Serialize;
use serde_json::Value;
use std::fmt;

pub const CODE_OK: i32 = 0;
/// the request is wrong: a value missing or of the wrong form, a lock in the way
pub const CODE_INVALID: i32 = -1;
/// the data changed since it was read: nothing was overwritten
pub const CODE_CHANGED: i32 = -2;
/// what the request names does not exist
pub const CODE_NOT_FOUND: i32 = -3;
/// a read-only folder
pub const CODE_READ_ONLY: i32 = -4;
/// a place in a folder an object owns, asked by another layer
pub const CODE_OWNED: i32 = -5;
/// a place whose storage point cannot be used
pub const CODE_STORAGE: i32 = -6;
/// the core itself failed: a file that cannot be read or written
pub const CODE_INTERNAL: i32 = -9;

#[derive(Debug, Clone)]
pub struct CoreError {
    pub code: i32,
    pub message: String,
    pub data: Option<Value>,
}

pub type CoreResult<T> = Result<T, CoreError>;

impl CoreError {
    pub fn new(code: i32, message: impl Into<String>) -> CoreError {
        CoreError { code, message: message.into(), data: None }
    }
    pub fn invalid(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_INVALID, message)
    }
    pub fn changed(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_CHANGED, message)
    }
    pub fn not_found(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_NOT_FOUND, message)
    }
    pub fn read_only(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_READ_ONLY, message)
    }
    pub fn owned(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_OWNED, message)
    }
    pub fn storage(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_STORAGE, message)
    }
    pub fn internal(message: impl Into<String>) -> CoreError {
        CoreError::new(CODE_INTERNAL, message)
    }
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

impl std::error::Error for CoreError {}

impl From<std::io::Error> for CoreError {
    fn from(error: std::io::Error) -> CoreError {
        CoreError::internal(error.to_string())
    }
}

/// What an api answers, and what a transport sends as it is.
#[derive(Debug, Clone, Serialize)]
pub struct Answer {
    pub code: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Answer {
    pub fn ok(data: Value) -> Answer {
        Answer { code: CODE_OK, message: None, data: Some(data) }
    }
    pub fn error(error: &CoreError) -> Answer {
        Answer { code: error.code, message: Some(error.message.clone()), data: error.data.clone() }
    }
    pub fn of(result: CoreResult<Value>) -> Answer {
        match result {
            Ok(data) => Answer::ok(data),
            Err(error) => Answer::error(&error),
        }
    }
    pub fn is_ok(&self) -> bool {
        self.code == CODE_OK
    }
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

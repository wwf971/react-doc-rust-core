//! One writer at a time in a process: an item list is read, changed and written. Every write of
//! the object layer takes this lock; an app may put a guard before it (the lease of a data folder
//! shared by several windows: react-doc main/doc_page_impl_desktop.md#the-backend).

use crate::answer::CoreResult;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

type Guard = Arc<dyn Fn() -> CoreResult<()> + Send + Sync>;

static WRITE_LOCK: Mutex<()> = Mutex::new(());
static WRITE_GUARD: RwLock<Option<Guard>> = RwLock::new(None);

/// What every write asks first: `Err` refuses the write before anything is written. None: no guard.
pub fn write_guard_set(guard: Option<Guard>) {
    *WRITE_GUARD.write().unwrap_or_else(|poison| poison.into_inner()) = guard;
}

/// the guard asked, then the lock of the process taken; held until the answer is dropped
pub fn write_begin() -> CoreResult<MutexGuard<'static, ()>> {
    let guard = WRITE_GUARD.read().unwrap_or_else(|poison| poison.into_inner()).clone();
    if let Some(guard) = guard {
        guard()?;
    }
    Ok(WRITE_LOCK.lock().unwrap_or_else(|poison| poison.into_inner()))
}

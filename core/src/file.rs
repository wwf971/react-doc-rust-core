//! Files written whole or not at all, the way react-doc's store writes them (fileWriteSafe): what is
//! there is copied to `{file}.bak`, the new content written to `{file}.tmp` and renamed into place.

use crate::answer::{CoreError, CoreResult};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn path_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut text = path.as_os_str().to_os_string();
    text.push(suffix);
    PathBuf::from(text)
}

pub fn dir_make(path: &Path) -> CoreResult<()> {
    fs::create_dir_all(path).map_err(|error| CoreError::internal(format!("cannot make the folder {}: {error}", path.display())))
}

fn write_then_rename(path: &Path, content: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        dir_make(parent)?;
    }
    let tmp = path_with_suffix(path, ".tmp");
    let run = || -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(content)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    };
    run().map_err(|error| {
        let _ = fs::remove_file(&tmp);
        CoreError::internal(format!("cannot write {}: {error}", path.display()))
    })
}

/// the file written with its previous content kept beside it as `{file}.bak`
pub fn file_write_safe(path: &Path, content: &[u8]) -> CoreResult<()> {
    if path.exists() {
        fs::copy(path, path_with_suffix(path, ".bak"))
            .map_err(|error| CoreError::internal(format!("cannot keep a backup of {}: {error}", path.display())))?;
    }
    write_then_rename(path, content)
}

/// the file written whole, no backup kept (a file nobody rewrites by hand)
pub fn file_write_atomic(path: &Path, content: &[u8]) -> CoreResult<()> {
    write_then_rename(path, content)
}

pub fn text_read(path: &Path) -> CoreResult<String> {
    fs::read_to_string(path).map_err(|error| CoreError::internal(format!("cannot read {}: {error}", path.display())))
}

pub fn bytes_read(path: &Path) -> CoreResult<Vec<u8>> {
    fs::read(path).map_err(|error| CoreError::internal(format!("cannot read {}: {error}", path.display())))
}

/// (time changed in nanoseconds, size) of a file or folder; None when it is not there
pub fn stamp_of(path: &Path) -> Option<(u128, u64)> {
    let meta = fs::metadata(path).ok()?;
    let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((time, meta.len()))
}

/// the folders inside a folder that are not dot folders, sorted by name
pub fn dir_name_list(path: &Path) -> Vec<String> {
    let mut out: Vec<String> = match fs::read_dir(path) {
        Ok(read) => read
            .filter_map(|one| one.ok())
            .filter(|one| one.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
            .filter_map(|one| one.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

pub fn dir_is_empty(path: &Path) -> bool {
    fs::read_dir(path).map(|mut read| read.next().is_none()).unwrap_or(false)
}

pub(crate) fn bak_of(path: &Path) -> PathBuf {
    path_with_suffix(path, ".bak")
}

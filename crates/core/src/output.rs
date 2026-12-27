//! Result files. A tool writes to a temporary name next to the final one. Only a finished result
//! gets its real name, and a file that already exists is never replaced.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
use windows::core::HSTRING;

use crate::{Error, Result};

/// Every temporary file starts with this, so clean-up can recognize its own files.
pub const TEMP_PREFIX: &str = "~ots-";

/// An unfinished file or folder. It is deleted unless [`Pending::commit`] is called.
pub struct Pending {
    pub path: PathBuf,
    stem: String,
    extension: String,
    done: bool,
}

impl Pending {
    pub fn file(dir: &Path, stem: &str, extension: &str) -> Result<Self> {
        let pending = Self::new(dir, stem, extension);
        std::fs::File::create_new(&pending.path)?;
        Ok(pending)
    }

    pub fn folder(dir: &Path, name: &str) -> Result<Self> {
        let pending = Self::new(dir, name, "");
        std::fs::create_dir(&pending.path)?;
        Ok(pending)
    }

    fn new(dir: &Path, stem: &str, extension: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = format!("{:x}-{:x}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let extension = if extension.is_empty() { String::new() } else { format!(".{extension}") };
        Self { path: dir.join(format!("{TEMP_PREFIX}{id}{extension}")), stem: shorten(stem), extension, done: false }
    }

    pub fn size(&self) -> u64 {
        std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0)
    }

    /// Gives the result its real name, adding (2), (3), ... when that name is taken.
    pub fn commit(mut self) -> Result<PathBuf> {
        if self.path.is_file() && self.size() == 0 {
            return Err(Error::new("The result came out empty, so it was not saved."));
        }
        let dir = self.path.parent().expect("temporary files always have a folder");
        let target = move_to_free_name(&self.path, dir, &self.stem, &self.extension)?;
        self.done = true;
        Ok(target)
    }
}

/// Moves a finished file out of a temporary folder into `dir`, keeping its name if it is free.
pub fn keep(file: &Path, dir: &Path) -> Result<PathBuf> {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let extension = file.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    move_to_free_name(file, dir, &shorten(&stem), &extension)
}

fn move_to_free_name(from: &Path, dir: &Path, stem: &str, extension: &str) -> Result<PathBuf> {
    for n in 1..10_000 {
        let suffix = if n == 1 { String::new() } else { format!(" ({n})") };
        let target = dir.join(format!("{stem}{suffix}{extension}"));
        match move_without_replacing(from, &target) {
            Ok(()) => return Ok(target),
            Err(_) if target.exists() => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::new("There are too many files with this name already."))
}

impl Drop for Pending {
    fn drop(&mut self) {
        if !self.done {
            discard(&self.path);
        }
    }
}

/// Deletes a temporary file or folder. Refuses anything this app did not name itself.
pub fn discard(path: &Path) {
    let ours = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TEMP_PREFIX));
    if !ours {
        return;
    }
    let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
}

/// `std::fs::rename` would silently replace the target. This fails instead.
fn move_without_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    unsafe { MoveFileExW(&any_length(from)?, &any_length(to)?, MOVE_FILE_FLAGS(0)) }.map_err(Into::into)
}

/// The form of a path that Windows accepts beyond 260 characters.
fn any_length(path: &Path) -> std::io::Result<HSTRING> {
    let path = std::path::absolute(path)?.into_os_string();
    let text = path.to_string_lossy();
    let mut long = std::ffi::OsString::new();
    if text.starts_with(r"\\?\") {
        long.push(&path);
    } else if let Some(share) = text.strip_prefix(r"\\") {
        long.push(r"\\?\UNC\");
        long.push(share);
    } else {
        long.push(r"\\?\");
        long.push(&path);
    }
    Ok(HSTRING::from(long.as_os_str()))
}

/// Windows allows 255 characters per name. Leave room for " (2)" and the extension.
fn shorten(stem: &str) -> String {
    let mut out = String::new();
    let mut units = 0;
    for c in stem.chars() {
        units += c.len_utf16();
        if units > 200 {
            break;
        }
        out.push(c);
    }
    let out = out.trim_end_matches(['.', ' ']);
    if out.is_empty() { "result".into() } else { out.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_replaces_a_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "original").unwrap();
        let pending = Pending::file(dir.path(), "a", "txt").unwrap();
        std::fs::write(&pending.path, "new").unwrap();
        assert_eq!(pending.commit().unwrap(), dir.path().join("a (2).txt"));
        assert_eq!(std::fs::read_to_string(dir.path().join("a.txt")).unwrap(), "original");
    }

    #[test]
    fn unfinished_results_disappear() {
        let dir = tempfile::tempdir().unwrap();
        drop(Pending::file(dir.path(), "a", "txt").unwrap());
        drop(Pending::folder(dir.path(), "b").unwrap());
        assert!(Pending::file(dir.path(), "empty", "txt").unwrap().commit().is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn discard_only_touches_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("photo.jpg");
        std::fs::write(&other, "x").unwrap();
        discard(&other);
        assert!(other.exists());
    }

    #[test]
    fn shortens_long_names() {
        assert_eq!(shorten(&"ş".repeat(300)).chars().count(), 200);
        assert_eq!(shorten("a. "), "a");
        assert_eq!(shorten("..."), "result");
    }
}

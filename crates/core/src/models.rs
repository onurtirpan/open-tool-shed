//! AI models that are too big for the installer. The first tool that needs one downloads it into the
//! user's data folder. After that, the tool works offline.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::engine::sha256;
use crate::process::{CREATE_NO_WINDOW, read_tail};
use crate::{Error, Result};

pub struct Model {
    pub file: &'static str,
    /// Names one exact version, so the file behind it can't change.
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Returns the complete, checked model. Downloads it if it isn't there yet.
pub fn get(data_dir: &Path, model: &Model, on_progress: impl Fn(f64)) -> Result<PathBuf> {
    let dir = data_dir.join("models");
    let blocked = |e: std::io::Error| Error::new("The folder for AI models can't be written to.").detail(format!("{}: {e}", dir.display()));
    std::fs::create_dir_all(&dir).map_err(blocked)?;
    let path = dir.join(model.file);
    // Two jobs can need the same model. The second one waits and then finds it finished.
    let lock = File::create(path.with_extension("lock")).map_err(blocked)?;
    lock.lock()?;
    if is_intact(&path, model) {
        return Ok(path);
    }
    let part = path.with_extension("part");
    download(model, &part, on_progress)?;
    if !is_intact(&part, model) {
        std::fs::remove_file(&part)?;
        return Err(Error::new("The AI model arrived damaged, so it was not used. Try again."));
    }
    std::fs::rename(&part, &path)?;
    Ok(path)
}

/// A quick look without checking the contents.
pub fn is_there(data_dir: &Path, model: &Model) -> bool {
    std::fs::metadata(data_dir.join("models").join(model.file)).is_ok_and(|m| m.len() == model.bytes)
}

fn is_intact(path: &Path, model: &Model) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == model.bytes) && sha256(path).is_ok_and(|hash| hash == model.sha256)
}

/// Fills `part` up to the full size. What an earlier try left there is kept.
fn download(model: &Model, part: &Path, on_progress: impl Fn(f64)) -> Result<()> {
    const TRIES: usize = 3;
    let mut file = OpenOptions::new().create(true).append(true).open(part)?;
    let mut detail = String::new();
    for _ in 0..TRIES {
        let start = file.metadata()?.len();
        if start >= model.bytes {
            return Ok(());
        }
        detail = fetch(model, start, |chunk, done| {
            file.write_all(chunk)?;
            on_progress(done as f64 / model.bytes as f64);
            Ok(())
        })?;
    }
    if file.metadata()?.len() >= model.bytes {
        return Ok(());
    }
    let size = model.bytes as f64 / 1e6;
    Err(Error::new(format!(
        "This tool needs an AI model ({size:.0} MB), and it could not be downloaded. Check your internet connection and try again. It is only needed once."
    ))
    .detail(detail))
}

/// Runs the curl that comes with Windows from byte `start` on. Returns its error output.
fn fetch(model: &Model, start: u64, mut on_chunk: impl FnMut(&[u8], u64) -> Result<()>) -> Result<String> {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut child = Command::new(Path::new(&windows).join(r"System32\curl.exe"))
        // -q ignores the user's own curl settings.
        .args(["-q", "-sSfL", "--proto", "=https", "--proto-redir", "=https", "--connect-timeout", "20"])
        .args(["--speed-limit", "1000", "--speed-time", "30", "--range", &format!("{start}-"), "--", model.url])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new("The downloader of Windows (curl.exe) could not start, so the AI model could not be downloaded.").detail(e))?;
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let stderr = std::thread::spawn(move || read_tail(&mut stderr));
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let mut chunk = vec![0; 1 << 16];
    let mut done = start;
    let mut result = Ok(());
    while let Ok(n @ 1..) = stdout.read(&mut chunk) {
        // Never store more than expected, whatever the server sends. The checksum tells if it is right.
        let n = (n as u64).min(model.bytes - done);
        done += n;
        result = on_chunk(&chunk[..n as usize], done);
        if result.is_err() || done == model.bytes {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    result.map(|()| stderr.join().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: Model = Model {
        file: "hello.bin",
        url: "https://127.0.0.1:9/x",
        bytes: 5,
        sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824",
    };

    #[test]
    fn only_uses_intact_files() {
        let dir = tempfile::tempdir().unwrap();
        let get = || get(dir.path(), &HELLO, |_| {});
        let path = dir.path().join("models/hello.bin");
        assert!(get().unwrap_err().message.contains("could not be downloaded"));
        std::fs::write(&path, "hallo").unwrap();
        assert!(get().is_err());
        std::fs::write(path.with_extension("part"), "hallo").unwrap();
        assert!(get().unwrap_err().message.contains("damaged"));
        assert!(!path.with_extension("part").exists());
        std::fs::write(path.with_extension("part"), "hello").unwrap();
        assert_eq!(std::fs::read(get().unwrap()).unwrap(), b"hello");
        assert_eq!(get().unwrap(), path);
    }
}

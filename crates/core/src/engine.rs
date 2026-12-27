//! Finds, checks and updates the bundled programs.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::OrFail;
use crate::process;
use crate::{Error, Result};

const LOCK: &str = include_str!("../../../engines.lock.json");
const DOWNLOADER: &str = "yt-dlp.exe";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Engines {
    /// Installed with the app. Never changed by it.
    pub dir: PathBuf,
    /// Per-user folder, home of a newer downloader if one was fetched.
    pub data_dir: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub name: String,
    pub version: String,
    pub license: String,
    pub source: String,
    pub ok: bool,
}

#[derive(Deserialize)]
struct Lock {
    engines: Vec<LockedEngine>,
}

#[derive(Deserialize)]
struct LockedEngine {
    id: String,
    name: String,
    version: String,
    license: String,
    source: String,
}

#[derive(Deserialize)]
struct Manifest {
    files: Vec<ManifestFile>,
}

#[derive(Deserialize)]
struct ManifestFile {
    name: String,
    engine: String,
    sha256: String,
}

impl Engines {
    pub fn path(&self, file: &str) -> Result<PathBuf> {
        let path = self.dir.join(file);
        if path.is_file() {
            return Ok(path);
        }
        Err(Error::new("A part of the app is missing. An antivirus may have removed it. Reinstall the app to fix this.").detail(path.display()))
    }

    pub fn command(&self, file: &str) -> Result<Command> {
        Ok(Command::new(self.path(file)?))
    }

    /// Compares every installed file with the checksum recorded when the app was built.
    pub fn check(&self) -> Result<Vec<Status>> {
        let manifest = std::fs::read(self.path("manifest.json")?)?;
        let manifest: Manifest =
            serde_json::from_slice(&manifest).or_fail("The list of installed parts is damaged. Reinstall the app to fix this.")?;
        Ok(locked()
            .into_iter()
            .map(|engine| {
                let mut files = manifest.files.iter().filter(|f| f.engine == engine.id).peekable();
                let ok = files.peek().is_some() && files.all(|f| sha256(&self.dir.join(&f.name)).is_ok_and(|hash| hash == f.sha256));
                let version = if engine.id == "yt-dlp" { self.downloader_version() } else { engine.version };
                Status { name: engine.name, version, license: engine.license, source: engine.source, ok }
            })
            .collect())
    }

    /// The newest working downloader: a fetched one if it is newer than the bundled one.
    pub fn downloader(&self) -> Result<PathBuf> {
        match self.updated_downloader() {
            Some((path, _)) => Ok(path),
            None => self.path(DOWNLOADER),
        }
    }

    pub fn downloader_version(&self) -> String {
        self.updated_downloader().map_or_else(bundled_downloader_version, |(_, version)| version)
    }

    fn updated_downloader(&self) -> Option<(PathBuf, String)> {
        let path = self.data_dir.join("engines").join(DOWNLOADER);
        let version = std::fs::read_to_string(path.with_extension("version")).ok()?;
        // Versions are dates like 2026.12.12, so text order is date order.
        (path.is_file() && version > bundled_downloader_version()).then_some((path, version))
    }

    /// Lets yt-dlp update a private copy of itself. It checks the download against the project's
    /// published checksums. The copy is only used once it has proven that it runs.
    pub fn update_downloader(&self) -> Result<String> {
        const FAILED: &str = "The downloader could not be updated. Check your internet connection and try again.";
        let dir = self.data_dir.join("engines");
        std::fs::create_dir_all(&dir)?;
        let candidate = dir.join("yt-dlp-new.exe");
        std::fs::copy(self.downloader()?, &candidate)?;

        let update = process::run(Command::new(&candidate).args(["--ignore-config", "-U"]), None, |_| {})?;
        if update.code != 0 {
            return Err(Error::new(FAILED).detail(update.stderr));
        }
        let mut version = String::new();
        let check = process::run(Command::new(&candidate).args(["--ignore-config", "--version"]), None, |line| version = line.to_string())?;
        if check.code != 0 || !is_version(&version) {
            return Err(Error::new(FAILED).detail(check.stderr));
        }
        let target = dir.join(DOWNLOADER);
        std::fs::rename(&candidate, &target)
            .or_fail("The new downloader could not be put in place. Wait until all downloads are finished and try again.")?;
        std::fs::write(target.with_extension("version"), &version)?;
        Ok(version)
    }
}

fn is_version(text: &str) -> bool {
    text.len() >= 10 && text.starts_with("20") && text.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn locked() -> Vec<LockedEngine> {
    serde_json::from_str::<Lock>(LOCK).expect("engines.lock.json is checked by a test").engines
}

fn bundled_downloader_version() -> String {
    locked().into_iter().find(|e| e.id == "yt-dlp").map(|e| e.version).unwrap_or_default()
}

pub fn sha256(path: &Path) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_file_is_valid() {
        assert_eq!(locked().len(), 11);
        assert!(is_version(&bundled_downloader_version()));
    }

    #[test]
    fn uses_an_updated_downloader_only_when_newer() {
        let dir = tempfile::tempdir().unwrap();
        let engines = Engines { dir: dir.path().join("app"), data_dir: dir.path().into() };
        std::fs::create_dir_all(dir.path().join("engines")).unwrap();
        std::fs::create_dir_all(&engines.dir).unwrap();
        std::fs::write(engines.dir.join(DOWNLOADER), "old").unwrap();
        std::fs::write(dir.path().join("engines").join(DOWNLOADER), "new").unwrap();
        for (version, updated) in [("2020.01.01", false), ("2099.01.01", true)] {
            std::fs::write(dir.path().join("engines/yt-dlp.version"), version).unwrap();
            assert_eq!(engines.downloader().unwrap().starts_with(dir.path().join("engines")), updated, "{version}");
        }
    }
}

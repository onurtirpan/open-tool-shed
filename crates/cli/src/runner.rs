//! Runs jobs for the command line and the MCP server, with the same queue as the app.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

use ots_core::engine::Engines;
use ots_core::jobs::{Job, Jobs, Setup};
use ots_core::worker::{Folders, Request};
use ots_core::{Error, Result, needs};

/// Same folder as the app uses for its own data.
const DATA_FOLDER: &str = "io.github.open-tool-shed";

pub struct Runner {
    pub jobs: Jobs,
    engines: Engines,
}

impl Runner {
    /// `on_change` hears about every step of every job.
    pub fn new(on_change: impl Fn(&Job) + Send + Sync + 'static) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let data_dir = data_dir();
        std::fs::create_dir_all(&data_dir)?;
        adopt_abandoned_journals(&data_dir);
        let journal = data_dir.join(format!("unfinished-{}.txt", std::process::id()));
        let engines = Engines { dir: exe.with_file_name("engines"), data_dir };
        Ok(Self { jobs: Jobs::new(Setup { worker: exe, journal, on_change: Box::new(on_change) }), engines })
    }

    /// Runs one request to the end. `Receiver` gives progress until every job is finished.
    pub fn with_updates() -> Result<(Self, Receiver<Job>)> {
        let (sender, receiver) = channel();
        let sender = Mutex::new(sender);
        let runner = Self::new(move |job| {
            let _ = sender.lock().unwrap_or_else(|e| e.into_inner()).send(job.clone());
        })?;
        Ok((runner, receiver))
    }

    pub fn start(&self, request: Request, out_dir: Option<PathBuf>, fallback_dir: PathBuf) -> Result<Vec<Job>> {
        if let Some(dir) = &out_dir {
            std::fs::create_dir_all(dir).map_err(|e| Error::new("The output folder could not be created.").detail(e))?;
        }
        self.jobs.add(request, &Folders { engines: self.engines.clone(), out_dir, fallback_dir })
    }
}

/// What this PC can't run of a tool, in words. Empty if everything works.
pub fn limits_of(tool: &str) -> String {
    let limits = needs::limits(&data_dir());
    let lines = limits.iter().filter(|limit| limit.tool == tool).map(|limit| match limit.choice {
        Some((field, value)) => format!("Not on this PC: --{field} {value}. {}", limit.reason),
        None => format!("Not on this PC. {}", limit.reason),
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_else(|| std::env::temp_dir().into())).join(DATA_FOLDER)
}

/// A command that was killed can't clean up after itself, so the next one does. Journals of
/// commands that still run are left alone.
fn adopt_abandoned_journals(data_dir: &Path) {
    for entry in std::fs::read_dir(data_dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let pid = name.strip_prefix("unfinished-").and_then(|n| n.strip_suffix(".txt")).and_then(|n| n.parse().ok());
        if pid.is_some_and(|pid| !is_running(pid)) {
            ots_core::jobs::clean_up_after_crash(&entry.path());
        }
    }
}

fn is_running(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    unsafe {
        let process = match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(process) => process,
            // It exists, but belongs to an administrator.
            Err(error) => return error.code() == E_ACCESSDENIED,
        };
        let running = WaitForSingleObject(process, 0) == WAIT_TIMEOUT;
        let _ = CloseHandle(process);
        running
    }
}

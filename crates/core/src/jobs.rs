//! The app side of a job: a queue, and one worker process per job.
//! A crash, a hang or a huge file only affects that process, never the app.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use serde::Serialize;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows::core::Owned;

use crate::process::{CREATE_NO_WINDOW, read_tail};
use crate::tool::{Input, Outcome};
use crate::worker::{Event, FLAG, Folders, Request};
use crate::{Error, Result, output, tools};

/// Keeps the PC usable while a video is being encoded.
const BELOW_NORMAL_PRIORITY: u32 = 0x0000_4000;
const PARALLEL_JOBS: usize = 2;

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: u64,
    pub tool: String,
    pub inputs: Vec<PathBuf>,
    pub state: State,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "name", rename_all = "camelCase")]
pub enum State {
    Waiting,
    Running { progress: f64 },
    Done { outcome: Outcome },
    Failed { error: Error },
    Cancelled,
}

impl State {
    pub fn is_finished(&self) -> bool {
        !matches!(self, Self::Waiting | Self::Running { .. })
    }
}

pub struct Setup {
    /// A program that runs [`crate::worker::main`] when started with [`FLAG`].
    pub worker: PathBuf,
    /// Lists temporary files of running jobs, so they can be removed after a crash or power cut.
    pub journal: PathBuf,
    pub on_change: Box<dyn Fn(&Job) + Send + Sync>,
}

struct Entry {
    job: Job,
    request: Request,
    folders: Folders,
    process: Option<Arc<KillGroup>>,
}

#[derive(Default)]
struct Shared {
    next_id: u64,
    entries: VecDeque<Entry>,
    temps: Vec<(u64, PathBuf)>,
}

struct Inner {
    setup: Setup,
    shared: Mutex<Shared>,
    wake: Condvar,
}

#[derive(Clone)]
pub struct Jobs(Arc<Inner>);

impl Jobs {
    pub fn new(setup: Setup) -> Self {
        clean_up_after_crash(&setup.journal);
        let jobs = Self(Arc::new(Inner { setup, shared: Mutex::default(), wake: Condvar::new() }));
        for _ in 0..PARALLEL_JOBS {
            let jobs = jobs.clone();
            std::thread::spawn(move || {
                loop {
                    jobs.run_next();
                }
            });
        }
        jobs
    }

    /// Queues the work. Tools that take one file at a time get one job per file.
    pub fn add(&self, request: Request, folders: &Folders) -> Result<Vec<Job>> {
        let tool = tools::find(&request.tool).ok_or_else(|| Error::new("This tool doesn't exist."))?;
        let requests: Vec<Request> = match tool.input {
            Input::EachFile { .. } => request.inputs.iter().map(|path| Request { inputs: vec![path.clone()], ..request.clone() }).collect(),
            _ => vec![request],
        };
        let mut shared = self.lock();
        let mut added = Vec::new();
        for request in requests {
            shared.next_id += 1;
            let job = Job { id: shared.next_id, tool: request.tool.clone(), inputs: request.inputs.clone(), state: State::Waiting };
            added.push(job.clone());
            shared.entries.push_back(Entry { job, request, folders: folders.clone(), process: None });
        }
        drop(shared);
        self.0.wake.notify_all();
        Ok(added)
    }

    pub fn list(&self) -> Vec<Job> {
        self.lock().entries.iter().map(|e| e.job.clone()).collect()
    }

    pub fn cancel(&self, id: u64) {
        let mut shared = self.lock();
        let Some(entry) = shared.entries.iter_mut().find(|e| e.job.id == id && !e.job.state.is_finished()) else { return };
        entry.job.state = State::Cancelled;
        if let Some(process) = &entry.process {
            process.kill();
        }
        let job = entry.job.clone();
        drop(shared);
        (self.0.setup.on_change)(&job);
    }

    pub fn clear_finished(&self) {
        self.lock().entries.retain(|e| !e.job.state.is_finished());
    }

    /// Stops everything and removes unfinished files. For when the app closes.
    pub fn shut_down(&self) {
        let running: Vec<u64> = self.list().iter().filter(|j| !j.state.is_finished()).map(|j| j.id).collect();
        for id in running {
            self.cancel(id);
        }
        let temps = std::mem::take(&mut self.lock().temps);
        for (_, path) in temps {
            discard_with_patience(&path);
        }
        let _ = std::fs::remove_file(&self.0.setup.journal);
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        // A panic while holding the lock can't leave this simple data half-changed.
        self.0.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run_next(&self) {
        let mut shared = self.lock();
        let (id, request, folders, process) = loop {
            if let Some(entry) = shared.entries.iter_mut().find(|e| matches!(e.job.state, State::Waiting)) {
                match KillGroup::new() {
                    Ok(group) => {
                        let group = Arc::new(group);
                        entry.process = Some(group.clone());
                        entry.job.state = State::Running { progress: 0.0 };
                        break (entry.job.id, entry.request.clone(), entry.folders.clone(), group);
                    }
                    Err(e) => {
                        let id = entry.job.id;
                        drop(shared);
                        self.set(id, State::Failed { error: Error::new("Windows could not start the job.").detail(e) });
                        shared = self.lock();
                        continue;
                    }
                }
            }
            shared = self.0.wake.wait(shared).unwrap_or_else(|e| e.into_inner());
        };
        drop(shared);
        self.set(id, State::Running { progress: 0.0 });

        // Don't let the PC fall asleep halfway through.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        let state = match self.run_worker(id, &request, &folders, &process) {
            Ok(outcome) => State::Done { outcome },
            Err(error) => State::Failed { error },
        };
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };

        // Whatever the worker left behind is unfinished.
        process.kill();
        let mut shared = self.lock();
        let (mine, others) = std::mem::take(&mut shared.temps).into_iter().partition(|(job, _)| *job == id);
        shared.temps = others;
        drop(shared);
        let mine: Vec<(u64, PathBuf)> = mine;
        for (_, path) in mine {
            discard_with_patience(&path);
        }
        self.write_journal();
        self.set(id, state);
    }

    fn run_worker(&self, id: u64, request: &Request, folders: &Folders, group: &KillGroup) -> Result<Outcome> {
        const NO_START: &str = "The job could not be started.";
        let mut child = Command::new(&self.0.setup.worker)
            .arg(FLAG)
            .creation_flags(CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::new(NO_START).detail(e))?;
        // The worker waits for its request, so it can't start anything before it joined the group.
        if let Err(e) = group.add(&child) {
            let _ = child.kill();
            return Err(Error::new(NO_START).detail(e));
        }
        // Cancelled before it had a process to kill.
        if self.lock().entries.iter().any(|e| e.job.id == id && e.job.state.is_finished()) {
            group.kill();
        }
        let mut message = serde_json::to_string(&(request, folders)).map_err(|e| Error::new(NO_START).detail(e))?;
        message.push('\n');
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(message.as_bytes());
        }
        let mut stderr = child.stderr.take().expect("stderr is piped");
        let stderr = std::thread::spawn(move || read_tail(&mut stderr));

        let mut result = None;
        for line in BufReader::new(child.stdout.take().expect("stdout is piped")).lines() {
            match line.ok().and_then(|line| serde_json::from_str(&line).ok()) {
                Some(Event::Progress(progress)) => self.set(id, State::Running { progress }),
                Some(Event::Temp(path)) => {
                    self.lock().temps.push((id, path));
                    self.write_journal();
                }
                Some(Event::Done(outcome)) => result = Some(Ok(outcome)),
                Some(Event::Failed(error)) => result = Some(Err(error)),
                None => {}
            }
        }
        let status = child.wait().map(|s| s.to_string()).unwrap_or_default();
        result.unwrap_or_else(|| {
            let detail = format!("{status}\n{}", stderr.join().unwrap_or_default());
            Err(Error::new("The tool stopped unexpectedly. The file may be damaged. Your original is unchanged.").detail(detail))
        })
    }

    fn set(&self, id: u64, state: State) {
        let mut shared = self.lock();
        let Some(entry) = shared.entries.iter_mut().find(|e| e.job.id == id) else { return };
        if entry.job.state.is_finished() {
            return;
        }
        entry.job.state = state;
        let job = entry.job.clone();
        drop(shared);
        (self.0.setup.on_change)(&job);
    }

    fn write_journal(&self) {
        let shared = self.lock();
        let lines: Vec<String> = shared.temps.iter().map(|(_, path)| path.to_string_lossy().into_owned()).collect();
        let _ = std::fs::write(&self.0.setup.journal, lines.join("\n"));
    }
}

/// Removes what a journal lists, and the journal.
pub fn clean_up_after_crash(journal: &Path) {
    let Ok(lines) = std::fs::read_to_string(journal) else { return };
    lines.lines().for_each(|line| output::discard(Path::new(line)));
    let _ = std::fs::remove_file(journal);
}

/// Windows can hold on to the files of a killed process for a moment.
fn discard_with_patience(path: &Path) {
    for _ in 0..20 {
        output::discard(path);
        if !path.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// A Windows job object: killing it kills the worker and everything the worker started.
/// Windows also kills it when the app itself goes away.
struct KillGroup(Owned<HANDLE>);

// A job object handle can be used from any thread.
unsafe impl Send for KillGroup {}
unsafe impl Sync for KillGroup {}

impl KillGroup {
    fn new() -> windows::core::Result<Self> {
        unsafe {
            let handle = Owned::new(CreateJobObjectW(None, None)?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(*handle, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
            Ok(Self(handle))
        }
    }

    fn add(&self, child: &Child) -> windows::core::Result<()> {
        unsafe { AssignProcessToJobObject(*self.0, HANDLE(child.as_raw_handle())) }
    }

    fn kill(&self) {
        let _ = unsafe { TerminateJobObject(*self.0, 1) };
    }
}

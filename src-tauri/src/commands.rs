//! What the interface can ask the app to do. Nothing else is reachable from the web view.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use ots_cli::{agents, explorer, terminal};
use ots_core::engine::Status;
use ots_core::jobs::{Job, State as JobState};
use ots_core::needs::{self, Limit};
use ots_core::search::{Hit, Names};
use ots_core::tool::Tool;
use ots_core::worker::{Folders, Request};
use ots_core::{Error, Result, tools as registry};
use tauri::{AppHandle, State};

use crate::settings::Values;
use crate::{Opened, Shed};

#[tauri::command]
pub fn tools() -> Vec<&'static Tool> {
    registry::all().collect()
}

#[tauri::command]
pub fn search(query: String, names: Names) -> Vec<Hit> {
    ots_core::search::search(&query, &names)
}

/// What this PC can't run, so the interface can show it in gray. Asked twice: the second time with
/// graphics cards, because trying them takes a moment.
#[tauri::command(async)]
pub fn limits(shed: State<Shed>, graphics: bool) -> Vec<Limit> {
    let mut limits = needs::limits(&shed.engines.data_dir);
    if graphics {
        limits.extend(needs::graphics_limits(&shed.engines));
    }
    limits
}

#[tauri::command]
pub fn add_job(shed: State<Shed>, request: Request) -> Result<Vec<Job>> {
    let out_dir = shed.settings.get().out_dir.filter(|dir| dir.is_dir());
    let folders = Folders { engines: shed.engines.clone(), out_dir, fallback_dir: shed.downloads.clone() };
    shed.jobs.add(request, &folders)
}

#[tauri::command]
pub fn jobs(shed: State<Shed>) -> Vec<Job> {
    shed.jobs.list()
}

#[tauri::command]
pub fn cancel_job(shed: State<Shed>, id: u64) {
    shed.jobs.cancel(id);
}

#[tauri::command]
pub fn clear_jobs(shed: State<Shed>) {
    shed.jobs.clear_finished();
}

/// Opens a result in its usual app.
#[tauri::command]
pub fn open_result(shed: State<Shed>, path: PathBuf) -> Result<()> {
    let path = known_result(&shed, &path)?;
    explorer(&format!("\"{}\"", path.display()))
}

/// Shows a result in its folder.
#[tauri::command]
pub fn show_result(shed: State<Shed>, path: PathBuf) -> Result<()> {
    let path = known_result(&shed, &path)?;
    explorer(&format!("/select,\"{}\"", path.display()))
}

/// Only files that a job made can be opened, not any path the interface comes up with.
fn known_result(shed: &Shed, path: &Path) -> Result<PathBuf> {
    let made_here = shed.jobs.list().into_iter().any(|job| match job.state {
        JobState::Done { outcome } => outcome.files.iter().any(|file| file == path),
        _ => false,
    });
    if made_here && path.exists() { Ok(path.to_path_buf()) } else { Err(Error::new("This file has been moved or deleted.")) }
}

fn explorer(argument: &str) -> Result<()> {
    // File names can't contain quotes, so the argument can't break out of them.
    Command::new("explorer.exe").raw_arg(argument).spawn()?;
    Ok(())
}

#[tauri::command]
pub fn settings(shed: State<Shed>) -> Values {
    shed.settings.get()
}

#[tauri::command]
pub fn set_out_dir(shed: State<Shed>, dir: Option<PathBuf>) -> Result<Values> {
    if dir.as_ref().is_some_and(|dir| !dir.is_dir()) {
        return Err(Error::new("This folder doesn't exist."));
    }
    shed.settings.set(Values { out_dir: dir, ..shed.settings.get() })?;
    Ok(shed.settings.get())
}

/// What is set up outside the app: AI assistants and the terminal.
#[derive(serde::Serialize)]
pub struct Integrations {
    assistants: Vec<agents::Status>,
    terminal: bool,
    menu: bool,
}

#[tauri::command(async)]
pub fn integrations() -> Integrations {
    Integrations { assistants: agents::status(), terminal: terminal::is_set(), menu: explorer::is_set() }
}

#[tauri::command(async)]
pub fn set_assistant(id: String, skill: bool, mcp: bool) -> Result<agents::Status> {
    agents::set(&id, skill, mcp)
}

/// Text for any other assistant, which can then add the tools to itself.
#[tauri::command]
pub fn assistant_instructions() -> Result<String> {
    agents::instructions()
}

#[tauri::command(async)]
pub fn set_terminal(wanted: bool) -> Result<()> {
    terminal::set(wanted)
}

#[tauri::command(async)]
pub fn set_menu(wanted: bool) -> Result<()> {
    explorer::set(wanted)
}

/// Files the app was started with, for example from the right-click menu. Hands them over once.
#[tauri::command]
pub fn opened_files(opened: State<Opened>) -> Vec<PathBuf> {
    std::mem::take(&mut *opened.0.lock().unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn assistants_asked(shed: State<Shed>) -> Result<()> {
    shed.settings.set(Values { assistants_asked: true, ..shed.settings.get() })
}

/// Reads every engine file once, so it runs off the main thread.
#[tauri::command(async)]
pub fn engines(shed: State<Shed>) -> Result<Vec<Status>> {
    shed.engines.check()
}

#[tauri::command(async)]
pub fn update_downloader(shed: State<Shed>) -> Result<String> {
    shed.engines.update_downloader()
}

#[tauri::command]
pub fn license(shed: State<Shed>) -> Result<String> {
    Ok(std::fs::read_to_string(shed.resources.join("LICENSE.md"))?)
}

/// The licenses of everything the app carries are several megabytes of text. Notepad copes with that.
#[tauri::command]
pub fn open_third_party_licenses(shed: State<Shed>) -> Result<()> {
    Command::new("notepad.exe").arg(shed.resources.join("licenses").join("THIRD-PARTY.md")).spawn()?;
    Ok(())
}

/// Ways to donate: the text of the button and where it leads. Also in README.md and .github/FUNDING.yml.
const DONATIONS: &[(&str, &str)] = &[
    ("GitHub Sponsors", "https://github.com/sponsors/onurtirpan"),
    ("PayPal", "https://www.paypal.com/donate/?business=XXXUA36CFZEHJ&no_recurring=0&currency_code=USD"),
];

#[tauri::command]
pub fn donation_ways() -> Vec<&'static str> {
    DONATIONS.iter().map(|(name, _)| *name).collect()
}

/// Takes a name and not an address, so the interface can't open any other page.
#[tauri::command]
pub fn donate(way: &str) -> Result<()> {
    let (_, page) = DONATIONS.iter().find(|(name, _)| *name == way).ok_or_else(|| Error::new("Unknown way to donate."))?;
    explorer(&format!("\"{page}\""))
}

#[tauri::command]
pub fn quit(app: AppHandle) {
    app.exit(0);
}

// No console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod settings;

use std::path::PathBuf;
use std::sync::Mutex;

use ots_core::engine::Engines;
use ots_core::jobs::{Jobs, Setup};
use ots_core::worker;
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};

use settings::Settings;

/// Everything the commands share.
pub struct Shed {
    pub jobs: Jobs,
    pub engines: Engines,
    pub settings: Settings,
    pub downloads: PathBuf,
    pub resources: PathBuf,
}

/// Files from the right-click menu that the interface has not picked up yet. Apart from [`Shed`],
/// because a second file can arrive while the app is still starting.
pub struct Opened(pub Mutex<Vec<PathBuf>>);

fn main() {
    if std::env::args().nth(1).as_deref() == Some(worker::FLAG) {
        return worker::main();
    }
    let app = tauri::Builder::default()
        .manage(Opened(Mutex::new(files_in(std::env::args()))))
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            show(app);
            open_files(app, files_in(args));
        }))
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::tools,
            commands::search,
            commands::limits,
            commands::add_job,
            commands::jobs,
            commands::cancel_job,
            commands::clear_jobs,
            commands::open_result,
            commands::show_result,
            commands::settings,
            commands::set_out_dir,
            commands::engines,
            commands::update_downloader,
            commands::license,
            commands::open_third_party_licenses,
            commands::integrations,
            commands::set_assistant,
            commands::assistant_instructions,
            commands::set_terminal,
            commands::set_menu,
            commands::opened_files,
            commands::assistants_asked,
            commands::donation_ways,
            commands::donate,
            commands::quit,
        ])
        .setup(|app| {
            let shed = set_up(app.handle())?;
            app.manage(shed);
            // An update can bring better instructions for assistants that already use the app.
            std::thread::spawn(ots_cli::agents::refresh);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing would stop running jobs, so the interface asks first.
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.state::<Shed>().jobs.list().iter().any(|job| !job.state.is_finished())
            {
                api.prevent_close();
                let _ = window.emit("confirm-close", ());
            }
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Shed>().jobs.shut_down();
            }
        }),
        Err(error) => explain_failed_start(&error.to_string()),
    }
}

fn set_up(app: &AppHandle) -> Result<Shed, Box<dyn std::error::Error>> {
    let paths = app.path();
    let data = paths.app_local_data_dir()?;
    std::fs::create_dir_all(&data)?;
    let downloads = paths.download_dir().or_else(|_| paths.document_dir()).or_else(|_| paths.home_dir())?;
    let resources = paths.resource_dir()?;
    let handle = app.clone();
    let jobs = Jobs::new(Setup {
        worker: std::env::current_exe()?,
        journal: data.join("unfinished.txt"),
        on_change: Box::new(move |job| {
            let _ = handle.emit("job", job);
        }),
    });
    Ok(Shed {
        jobs,
        engines: Engines { dir: resources.join("engines"), data_dir: data.clone() },
        settings: Settings::load(data.join("settings.json")),
        downloads,
        resources,
    })
}

/// The files in a command line. The first word is the app itself.
fn files_in(args: impl IntoIterator<Item = String>) -> Vec<PathBuf> {
    args.into_iter().skip(1).map(PathBuf::from).filter(|path| path.is_absolute() && path.is_file()).collect()
}

fn open_files(app: &AppHandle, files: Vec<PathBuf>) {
    if !files.is_empty() {
        app.state::<Opened>().0.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
        let _ = app.emit("opened", ());
    }
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn explain_failed_start(error: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MessageBoxW};
    use windows::core::{HSTRING, h};
    let text = format!(
        "Open Tool Shed could not start.\n\nMost often, Microsoft Edge WebView2 is missing or damaged. Reinstalling Open Tool Shed sets it up again.\n\n{error}"
    );
    unsafe { MessageBoxW(None, &HSTRING::from(text), h!("Open Tool Shed"), MB_ICONERROR) };
}

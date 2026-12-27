//! Stand-in for the app in tests: the worker, and a small way to try a tool by hand.
//!
//! `ots-worker <tool> [file...] [key=value...]`

use std::collections::HashMap;
use std::path::PathBuf;

use ots_core::ctx::Report;
use ots_core::engine::Engines;
use ots_core::worker::{self, Folders, Request};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == worker::FLAG) {
        return worker::main();
    }
    let Some(tool) = args.first() else {
        for tool in ots_core::tools::all() {
            println!("{:<20} {}", tool.id, tool.about);
        }
        return;
    };
    let mut request = Request { tool: tool.clone(), ..Request::default() };
    let mut values = HashMap::new();
    for arg in &args[1..] {
        match arg.split_once('=') {
            Some(("text", text)) => request.text = text.into(),
            Some((key, value)) => {
                let value = serde_json::from_str(value).ok().filter(|v: &serde_json::Value| !v.is_object()).unwrap_or_else(|| value.into());
                values.insert(key.to_string(), value);
            }
            None => request.inputs.push(std::path::absolute(arg).expect("a valid path")),
        }
    }
    request.values = values;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folders = Folders {
        engines: Engines { dir: root.join("src-tauri/engines"), data_dir: std::env::temp_dir().join("ots") },
        out_dir: None,
        fallback_dir: std::env::current_dir().expect("a current folder"),
    };
    let result = worker::run(&request, &folders, &|report| {
        if let Report::Progress(p) = report {
            eprint!("\r{:3.0}% ", p * 100.0);
        }
    });
    match result {
        Ok(outcome) => println!("{outcome:#?}"),
        Err(error) => {
            println!("{}\n{}", error.message, error.detail);
            std::process::exit(1);
        }
    }
}

//! The child process side of a job. It reads one request, runs one tool and reports in JSON lines.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ctx::{Ctx, Report};
use crate::engine::Engines;
use crate::tool::{Input, Outcome, Values};
use crate::{Error, Result, needs, tools};

/// Command line argument that turns the app into a worker.
pub const FLAG: &str = "--run-job";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Request {
    pub tool: String,
    #[serde(default)]
    pub inputs: Vec<PathBuf>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub values: HashMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folders {
    pub engines: Engines,
    pub out_dir: Option<PathBuf>,
    pub fallback_dir: PathBuf,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Event {
    Progress(f64),
    Temp(PathBuf),
    Done(Outcome),
    Failed(Error),
}

/// Runs the job described on standard input. Called by the app's `main` when it sees [`FLAG`].
pub fn main() {
    let mut line = String::new();
    let result = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(Error::from)
        .and_then(|_| serde_json::from_str::<(Request, Folders)>(&line).map_err(|e| Error::new("The job could not be read.").detail(e)))
        .and_then(|(request, folders)| {
            run(&request, &folders, &|report| {
                send(&match report {
                    Report::Progress(p) => Event::Progress(p),
                    Report::Temp(path) => Event::Temp(path),
                });
            })
        });
    send(&match result {
        Ok(outcome) => Event::Done(outcome),
        Err(error) => Event::Failed(error),
    });
}

fn send(event: &Event) {
    let mut out = std::io::stdout().lock();
    // The app is gone if this fails, and then nobody is waiting for the answer.
    let _ = serde_json::to_writer(&mut out, event);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

/// Checks the request and runs the tool in this process.
pub fn run(request: &Request, folders: &Folders, report: &dyn Fn(Report)) -> Result<Outcome> {
    let tool = tools::find(&request.tool).ok_or_else(|| Error::new("This tool doesn't exist.").detail(&request.tool))?;
    check_inputs(&tool.input, request)?;
    let ctx = Ctx {
        inputs: request.inputs.clone(),
        text: request.text.clone(),
        values: Values::check(tool.fields, &request.values)?,
        engines: folders.engines.clone(),
        out_dir: folders.out_dir.clone(),
        fallback_dir: folders.fallback_dir.clone(),
        report,
        span: Cell::new((0.0, 1.0)),
        sure_share: Cell::new(1.0),
        notes: RefCell::default(),
        warnings: RefCell::default(),
    };
    needs::check(&ctx, tool.id)?;
    let mut outcome = (tool.run)(&ctx)?;
    let join = |own: Option<String>, more: &RefCell<Vec<String>>| {
        let all: Vec<String> = own.into_iter().chain(more.take()).collect();
        (!all.is_empty()).then(|| all.join(" "))
    };
    outcome.note = join(outcome.note, &ctx.notes);
    outcome.warning = join(outcome.warning, &ctx.warnings);
    Ok(outcome)
}

fn check_inputs(input: &Input, request: &Request) -> Result<()> {
    let extensions = match input {
        Input::EachFile { extensions } if request.inputs.len() == 1 => extensions,
        Input::AllFiles { extensions, min } if request.inputs.len() >= *min => extensions,
        Input::EachFile { .. } => return Err(Error::new("Add a file first.")),
        Input::AllFiles { min, .. } => return Err(Error::new(format!("Add at least {min} files."))),
        Input::Text { .. } if request.text.trim().is_empty() => return Err(Error::new("Type or paste something first.")),
        Input::Text { .. } | Input::None => return Ok(()),
    };
    for path in &request.inputs {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !path.is_absolute() {
            return Err(Error::new("The file path isn't complete.").detail(path.display()));
        }
        if !path.is_file() {
            return Err(Error::new(format!("{name} could not be found. It may have been moved or deleted.")));
        }
        let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if !extensions.is_empty() && !extensions.contains(&extension.as_str()) {
            return Err(Error::new(format!("{name} doesn't work with this tool.")));
        }
    }
    Ok(())
}

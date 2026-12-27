//! The `ots` command.

use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ots_core::jobs::{Job, Jobs, State};
use ots_core::tool::{Category, Field, FieldKind, Input, Tool, Values};
use ots_core::worker::{self, Request};
use ots_core::{Error, Result, tools};
use serde_json::{Value, json};

use crate::runner::{Runner, limits_of};
use crate::{agents, explorer, mcp, terminal, update};

const HELP: &str = "\
Open Tool Shed: file tools that run on your PC.

  ots <tool> <file...> [--option value]
  ots <tool> <text>              for tools that take text or a link; - reads it from the input
  ots tools [word...]            list the tools, or find one
  ots help <tool>                show the options of a tool, with examples

Options for every tool:
  --out <folder>                 save results there instead of next to the original
  --json                         print results as JSON
  --quiet                        no progress
  --                             everything after this is a file or text, not an option

For scripts and other programs:
  ots tools --json               every tool with its options
  ots run                        read one request as JSON from the input (see: ots help run)
  ots mcp                        be an MCP server                       (see: ots help mcp)

For AI assistants and the terminal:
  ots agents                     set up Claude, Codex or any other      (see: ots help agents)
  ots path add | remove          make \"ots\" work in every terminal
  ots menu add | remove          the right-click menu of files

  ots version

Help also answers to /help, /?, -h and --help, and options can be written as /option:value.
The exit code is 0 when everything worked, 1 when something failed and 2 for wrong usage.
Originals are never changed. Free to use, not to be sold, no warranty: see LICENSE.md.";

const HELP_RUN: &str = r#"ots run: run a tool with a request in JSON, read from the input.

  {
    "tool": "compress-video",
    "files": ["C:\\Videos\\trip.mp4"],
    "text": "",
    "options": {"quality": "28"},
    "output_folder": "C:\\Videos\\small"
  }

Only "tool" is always needed. File paths have to be complete. The answer is a JSON list with one
entry per result: ok, input, files, text, note, warning, error and detail.
This is the same request as run_tool of the MCP server. Use it when quoting is a problem, or to
keep a password out of the list of running programs.

  PowerShell:  '{"tool":"uuid","options":{"count":3}}' | ots run"#;

const HELP_MCP: &str = r#"ots mcp: a Model Context Protocol server over standard input and output.

It has two tools, find_tools and run_tool, which reach all the others.
Claude and Codex are set up with "ots agents add <name> --mcp".
Any other MCP app: add a local (stdio) server with this command and the argument "mcp":

"#;

const HELP_AGENTS: &str = "\
ots agents: let AI assistants use these tools.

  ots agents                                 show what is set up
  ots agents add <claude|codex|all> [--skill] [--mcp]
  ots agents remove <claude|codex|all> [--skill] [--mcp]

  --skill   one file that teaches the assistant this command (this is what add does by itself)
  --mcp     register the MCP server with the assistant

\"all\" means both, if they are on this PC. Start the assistant again afterwards.

Any other assistant can add the tools to itself:

  ots agents instructions                    text to paste into the assistant
  ots agents skill                           the skill file, for assistants that use skills";

const HELP_MENU: &str = "\
ots menu: the entry \"Open Tool Shed\" in the menu that opens with a right-click on files.

  ots menu add
  ots menu remove

Windows 11 shows it under \"Show more options\".";

const HELP_PATH: &str = "\
ots path: make the command \"ots\" work in every terminal.

  ots path add
  ots path remove

It changes the PATH of your user account only. Terminals that are already open don't notice it.";

/// Runs the command line and returns the exit code: 0 worked, 1 failed, 2 wrong usage.
pub fn main() -> i32 {
    if std::env::args().nth(1).as_deref() == Some(worker::FLAG) {
        worker::main();
        return 0;
    }
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        [] => print(HELP),
        [first, rest @ ..] if is_help(first) => help(rest),
        ["version" | "--version" | "-V" | "/version"] => print(env!("CARGO_PKG_VERSION")),
        [name, rest @ ..] if asks_for_help(rest) => help(&[&[*name], rest].concat()),
        ["tools", rest @ ..] => list(rest),
        [update::FLAG] => update::stop_others(),
        ["run"] => return run_json(),
        ["mcp"] => mcp::serve(),
        ["agents", rest @ ..] => agents_command(rest),
        ["menu", "add"] => explorer::set(true).and_then(|()| print("The right-click menu of files now has \"Open Tool Shed\".")),
        ["menu", "remove"] => explorer::set(false).and_then(|()| print("The entry is gone from the right-click menu.")),
        ["menu", ..] => Err(Error::new(HELP_MENU)),
        ["path", "add"] => terminal::set(true).and_then(|()| print("New terminals now know \"ots\".")),
        ["path", "remove"] => terminal::set(false).and_then(|()| print("New terminals no longer know \"ots\".")),
        ["path", ..] => Err(Error::new(HELP_PATH)),
        ["run" | "mcp", ..] => Err(Error::new(format!("\"ots {}\" takes no arguments. See \"ots help {}\".", words[0], words[0]))),
        [tool, ..] => match find(tool).and_then(|tool| parse(tool, &args[1..])) {
            Ok(call) => return run(call),
            Err(error) => Err(error),
        },
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("{}", error.message);
            if !error.detail.is_empty() {
                eprintln!("{}", error.detail);
            }
            2
        }
    }
}

/// Every way people ask for help on Windows. Git Bash turns "/help" into the path of a file called
/// "help" in its own folder, so that counts too.
fn is_help(word: &str) -> bool {
    let word = word.to_lowercase();
    let drive = word.as_bytes().get(1..3) == Some(b":/");
    let from_git_bash = |end: &str| drive && word.ends_with(end) && !Path::new(&word).exists();
    matches!(word.as_str(), "help" | "--help" | "-help" | "-h" | "-?" | "/help" | "/h" | "/?") || from_git_bash("/help") || from_git_bash("/?")
}

/// "ots compress-video /help". The bare word could be a file, and text after "--" is only text.
fn asks_for_help(args: &[&str]) -> bool {
    args.iter().take_while(|arg| **arg != "--").any(|arg| *arg != "help" && is_help(arg)) || args == ["help"]
}

fn help(topic: &[&str]) -> Result<()> {
    let as_json = topic.contains(&"--json");
    match topic.iter().find(|word| !is_help(word) && **word != "--json") {
        None if as_json => list(&["--json"]),
        None | Some(&"help" | &"tools" | &"version") => print(HELP),
        Some(&"run") => print(HELP_RUN),
        Some(&"mcp") => print(&format!("{HELP_MCP}  {}", std::env::current_exe()?.display())),
        Some(&"agents") => print(HELP_AGENTS),
        Some(&"path") => print(HELP_PATH),
        Some(&"menu") => print(HELP_MENU),
        Some(name) => {
            let tool = find(name)?;
            print(&if as_json { serde_json::to_string_pretty(tool).expect("tools are plain data") } else { describe(tool) })
        }
    }
}

/// Unlike `println!`, a closed pipe (`ots tools | head`) is not a crash.
fn print(text: &str) -> Result<()> {
    let _ = writeln!(std::io::stdout(), "{text}");
    Ok(())
}

fn find(id: &str) -> Result<&'static Tool> {
    tools::find(id).ok_or_else(|| {
        let similar: Vec<&str> = search(id.split(['-', '_', ' '])).map(|t| t.id).take(4).collect();
        let hint = if similar.is_empty() { "\"ots tools\" lists them all.".into() } else { format!("Did you mean {}?", similar.join(", ")) };
        Error::new(format!("There is no tool called \"{id}\". {hint}"))
    })
}

/// Tools that mention every word in their id, name, category or description.
pub fn search<'a>(words: impl IntoIterator<Item = &'a str>) -> impl Iterator<Item = &'static Tool> {
    let words: Vec<String> = words.into_iter().map(str::to_lowercase).filter(|w| !w.is_empty()).collect();
    tools::all().filter(move |tool| {
        let text = format!("{} {} {:?} {}", tool.id, tool.name, tool.category, tool.about).to_lowercase();
        words.iter().all(|word| text.contains(word.as_str()))
    })
}

fn list(args: &[&str]) -> Result<()> {
    let as_json = args.contains(&"--json");
    let found: Vec<&Tool> = search(args.iter().copied().filter(|a| *a != "--json")).collect();
    if as_json {
        return print(&serde_json::to_string_pretty(&found).expect("tools are plain data"));
    }
    if found.is_empty() {
        return Err(Error::new("No tool matches. \"ots tools\" lists them all."));
    }
    let mut category = None;
    for tool in found {
        if category != Some(tool.category) {
            category = Some(tool.category);
            print(&format!("\n{:?}", tool.category))?;
        }
        // Only a tool that can't run at all is marked. Limits of single options are in its help.
        let limits = limits_of(tool.id);
        let mark = if limits.starts_with("Not on this PC. ") { format!("\n  {:<20} {limits}", "") } else { String::new() };
        print(&format!("  {:<20} {}{mark}", tool.id, tool.about))?;
    }
    Ok(())
}

/// Everything needed to use a tool, for people and for assistants.
pub fn describe(tool: &Tool) -> String {
    let takes = match tool.input {
        Input::EachFile { extensions: [] } => "<file...>, any type".into(),
        Input::EachFile { extensions } => format!("<file...>, each on its own: {}", extensions.join(" ")),
        Input::AllFiles { extensions, min } => format!("<file...>, at least {min}, together in this order: {}", extensions.join(" ")),
        Input::Text { label } => format!("<{}>", label.to_lowercase()),
        Input::None => "nothing but options".into(),
    };
    let mut text = format!("{}: {}\n\n  ots {} {takes}\n", tool.name, tool.about, tool.id);
    for field in tool.fields {
        text += &format!("\n  --{} {}\n      {}", field.key, values_of(field), field.label);
        if !field.help.is_empty() {
            text += &format!(". {}", field.help);
        }
        if let Some((key, values)) = field.when {
            text += &format!(" (only with --{key} {})", values.join(" or "));
        }
    }
    let limits = limits_of(tool.id);
    if !limits.is_empty() {
        text += &format!("\n\n{limits}");
    }
    format!("{text}\n\n  Example: {}", example(tool))
}

/// A command that works as it is: with everything the tool needs, and one more option if there is any.
fn example(tool: &Tool) -> String {
    let subject = match tool.input {
        Input::EachFile { extensions } => format!(" file.{}", extensions.first().unwrap_or(&"zip")),
        Input::AllFiles { extensions, .. } => format!(" first.{0} second.{0}", extensions[0]),
        Input::Text { .. } if tool.category == Category::Download => " \"https://example.com/video\"".into(),
        Input::Text { .. } => " \"text\"".into(),
        Input::None => String::new(),
    };
    let value = |field: &Field| match field.kind {
        // Something else than the default shows more, unless it needs further options.
        FieldKind::Choice { options, default } => {
            let works = |key: &str| Values::check(tool.fields, &[(field.key.to_string(), key.into())].into()).is_ok();
            options.iter().map(|(key, _)| *key).find(|key| *key != default && works(key)).unwrap_or(default).into()
        }
        FieldKind::Number { default, .. } => default.to_string(),
        FieldKind::Toggle { .. } => "true".into(),
        FieldKind::Text { placeholder, .. } => format!("\"{placeholder}\""),
        FieldKind::Time { .. } => "0:05".into(),
        FieldKind::File { extensions, .. } => format!("other.{}", extensions[0]),
        FieldKind::Password => "\"secret\"".into(),
    };
    let mut chosen: Vec<(&str, String)> = Vec::new();
    for field in tool.fields {
        let is_shown = field.when.is_none_or(|(key, values)| chosen.iter().any(|(k, v)| *k == key && values.contains(&v.as_str())));
        if is_shown && (chosen.is_empty() || field.kind.must_be_given()) {
            chosen.push((field.key, value(field)));
        }
    }
    let options: String = chosen.iter().map(|(key, value)| format!(" --{key} {value}")).collect();
    format!("ots {}{subject}{options}", tool.id)
}

fn values_of(field: &Field) -> String {
    match field.kind {
        FieldKind::Choice { options, default } => {
            let options: Vec<String> = options.iter().map(|(key, label)| format!("{key} ({label})")).collect();
            format!("{}; normally {default}", options.join(" | "))
        }
        FieldKind::Number { min, max, unit, default, .. } => {
            format!("{min} to {max}{}; normally {default}", if unit.is_empty() { String::new() } else { format!(" {unit}") })
        }
        FieldKind::Toggle { default } => format!("true | false; normally {default}"),
        FieldKind::Text { default: "", required: true, .. } => "<text>, required".into(),
        FieldKind::Text { default: "", .. } => "<text>".into(),
        FieldKind::Text { default, .. } => format!("<text>; normally {default}"),
        FieldKind::Time { .. } => "<seconds or h:mm:ss>".into(),
        FieldKind::File { extensions, required } => {
            format!("<file: {}>{}", extensions.join(" "), if required { ", required" } else { "" })
        }
        FieldKind::Password => "<password>, required".into(),
    }
}

/// Turns the text of an option into the type its tool expects.
pub fn typed(field: &Field, text: &str) -> Result<Value> {
    match field.kind {
        FieldKind::Number { .. } => text
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .map(Value::from)
            .ok_or_else(|| Error::new(format!("--{}: \"{text}\" isn't a number.", field.key))),
        FieldKind::Toggle { .. } => yes_or_no(text).map(Value::from).ok_or_else(|| Error::new(format!("--{} takes true or false.", field.key))),
        _ => Ok(text.into()),
    }
}

fn yes_or_no(text: &str) -> Option<bool> {
    match text {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

struct Call {
    request: Request,
    out_dir: Option<PathBuf>,
    json: bool,
    quiet: bool,
}

fn parse(tool: &Tool, args: &[String]) -> Result<Call> {
    let mut call = Call { request: Request { tool: tool.id.into(), ..Request::default() }, out_dir: None, json: false, quiet: false };
    let mut plain: Vec<&str> = Vec::new();
    let mut only_plain = false;
    let mut args = args.iter().map(String::as_str).peekable();
    while let Some(arg) = args.next() {
        let Some((key, attached)) = as_option(tool, arg).filter(|_| !only_plain) else {
            plain.push(arg);
            continue;
        };
        match key {
            "" => only_plain = true,
            "json" => call.json = true,
            "quiet" => call.quiet = true,
            "out" => {
                let dir = attached.or_else(|| args.next()).ok_or_else(|| Error::new("--out needs a folder."))?;
                call.out_dir = Some(std::path::absolute(dir)?);
            }
            key => {
                let field = tool
                    .fields
                    .iter()
                    .find(|f| f.key == key)
                    .ok_or_else(|| Error::new(format!("{} has no option --{key}. \"ots help {}\" shows its options.", tool.id, tool.id)))?;
                let is_toggle = matches!(field.kind, FieldKind::Toggle { .. });
                let value = match attached {
                    Some(value) => value,
                    // "--fast" alone means yes.
                    None if is_toggle && !args.peek().is_some_and(|next| yes_or_no(next).is_some()) => "true",
                    None => args.next().ok_or_else(|| Error::new(format!("--{key} needs a value.")))?,
                };
                let value = match field.kind {
                    // Only the command line has a current folder that a short path can start from.
                    FieldKind::File { .. } => std::path::absolute(value)?.to_string_lossy().into_owned().into(),
                    _ => typed(field, value)?,
                };
                call.request.values.insert(key.into(), value);
            }
        }
    }
    match tool.input {
        Input::EachFile { .. } | Input::AllFiles { .. } => {
            for pattern in plain {
                call.request.inputs.extend(expand(pattern)?);
            }
            if call.request.inputs.is_empty() {
                return Err(Error::new(format!("Name at least one file.\n\n{}", describe(tool))));
            }
        }
        Input::Text { .. } if plain == ["-"] => {
            std::io::stdin().read_to_string(&mut call.request.text)?;
        }
        Input::Text { .. } => call.request.text = plain.join(" "),
        Input::None => {}
    }
    Values::check(tool.fields, &call.request.values)?;
    Ok(call)
}

/// "--key", "--key=value", and the Windows way: "/key", "/key:value". A slash only counts when the
/// tool has that option, because text and links can start with one too.
fn as_option<'a>(tool: &Tool, arg: &'a str) -> Option<(&'a str, Option<&'a str>)> {
    let split = |text: &'a str, sign: &[char]| text.split_once(sign).map_or((text, None), |(k, v)| (k, Some(v)));
    if let Some(option) = arg.strip_prefix("--") {
        return Some(split(option, &['=']));
    }
    let (key, value) = split(arg.strip_prefix('/')?, &[':', '=']);
    let known = ["out", "json", "quiet"].contains(&key) || tool.fields.iter().any(|field| field.key == key);
    known.then_some((key, value))
}

/// Windows terminals pass "*.mp4" on as it is, so it is resolved here.
fn expand(pattern: &str) -> Result<Vec<PathBuf>> {
    let path = std::path::absolute(pattern)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if !name.contains(['*', '?']) {
        return Ok(vec![path]);
    }
    let folder = path.parent().unwrap_or(Path::new("."));
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)?
        .flatten()
        .filter(|e| e.path().is_file() && matches(&name, &e.file_name().to_string_lossy().to_lowercase().chars().collect::<Vec<_>>()))
        .map(|e| e.path())
        .collect();
    found.sort();
    if found.is_empty() { Err(Error::new(format!("No file matches {pattern}"))) } else { Ok(found) }
}

fn matches(pattern: &[char], name: &[char]) -> bool {
    match (pattern, name) {
        ([], []) => true,
        (['*', rest @ ..], _) => (0..=name.len()).any(|skip| matches(rest, &name[skip..])),
        (['?', p @ ..], [_, n @ ..]) => matches(p, n),
        ([a, p @ ..], [b, n @ ..]) if a == b => matches(p, n),
        _ => false,
    }
}

/// A request in JSON, as `ots run` and the MCP server take it. Anything unexpected is an error,
/// because running with half of what was asked for looks like success.
pub fn read_request(json: &Value) -> Result<(Request, Option<PathBuf>)> {
    const KEYS: [&str; 5] = ["tool", "files", "text", "options", "output_folder"];
    let wrong = |key: &str, form: &str| Error::new(format!("\"{key}\" has to be {form}."));
    let object = json.as_object().ok_or_else(|| Error::new("The request has to be a JSON object like {\"tool\": \"uuid\"}."))?;
    if let Some(key) = object.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(Error::new(format!("\"{key}\" isn't part of a request. It can have {}.", KEYS.join(", "))));
    }
    let text = |key: &str| match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        _ => Err(wrong(key, "text")),
    };
    let full_path = |text: &str| {
        let path = PathBuf::from(text);
        if path.is_absolute() { Ok(path) } else { Err(Error::new(format!("\"{text}\" isn't a full path like C:\\Users\\me\\file.mp4."))) }
    };
    let id = text("tool")?.unwrap_or_default();
    let tool = tools::find(id).ok_or_else(|| Error::new(format!("There is no tool \"{id}\". Look up its id first.")))?;
    let inputs = match object.get("files") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(files)) => {
            files.iter().map(|f| full_path(f.as_str().ok_or_else(|| wrong("files", "a list of paths"))?)).collect::<Result<Vec<_>>>()?
        }
        _ => return Err(wrong("files", "a list of paths")),
    };
    if inputs.is_empty() && matches!(tool.input, Input::EachFile { .. } | Input::AllFiles { .. }) {
        return Err(Error::new("This tool needs at least one path in \"files\"."));
    }
    let mut request = Request { tool: id.into(), inputs, text: text("text")?.unwrap_or_default().into(), ..Request::default() };
    let options = match object.get("options") {
        None | Some(Value::Null) => None,
        Some(Value::Object(options)) => Some(options),
        _ => return Err(wrong("options", "an object like {\"quality\": \"28\"}")),
    };
    for (key, value) in options.into_iter().flatten() {
        let field =
            tool.fields.iter().find(|f| f.key == key).ok_or_else(|| Error::new(format!("{id} has no option \"{key}\".\n\n{}", describe(tool))))?;
        // Programs and assistants mix up 28 and "28", so both are fine.
        let text = value.as_str().map_or_else(|| value.to_string(), Into::into);
        request.values.insert(key.clone(), typed(field, &text)?);
    }
    Values::check(tool.fields, &request.values)?;
    Ok((request, text("output_folder")?.map(full_path).transpose()?))
}

/// `ots run`. Whatever goes wrong, the answer is JSON.
fn run_json() -> i32 {
    let mut text = String::new();
    let request = std::io::stdin()
        .read_to_string(&mut text)
        .map_err(Error::from)
        .and_then(|_| serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| Error::new("The input isn't valid JSON.").detail(e)))
        .and_then(|json| read_request(&json));
    match request {
        Ok((request, out_dir)) => run(Call { request, out_dir, json: true, quiet: true }),
        Err(error) => refuse(&error, true),
    }
}

/// Says why nothing was started.
fn refuse(error: &Error, as_json: bool) -> i32 {
    if as_json {
        let _ = print(&json!([{"ok": false, "input": [], "error": error.message, "detail": error.detail}]).to_string());
    } else {
        eprintln!("{}", error.message);
    }
    2
}

fn run(call: Call) -> i32 {
    let started = Runner::with_updates().and_then(|(runner, updates)| {
        stop_on_ctrl_c(&runner.jobs);
        let jobs = runner.start(call.request, call.out_dir, std::env::current_dir()?)?;
        Ok((runner, updates, jobs.len()))
    });
    let (runner, updates, count) = match started {
        Ok(started) => started,
        Err(error) => return refuse(&error, call.json),
    };
    let show_progress = !call.quiet && std::io::stderr().is_terminal();
    let mut finished = 0;
    while finished < count {
        let Ok(job) = updates.recv() else { break };
        if job.state.is_finished() {
            finished += 1;
            if show_progress {
                eprint!("\r{:60}\r", "");
            }
            if !call.json {
                report(&job);
            }
        } else if let (State::Running { progress }, true) = (&job.state, show_progress) {
            eprint!("\r{:3.0}%  {:<50}", progress * 100.0, name(&job));
        }
    }
    let jobs = runner.jobs.list();
    if call.json {
        let results: Vec<Value> = jobs.iter().map(result_json).collect();
        let _ = print(&serde_json::to_string_pretty(&results).expect("results are plain data"));
    }
    runner.jobs.shut_down();
    i32::from(!jobs.iter().all(|job| matches!(job.state, State::Done { .. })))
}

fn name(job: &Job) -> String {
    let name = job.inputs.first().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| job.tool.clone());
    name.chars().take(50).collect()
}

/// Results go to the output, everything else to the error output, so scripts can use the results.
fn report(job: &Job) {
    match &job.state {
        State::Done { outcome } => {
            if let Some(warning) = &outcome.warning {
                eprintln!("{}: WARNING: {warning}", name(job));
            }
            if let Some(note) = &outcome.note {
                eprintln!("{}: {note}", name(job));
            }
            if let Some(text) = &outcome.text {
                let _ = print(text);
            } else {
                outcome.files.iter().for_each(|file| _ = print(&file.to_string_lossy()));
            }
        }
        State::Failed { error } => eprintln!("{}: {}", name(job), error.message),
        _ => eprintln!("{}: cancelled", name(job)),
    }
}

pub fn result_json(job: &Job) -> Value {
    let input = &job.inputs;
    match &job.state {
        State::Done { outcome } => {
            json!({"ok": true, "input": input, "files": outcome.files, "text": outcome.text, "note": outcome.note, "warning": outcome.warning})
        }
        State::Failed { error } => json!({"ok": false, "input": input, "error": error.message, "detail": error.detail}),
        _ => json!({"ok": false, "input": input, "error": "Cancelled"}),
    }
}

/// Ctrl+C removes unfinished files before the command ends.
fn stop_on_ctrl_c(jobs: &Jobs) {
    use windows::Win32::System::Console::SetConsoleCtrlHandler;
    static RUNNING: OnceLock<Jobs> = OnceLock::new();
    unsafe extern "system" fn stop(_: u32) -> windows::core::BOOL {
        if let Some(jobs) = RUNNING.get() {
            jobs.shut_down();
        }
        std::process::exit(1);
    }
    let _ = RUNNING.set(jobs.clone());
    let _ = unsafe { SetConsoleCtrlHandler(Some(stop), true) };
}

fn agents_command(args: &[&str]) -> Result<()> {
    match args {
        ["instructions"] => return print(&agents::instructions()?),
        ["skill"] => return print(&agents::skill()?),
        _ => {}
    }
    let (action, rest) = args.split_first().map_or(("status", args), |(a, r)| (*a, r));
    if action != "status" {
        if let Some(unknown) = rest.iter().find(|a| a.starts_with('-') && !["--skill", "--mcp"].contains(a)) {
            return Err(Error::new(format!("Unknown option {unknown}. Use --skill or --mcp.")));
        }
        let (skill, mcp) = (rest.contains(&"--skill"), rest.contains(&"--mcp"));
        // What a set-up of (skill, mcp) turns into. Parts that weren't named stay as they are.
        let change = |now: (bool, bool)| match action {
            // The skill alone is enough for most, so it is what "add" means without more.
            "add" => Ok((now.0 || skill || !mcp, now.1 || mcp)),
            "remove" if !skill && !mcp => Ok((false, false)),
            "remove" => Ok((now.0 && !skill, now.1 && !mcp)),
            _ => Err(Error::new(HELP_AGENTS)),
        };
        change((false, false))?;
        let names: Vec<&str> = rest.iter().copied().filter(|a| !a.starts_with("--")).collect();
        let chosen = match names.as_slice() {
            [] => return Err(Error::new("Say which one: claude, codex or all. For any other assistant see \"ots agents instructions\".")),
            // "all" only touches what is on this PC.
            ["all"] => agents::status().into_iter().filter(|s| action == "remove" || s.found).map(|s| s.id).collect(),
            names => names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>(),
        };
        // A problem with one must not keep the others from being set up or removed.
        let problems: Vec<Error> = chosen
            .iter()
            .filter_map(|id| {
                let now = agents::status().into_iter().find(|s| s.id == *id).map_or((false, false), |s| (s.skill, s.mcp));
                let (skill, mcp) = change(now).ok()?;
                agents::set(id, skill, mcp).err()
            })
            .collect();
        problems.iter().for_each(|e| eprintln!("{}\n{}", e.message, e.detail));
        if let Some(first) = problems.into_iter().next() {
            return Err(Error::new(first.message));
        }
    }
    for s in agents::status() {
        let state = match (s.skill, s.mcp) {
            _ if !s.found => "not found on this PC",
            (true, true) => "skill and MCP",
            (true, false) => "skill",
            (false, true) => "MCP",
            (false, false) => "not set up",
        };
        print(&format!("{:<10} {state}", s.id))?;
    }
    print("any other  can add the tools to itself: ots agents instructions")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(tool: &str, args: &[&str]) -> Call {
        parse(tools::find(tool).unwrap(), &args.iter().map(|a| a.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn reads_options_in_every_form() {
        let call = parse_ok("trim-video", &["a.mp4", "--start", "1:00", "--end=2:00", "--fast", "--out", "x", "--json"]);
        assert_eq!(call.request.values["start"], "1:00");
        assert_eq!(call.request.values["end"], "2:00");
        assert_eq!(call.request.values["fast"], true);
        assert!(call.json && call.out_dir.unwrap().is_absolute() && call.request.inputs[0].is_absolute());
        assert_eq!(parse_ok("change-volume", &["a.mp3", "--db", "-6"]).request.values["db"], -6.0);
        assert_eq!(parse_ok("trim-video", &["--fast", "false", "a.mp4"]).request.values["fast"], false);
        assert_eq!(parse_ok("url-encode", &["--", "--json"]).request.text, "--json");
    }

    #[test]
    fn refuses_what_it_does_not_understand() {
        for args in [&["a.mp4", "--nope", "1"][..], &["a.mp4", "--start"], &[], &["a.mp4", "--fast=maybe"]] {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            assert!(parse(tools::find("trim-video").unwrap(), &args).is_err(), "{args:?}");
        }
        assert!(find("compress").err().unwrap().message.contains("compress-video"));
    }

    #[test]
    fn windows_style_options() {
        let call = parse_ok("trim-video", &["a.mp4", "/start:1:00", "/fast", "/json", "/out", "x"]);
        assert_eq!((&call.request.values["start"], &call.request.values["fast"]), (&"1:00".into(), &true.into()));
        assert!(call.json && call.out_dir.is_some() && call.request.inputs.len() == 1);
        // Not an option of this tool, so it is text.
        assert_eq!(parse_ok("url-encode", &["/start"]).request.text, "/start");
    }

    #[test]
    fn asks_for_help_in_every_way() {
        for word in ["help", "--help", "-h", "/help", "/HELP", "/?", "-?", "C:/Program Files/Git/help"] {
            assert!(is_help(word), "{word}");
        }
        assert!(!is_help("https://example.com/help") && !is_help("https://example.com/?"));
        assert!(!is_help("helper") && !is_help(r"C:\Users\me\help"));
        assert!(asks_for_help(&["a.mp4", "/?"]) && asks_for_help(&["help"]));
        assert!(!asks_for_help(&["help", "a.mp4"]) && !asks_for_help(&["--", "/help"]));
    }

    #[test]
    fn examples_are_valid() {
        for tool in tools::all() {
            let text = example(tool);
            let args: Vec<String> = text.split(' ').skip(2).map(|a| a.trim_matches('"').to_string()).collect();
            let error = parse(tool, &args).err().map(|e| e.message).unwrap_or_default();
            // The example names a second file that isn't there.
            assert!(error.is_empty() || error.contains("this file could not be found"), "{text}: {error}");
        }
    }

    #[test]
    fn the_readme_knows_how_many_tools_there_are() {
        let readme = include_str!("../../../README.md");
        assert!(readme.contains(&format!("{} file tools", tools::all().count())), "update the number in README.md");
    }

    #[test]
    fn wildcards() {
        let m = |p: &str, n: &str| matches(&p.chars().collect::<Vec<_>>(), &n.chars().collect::<Vec<_>>());
        assert!(m("*.mp4", "a.b.mp4") && m("a?.*", "ab.x") && m("*", "") && !m("*.mp4", "a.mp3") && !m("?", ""));
    }
}

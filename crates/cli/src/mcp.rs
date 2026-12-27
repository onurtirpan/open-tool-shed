//! `ots mcp`: a Model Context Protocol server over standard input and output.
//!
//! It speaks the current protocol, where every request stands alone, and the older ones that start
//! with `initialize`. Assistants get two tools instead of dozens, which keeps their context small.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use ots_core::Result;
use ots_core::jobs::{Job, State};
use serde_json::{Value, json};

use crate::command::{describe, read_request, result_json, search};
use crate::runner::Runner;

const CURRENT: &str = "2026-07-28";
/// Versions with a handshake, newest first.
const OLDER: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Open Tool Shed works on files on this Windows PC: video, audio, images, PDF, speech to text, text recognition, background removal, QR codes, checksums and video downloads. Call find_tools first to get a tool's id and options, then run_tool. Results are new files; originals are never changed.";

const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const PARSE_ERROR: i64 = -32700;
const UNSUPPORTED_VERSION: i64 = -32022;

/// A `tools/call` that is still running.
struct Running {
    jobs: Vec<Job>,
    progress_token: Option<Value>,
    steps: u64,
}

type Calls = Arc<Mutex<HashMap<String, Running>>>;

pub fn serve() -> Result<()> {
    let calls = Calls::default();
    let watcher = calls.clone();
    let runner = Runner::new(move |job| on_change(&watcher, job))?;
    let mut input = std::io::stdin().lock();
    let mut line = Vec::new();
    // As bytes, because a single broken letter must not end the connection.
    while input.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
        let message = String::from_utf8_lossy(&std::mem::take(&mut line)).into_owned();
        if message.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(&message) {
            // One old version of the protocol can send several at once.
            Ok(Value::Array(messages)) => messages.iter().for_each(|message| handle(message, &runner, &calls)),
            Ok(message) => handle(&message, &runner, &calls),
            Err(e) => send(&failure(&Value::Null, PARSE_ERROR, &format!("Not valid JSON: {e}"))),
        }
    }
    // The assistant closed the connection. Nobody is waiting for results any more.
    runner.jobs.shut_down();
    Ok(())
}

fn handle(message: &Value, runner: &Runner, calls: &Calls) {
    let method = message["method"].as_str().unwrap_or_default();
    let params = &message["params"];
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
        if method == "notifications/cancelled" {
            // Take it off the list first, because a cancelled request must not be answered.
            let running = lock(calls).remove(&params["requestId"].to_string());
            running.into_iter().flat_map(|r| r.jobs).for_each(|job| runner.jobs.cancel(job.id));
        }
        return;
    };
    let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
    if let Some(version) = version.filter(|v| *v != CURRENT && !OLDER.contains(v)) {
        let supported: Vec<&str> = std::iter::once(CURRENT).chain(OLDER.iter().copied()).collect();
        let mut error = failure(id, UNSUPPORTED_VERSION, "Unsupported protocol version");
        error["error"]["data"] = json!({"supported": supported, "requested": version});
        return send(&error);
    }
    match method {
        "initialize" => {
            let wanted = params["protocolVersion"].as_str().unwrap_or_default();
            let version = OLDER.iter().find(|v| **v == wanted).unwrap_or(&OLDER[0]);
            send(&json!({"jsonrpc": "2.0", "id": id, "result": {
                "protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": server_info(), "instructions": INSTRUCTIONS
            }}));
        }
        "server/discover" => {
            let result = json!({"supportedVersions": [CURRENT], "capabilities": {"tools": {}}, "instructions": INSTRUCTIONS});
            send(&success(id, cacheable(result)));
        }
        "ping" => send(&success(id, json!({}))),
        "tools/list" => send(&success(id, cacheable(json!({"tools": definitions()})))),
        "tools/call" => call(id, params, runner, calls),
        "" => send(&failure(id, INVALID_REQUEST, "The request has no method.")),
        _ => send(&failure(id, METHOD_NOT_FOUND, &format!("Unknown method {method}"))),
    }
}

fn definitions() -> Value {
    json!([
        {
            "name": "find_tools",
            "title": "Find file tools",
            "description": "Find a tool for a job on local files, with its id, accepted file types and options. Search with one or two words such as \"compress video\", \"heic\", \"merge pdf\" or \"download\". No words lists every tool by name.",
            "inputSchema": {
                "type": "object",
                "properties": {"query": {"type": "string", "description": "One or two words. All of them have to match."}},
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "run_tool",
            "title": "Run a file tool",
            "description": "Run a tool found with find_tools. Saves new files next to the originals, or in output_folder, and returns their paths. Originals are never changed or replaced. Long videos can take minutes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool": {"type": "string", "description": "The id, for example compress-video."},
                    "files": {"type": "array", "items": {"type": "string"}, "description": "Full Windows paths. The order matters when files are merged."},
                    "text": {"type": "string", "description": "For tools that take text or a link."},
                    "options": {"type": "object", "description": "Options as find_tools describes them, without the dashes: {\"quality\": \"28\"}."},
                    "output_folder": {"type": "string", "description": "Full path. Optional."}
                },
                "required": ["tool"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true}
        }
    ])
}

fn call(id: &Value, params: &Value, runner: &Runner, calls: &Calls) {
    let arguments = &params["arguments"];
    match params["name"].as_str() {
        Some("find_tools") => send(&success(id, content(&find(arguments["query"].as_str().unwrap_or_default()), false))),
        Some("run_tool") => {
            // The lock keeps a very fast job from finishing before it is on the list.
            let mut calls = lock(calls);
            match start(arguments, runner) {
                Ok(jobs) => {
                    let progress_token = params["_meta"].get("progressToken").cloned();
                    calls.insert(id.to_string(), Running { jobs, progress_token, steps: 0 });
                }
                // The assistant can read this and try again, so it is a result and not a protocol error.
                Err(error) => send(&success(id, content(&error.message, true))),
            }
        }
        _ => send(&failure(id, INVALID_PARAMS, "Unknown tool")),
    }
}

fn find(query: &str) -> String {
    let found: Vec<_> = search(query.split_whitespace()).collect();
    if found.is_empty() {
        return "Nothing matches. Try one simpler word, or no query to list every tool.".into();
    }
    if found.len() > 8 {
        let names: Vec<String> = found.iter().map(|t| format!("{}: {}", t.id, t.about)).collect();
        return format!("{}\n\nSearch for one of them to see its options.", names.join("\n"));
    }
    found.into_iter().map(describe).collect::<Vec<_>>().join("\n\n")
}

fn start(arguments: &Value, runner: &Runner) -> Result<Vec<Job>> {
    let (request, out_dir) = read_request(arguments)?;
    runner.start(request, out_dir, downloads_folder())
}

/// Called for every step of every job. Answers a call when all its jobs are finished.
fn on_change(calls: &Calls, job: &Job) {
    let mut calls = lock(calls);
    let Some((id, running)) = calls.iter_mut().find(|(_, r)| r.jobs.iter().any(|j| j.id == job.id)) else { return };
    let id = id.clone();
    for known in &mut running.jobs {
        if known.id == job.id {
            *known = job.clone();
        }
    }
    if running.jobs.iter().all(|j| j.state.is_finished()) {
        let jobs = calls.remove(&id).map(|r| r.jobs).unwrap_or_default();
        let results: Vec<Value> = jobs.iter().map(result_json).collect();
        let failed = !jobs.iter().any(|j| matches!(j.state, State::Done { .. }));
        let text = serde_json::to_string_pretty(&results).expect("results are plain data");
        let id = serde_json::from_str(&id).expect("it was JSON before");
        return send(&success(&id, content(&text, failed)));
    }
    if let (Some(token), State::Running { progress }) = (&running.progress_token, &job.state) {
        let done: f64 = running
            .jobs
            .iter()
            .map(|j| {
                if j.state.is_finished() {
                    1.0
                } else if j.id == job.id {
                    *progress
                } else {
                    0.0
                }
            })
            .sum();
        // Whole percents are enough, and the number has to grow every time.
        let step = (done / running.jobs.len() as f64 * 100.0) as u64;
        if step > running.steps {
            running.steps = step;
            send(&json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": token, "progress": step, "total": 100}}));
        }
    }
}

fn content(text: &str, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

/// The tools only change with the app, so assistants may remember them for an hour.
fn cacheable(mut result: Value) -> Value {
    result["ttlMs"] = json!(3_600_000);
    result["cacheScope"] = json!("public");
    result
}

/// Older assistants ignore the fields that only the current protocol knows.
fn success(id: &Value, mut result: Value) -> Value {
    result["resultType"] = json!("complete");
    result["_meta"] = json!({"io.modelcontextprotocol/serverInfo": server_info()});
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn server_info() -> Value {
    json!({"name": "open-tool-shed", "title": "Open Tool Shed", "version": env!("CARGO_PKG_VERSION")})
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn lock(calls: &Calls) -> MutexGuard<'_, HashMap<String, Running>> {
    calls.lock().unwrap_or_else(|e| e.into_inner())
}

/// For results that have no original to sit next to.
fn downloads_folder() -> PathBuf {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let Ok(path) = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) else { return std::env::temp_dir() };
        let folder = path.to_string().map_or_else(|_| std::env::temp_dir(), PathBuf::from);
        CoTaskMemFree(Some(path.0.cast()));
        folder
    }
}

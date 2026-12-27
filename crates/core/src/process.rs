//! Runs a bundled program without a window and reads its output safely.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};

use crate::error::OrFail;
use crate::{Error, Result};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const KEEP_BYTES: usize = 64 * 1024;

pub struct Finished {
    pub code: i32,
    /// How many seconds of media FFmpeg wrote, if it said so.
    pub seconds: Option<f64>,
    /// The last 64 KB of the error output.
    pub stderr: String,
}

/// Runs `command` to the end, passing each line of its output to `on_line`.
pub fn run(command: &mut Command, stdin: Option<&str>, mut on_line: impl FnMut(&str)) -> Result<Finished> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new("A bundled program could not start. Reinstalling the app usually fixes this.").detail(format!("{program}: {e}")))?;

    if let (Some(text), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // A program that exits early closes the pipe. Its exit code tells the real story.
        let _ = pipe.write_all(text.as_bytes());
    }
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let stderr = std::thread::spawn(move || read_tail(&mut stderr));

    let mut stdout = BufReader::new(child.stdout.take().expect("stdout is piped"));
    let mut line = Vec::new();
    while stdout.read_until(b'\n', &mut line).unwrap_or(0) > 0 {
        on_line(String::from_utf8_lossy(&line).trim_end());
        line.clear();
    }
    let status = child.wait().or_fail("A bundled program could not be watched.")?;
    Ok(Finished { code: status.code().unwrap_or(-1), seconds: None, stderr: stderr.join().unwrap_or_default() })
}

pub fn read_tail(reader: &mut impl Read) -> String {
    let mut tail = Vec::new();
    let mut chunk = [0; 8192];
    while let Ok(n @ 1..) = reader.read(&mut chunk) {
        tail.extend_from_slice(&chunk[..n]);
        if tail.len() > 2 * KEEP_BYTES {
            tail.drain(..tail.len() - KEEP_BYTES);
        }
    }
    String::from_utf8_lossy(&tail).into_owned()
}

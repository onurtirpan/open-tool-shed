//! What a running tool gets to work with: its inputs, its options and safe ways to do things.

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::engine::Engines;
use crate::output::Pending;
use crate::process::{self, Finished};
use crate::tool::Values;
use crate::{Error, Result};

pub enum Report {
    /// From 0 to 1.
    Progress(f64),
    /// A temporary file was made. It has to go if the job is killed.
    Temp(PathBuf),
}

pub struct Ctx<'a> {
    pub inputs: Vec<PathBuf>,
    pub text: String,
    pub values: Values,
    pub engines: Engines,
    /// Where results go. `None` means next to the original.
    pub out_dir: Option<PathBuf>,
    /// Used when there is no original, or when its folder can't be written to.
    pub fallback_dir: PathBuf,
    pub report: &'a dyn Fn(Report),
    /// The part of the progress bar the current step fills.
    pub span: Cell<(f64, f64)>,
    /// The part of the stated length that every track of the inputs reaches. 1 is all of it.
    pub sure_share: Cell<f64>,
    pub notes: RefCell<Vec<String>>,
    pub warnings: RefCell<Vec<String>>,
}

/// Builds an argument list from mixed strings and paths.
#[macro_export]
macro_rules! args {
    ($($arg:expr),* $(,)?) => { vec![$(std::ffi::OsString::from($arg)),*] };
}

impl Ctx<'_> {
    pub fn input(&self) -> &Path {
        &self.inputs[0]
    }

    pub fn progress(&self, fraction: f64) {
        let (from, to) = self.span.get();
        (self.report)(Report::Progress(from + (to - from) * fraction.clamp(0.0, 1.0)));
    }

    /// The next step fills the progress bar between these two points.
    pub fn step(&self, from: f64, to: f64) {
        self.span.set((from, to));
        self.progress(0.0);
    }

    /// A new result file named after `source`, like "holiday (compressed).mp4".
    pub fn output(&self, source: &Path, label: &str, extension: &str) -> Result<Pending> {
        self.pending(source, |dir| Pending::file(dir, &labelled(source, label), extension))
    }

    /// A new result folder, for tools that make many files.
    pub fn output_folder(&self, source: &Path, label: &str) -> Result<Pending> {
        self.pending(source, |dir| Pending::folder(dir, &labelled(source, label)))
    }

    fn pending(&self, source: &Path, make: impl Fn(&Path) -> Result<Pending>) -> Result<Pending> {
        let wanted = match (&self.out_dir, source.parent()) {
            (Some(dir), _) => dir,
            (None, Some(dir)) if !dir.as_os_str().is_empty() => dir,
            _ => &self.fallback_dir,
        };
        let pending = make(wanted).or_else(|_| {
            let pending = make(&self.fallback_dir)?;
            self.note(format!("Saved in {}, because the usual folder can't be written to.", self.fallback_dir.display()));
            Ok::<_, Error>(pending)
        })?;
        (self.report)(Report::Temp(pending.path.clone()));
        Ok(pending)
    }

    /// A private folder for intermediate files.
    pub fn scratch(&self) -> Result<Pending> {
        let pending = Pending::folder(&std::env::temp_dir(), "scratch")?;
        (self.report)(Report::Temp(pending.path.clone()));
        Ok(pending)
    }

    /// Arguments that open `path` as an input. The contents of a file can claim to be a playlist that
    /// points at other files or at a server. Only real media formats are let through.
    pub fn source(&self, path: &Path) -> Vec<OsString> {
        let mut source = SAFE_INPUT.map(OsString::from).to_vec();
        source.extend(args!["-i", path]);
        source
    }

    /// Runs FFmpeg. `seconds` is how long the result should get. It drives the progress bar, and a
    /// result that comes out clearly shorter gets a warning, because then the original is damaged.
    pub fn ffmpeg(&self, args: Vec<OsString>, seconds: Option<f64>) -> Result<Finished> {
        let finished = self.ffmpeg_in(&self.engines.dir, args, seconds)?;
        self.check_length(finished.seconds, seconds);
        Ok(finished)
    }

    pub fn check_length(&self, reached: Option<f64>, expected: Option<f64>) {
        if let (Some(reached), Some(expected)) = (reached, expected)
            && reached < expected * self.sure_share.get() * 0.97 - 1.0
        {
            self.warn(format!(
                "Only {} of {} could be read, so the original is damaged or incomplete. Keep it.",
                length_text(reached),
                length_text(expected)
            ));
        }
    }

    /// Runs FFmpeg inside `dir`, for numbered or temporary file names.
    pub fn ffmpeg_in(&self, dir: &Path, args: Vec<OsString>, seconds: Option<f64>) -> Result<Finished> {
        let mut command = self.engines.command("ffmpeg.exe")?;
        command.current_dir(dir).args(["-hide_banner", "-nostdin", "-nostats", "-progress", "pipe:1", "-y"]).args(&args);
        let mut reached = None;
        let mut finished = process::run(&mut command, None, |line| {
            let Some(micros) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) else { return };
            reached = Some(micros / 1e6);
            if let Some(seconds) = seconds.filter(|s| *s > 0.0) {
                self.progress(micros / 1e6 / seconds);
            }
        })?;
        finished.seconds = reached;
        if finished.code == 0 {
            return Ok(finished);
        }
        Err(Error::new(ffmpeg_message(&finished.stderr)).detail(last_lines(&finished.stderr, 25)))
    }

    /// Runs qpdf, optionally inside `dir`. Arguments go through its input, so passwords never show up
    /// in the process list.
    pub fn qpdf(&self, args: &[OsString], dir: Option<&Path>) -> Result<()> {
        if self.inputs.iter().any(|input| args.iter().any(|arg| arg == input) && is_signed(input)) {
            self.warn("This PDF has a digital signature. It is not valid for the changed copy, so keep the original.");
        }
        // qpdf can't open paths beyond 260 characters, so those files take a detour.
        let scratch = self.scratch()?;
        let mut args = args.to_vec();
        let mut result = None;
        let last = args.len() - 1;
        for (i, arg) in args.iter_mut().enumerate() {
            let path = PathBuf::from(&*arg);
            if arg.len() < 240 || !path.is_file() {
                continue;
            }
            let short = scratch.path.join(format!("{i}.pdf"));
            if i == last {
                result = Some((short.clone(), path));
            } else {
                std::fs::copy(&path, &short)?;
            }
            *arg = short.into();
        }
        let mut command = self.engines.command("qpdf.exe")?;
        command.arg("@-").current_dir(dir.unwrap_or(&scratch.path));
        let lines: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        let finished = process::run(&mut command, Some(&lines.join("\n")), |_| {})?;
        match finished.code {
            0 => {}
            3 => self.warn("The PDF had errors. They were repaired where possible, so check the result."),
            _ => return Err(Error::new(qpdf_message(&finished.stderr)).detail(last_lines(&finished.stderr, 10))),
        }
        if let Some((short, real)) = result {
            std::fs::copy(short, real)?;
        }
        Ok(())
    }

    /// Asks qpdf for details about a PDF.
    pub fn qpdf_json(&self, args: Vec<OsString>) -> Result<serde_json::Value> {
        let mut command = self.engines.command("qpdf.exe")?;
        command.arg("@-");
        let lines: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
        let mut json = String::new();
        let finished = process::run(&mut command, Some(&lines.join("\n")), |line| {
            json.push_str(line);
            json.push('\n');
        })?;
        match serde_json::from_str(&json) {
            Ok(value) if matches!(finished.code, 0 | 3) => Ok(value),
            _ => Err(Error::new(qpdf_message(&finished.stderr)).detail(last_lines(&finished.stderr, 10))),
        }
    }

    /// Adds something good to know to the result.
    pub fn note(&self, text: impl Into<String>) {
        add_once(&self.notes, text.into());
    }

    /// Adds something the user has to know before trusting the result.
    pub fn warn(&self, text: impl Into<String>) {
        add_once(&self.warnings, text.into());
    }
}

/// Containers and raw formats FFmpeg may open. Playlists (DASH, HLS, concat) are left out on purpose.
pub const SAFE_INPUT: [&str; 4] = [
    "-format_whitelist",
    "mov,matroska,avi,asf,flv,mpeg,mpegts,mpegvideo,ogg,wav,w64,mp3,flac,aac,aiff,amr,ac3,eac3,dts,gif",
    "-protocol_whitelist",
    "file",
];

fn add_once(list: &RefCell<Vec<String>>, text: String) {
    if !list.borrow().contains(&text) {
        list.borrow_mut().push(text);
    }
}

fn length_text(seconds: f64) -> String {
    let whole = seconds.round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Looks for the entry that says which bytes a signature protects. It is never compressed.
fn is_signed(pdf: &Path) -> bool {
    let bytes = std::fs::read(pdf).unwrap_or_default();
    let count = |word: &[u8]| bytes.windows(word.len()).filter(|w| *w == word).count();
    // Adobe also "signs" forms to switch on features of its reader (UR3). That is nobody's signature.
    count(b"/ByteRange") > usize::from(count(b"/UR3") > 0)
}

fn labelled(source: &Path, label: &str) -> String {
    let stem = source.file_stem().unwrap_or_default().to_string_lossy();
    if label.is_empty() { stem.into_owned() } else { format!("{stem} ({label})") }
}

fn ffmpeg_message(stderr: &str) -> &'static str {
    if stderr.contains("No space left on device") {
        "The disk is full. Free up some space and try again."
    } else if stderr.contains("Invalid data found") || stderr.contains("moov atom not found") || stderr.contains("not on whitelist") {
        "This file is damaged, incomplete or not a real media file."
    } else if stderr.contains("Permission denied") {
        "Windows denied access to a file. It may be open in another app."
    } else if stderr.contains("Cannot allocate memory") {
        "There isn't enough free memory for this file. Close other apps or try a smaller size."
    } else {
        "FFmpeg could not finish this file."
    }
}

fn qpdf_message(stderr: &str) -> &'static str {
    if stderr.contains("invalid password") {
        "This PDF is locked with a password. Use the Remove password tool first, with the right password."
    } else if stderr.contains("No space left") {
        "The disk is full. Free up some space and try again."
    } else if stderr.contains("not a PDF file") || stderr.contains("unable to find trailer") {
        "This file is damaged or not a real PDF."
    } else {
        "This PDF could not be processed."
    }
}

fn last_lines(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..].join("\n")
}

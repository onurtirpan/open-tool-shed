use std::process::Command;

use crate::ctx::{Ctx, Report};
use crate::output::{self, Pending};
use crate::tool::{Category, Input, Outcome, Tool, choice};
use crate::{Error, Result, args, process};

pub const TOOLS: &[Tool] = &[Tool {
    id: "download-video",
    name: "Download video",
    about: "Save a video from a link. Only download what you have the right to.",
    category: Category::Download,
    input: Input::Text { label: "Link to the video" },
    fields: &[choice(
        "quality",
        "Save as",
        "best",
        &[
            ("best", "Video, best quality"),
            ("1080", "Video, up to 1080p"),
            ("720", "Video, up to 720p"),
            ("480", "Video, up to 480p"),
            ("mp3", "Sound only, MP3"),
            ("m4a", "Sound only, M4A"),
        ],
    )],
    run: download,
}];

fn download(ctx: &Ctx) -> Result<Outcome> {
    let link = ctx.text.trim();
    if !(link.starts_with("https://") || link.starts_with("http://")) || link.contains(char::is_whitespace) {
        return Err(Error::new("Paste one complete link that starts with https://"));
    }
    let dir = ctx.out_dir.as_deref().unwrap_or(&ctx.fallback_dir);
    std::fs::create_dir_all(dir)?;
    let folder = Pending::folder(dir, "download")?;
    (ctx.report)(Report::Temp(folder.path.clone()));

    // The user's own yt-dlp settings and plugins could change what happens, so they are ignored.
    let mut args = args![
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--match-filters",
        "!is_live",
        "--windows-filenames",
        "--encoding",
        "utf-8",
        "--socket-timeout",
        "30",
        "--retries",
        "5",
        "--quiet",
        "--progress",
        "--newline",
        "--progress-template",
        "download:ots %(progress._percent_str)s",
        "--ffmpeg-location",
        &ctx.engines.dir,
        "--js-runtimes",
        &format!("quickjs:{}", ctx.engines.path("qjs.exe")?.display()),
        "-o",
        "%(title).150B.%(ext)s",
    ];
    args.extend(match ctx.values.str("quality") {
        sound @ ("mp3" | "m4a") => args!["-f", "ba/b", "-x", "--audio-format", sound, "--audio-quality", "2"],
        quality => {
            let size = if quality == "best" { "res".into() } else { format!("res:{quality}") };
            // Between equal resolutions, prefer what plays on every PC and phone.
            args!["-f", "bv*+ba/b", "-S", &format!("{size},vcodec:h264,acodec:m4a"), "--merge-output-format", "mp4/mkv"]
        }
    });
    args.extend(args!["--", link]);

    // yt-dlp unpacks itself into TEMP and leaves that behind when it is stopped. In here it gets
    // cleaned up. It runs inside the folder, because it would replace "%NAME%" in a path.
    let scratch = ctx.scratch()?;
    let mut command = Command::new(ctx.engines.downloader()?);
    command.args(&args).current_dir(&folder.path).env("TEMP", &scratch.path).env("TMP", &scratch.path);

    // Picture and sound arrive as two downloads, each counting from 0 to 100.
    let (mut part, mut last) = (0, 0.0);
    let finished = process::run(&mut command, None, |line| {
        let Some(percent) = line.strip_prefix("ots").and_then(|p| p.trim().trim_end_matches('%').parse::<f64>().ok()) else { return };
        if percent < last {
            part += 1;
        }
        last = percent;
        let (from, size) = if part == 0 { (0.0, 0.85) } else { (0.85, 0.13) };
        ctx.progress(from + size * percent / 100.0);
    })?;
    if finished.code != 0 {
        return Err(Error::new(message(&finished.stderr)).detail(finished.stderr.trim()));
    }
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&folder.path)? {
        files.push(output::keep(&entry?.path(), dir)?);
    }
    if files.is_empty() {
        return Err(Error::new("There was nothing to download. Live streams only work after they have ended."));
    }
    Ok(Outcome { files, ..Outcome::default() })
}

fn message(stderr: &str) -> &'static str {
    let has = |parts: &[&str]| parts.iter().any(|p| stderr.contains(p));
    if has(&["getaddrinfo failed", "Failed to resolve", "timed out", "Connection refused", "unreachable"]) {
        "The site could not be reached. Check the link and your internet connection."
    } else if has(&["Unsupported URL", "No video could be found", "is not a valid URL"]) {
        "No video was found at this link."
    } else if has(&["Sign in", "log in", "login", "Private video", "members-only", "cookies"]) {
        "The site only shows this video to people who are signed in, so it can't be downloaded here."
    } else if has(&["not available", "unavailable", "removed", "HTTP Error 404"]) {
        "This video isn't available. It may have been removed or blocked in your country."
    } else {
        "The site refused the download or has changed. Update the downloader in Settings and try again."
    }
}

use std::path::Path;

use super::{Tool, edit_picture_in, extension, filters, h264, main_streams, tool};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::media::Media;
use crate::tool::{Outcome, choice, file};
use crate::tools::audio::aac;
use crate::{Error, Result};

pub const TOOL: Tool = tool(
    "add-subtitles",
    "Add subtitles",
    "Show subtitles in the picture, or add them as a track that can be switched on and off.",
    &[
        file("subtitles", "Subtitle file", &["srt", "vtt", "ass", "ssa"]).required(),
        choice("mode", "Show them", "burn", &[("burn", "Always, as part of the picture"), ("track", "Only when switched on in the player")]),
        choice("size", "Text size", "normal", &[("small", "Small"), ("normal", "Normal"), ("large", "Large")])
            .when("mode", &["burn"])
            .help("ASS files keep their own size."),
        choice("letters", "Alphabet", "auto", LETTERS).help("Only matters for old files. Choose one if letters look wrong."),
    ],
    add,
);

const LETTERS: &[(&str, &str)] = &[
    ("auto", "Detect"),
    ("CP1254", "Turkish"),
    ("CP1252", "Western European"),
    ("CP1250", "Central European"),
    ("CP1251", "Cyrillic"),
    ("CP1253", "Greek"),
    ("CP1256", "Arabic"),
    ("CP1255", "Hebrew"),
    ("GB18030", "Chinese, simplified"),
    ("CP950", "Chinese, traditional"),
    ("CP932", "Japanese"),
    ("CP949", "Korean"),
];

fn add(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let scratch = ctx.scratch()?;
    let subtitles = clean(ctx, &scratch.path)?;
    if ctx.values.str("mode") == "track" {
        return add_track(ctx, &scratch.path, subtitles, &media, true).or_else(|_| add_track(ctx, &scratch.path, subtitles, &media, false));
    }
    let mut filter = format!("subtitles={subtitles}");
    if subtitles == "clean.srt" {
        let size = match ctx.values.str("size") {
            "small" => 12.0,
            "normal" => 16.0,
            _ => 22.0,
        };
        // Encoding -1 puts "?" and brackets on the right side of Arabic and Hebrew.
        // Sizes count in 288ths of the height, which would be far too large for upright videos.
        let shape = f64::from(video.width.min(video.height)) / f64::from(video.height);
        filter += &format!(":force_style='FontSize={:.2},Outline={shape:.2},Encoding=-1'", size * shape);
    }
    edit_picture_in(ctx, &scratch.path, "subtitles", &[filter])
}

/// Rewrites the subtitle file as clean.ass or clean.srt in `dir`. That sorts out old letters, and
/// a playlist with the name of a subtitle file never gets near the picture filter.
fn clean(ctx: &Ctx, dir: &Path) -> Result<&'static str> {
    let path = ctx.values.path("subtitles").or_fail("Choose a subtitle file.")?;
    let (bytes, letters) = decode(ctx, std::fs::read(path)?)?;
    std::fs::write(dir.join("original"), &bytes)?;
    // The contents decide, not the extension.
    let text = String::from_utf8_lossy(&bytes);
    let (format, name, sign) = if text.contains("[Script Info]") {
        ("ass", "clean.ass", "Dialogue:")
    } else if text.trim_start_matches('\u{feff}').starts_with("WEBVTT") {
        ("webvtt", "clean.srt", "-->")
    } else {
        ("srt", "clean.srt", "-->")
    };
    const UNREADABLE: &str = "These subtitles could not be read. Choose their alphabet under Alphabet, or try another file.";
    let mut complete = false;
    for letters in letters {
        let mut args = letters.map_or_else(Vec::new, |letters| args!["-sub_charenc", letters]);
        args.extend(args!["-f", format, "-i", "original", name]);
        let finished = ctx.ffmpeg_in(dir, args, None).map_err(|e| Error::new(UNREADABLE).detail(e.detail))?;
        // FFmpeg leaves out lines with letters the alphabet doesn't have, and calls that a success.
        complete = !finished.stderr.contains("Unable to recode");
        if complete {
            break;
        }
    }
    if !complete {
        return Err(Error::new(UNREADABLE));
    }
    if !std::fs::read(dir.join(name))?.windows(sign.len()).any(|part| part == sign.as_bytes()) {
        return Err(Error::new("There are no subtitles in this file."));
    }
    Ok(name)
}

/// Returns the text and the encodings to try, best one first. `None` means UTF-8.
fn decode<'a>(ctx: &'a Ctx, bytes: Vec<u8>) -> Result<(Vec<u8>, Vec<Option<&'a str>>)> {
    if let [0xff, 0xfe, ..] | [0xfe, 0xff, ..] = bytes[..] {
        let read = if bytes[0] == 0xff { u16::from_le_bytes } else { u16::from_be_bytes };
        let units: Vec<u16> = bytes[2..].as_chunks().0.iter().map(|pair| read(*pair)).collect();
        return Ok((String::from_utf16_lossy(&units).into_bytes(), vec![None]));
    }
    let text = String::from_utf8_lossy(&bytes);
    let broken = text.matches('\u{fffd}').count();
    let special = text.chars().filter(|c| !c.is_ascii()).count() - broken;
    // A few broken letters among many good ones: this is UTF-8, just damaged.
    if broken * 10 <= special {
        return Ok((text.into_owned().into_bytes(), vec![None]));
    }
    let chosen = ctx.values.str("letters");
    if chosen != "auto" {
        return Ok((bytes, vec![Some(chosen)]));
    }
    // Languages with Latin letters mostly use plain ones.
    if bytes.iter().filter(|b| !b.is_ascii()).count() > 2 * bytes.iter().filter(|b| b.is_ascii_alphabetic()).count() {
        return Err(Error::new("This is an old subtitle file that doesn't say which alphabet it uses. Choose it under Alphabet."));
    }
    ctx.note("This old subtitle file doesn't say which alphabet it uses. If letters look wrong, choose it under Alphabet.");
    // Turkish is almost the same as Western European. It lacks a few letters, such as Ž.
    Ok((bytes, vec![Some("CP1254"), Some("CP1252")]))
}

/// Adds a track without touching picture and sound. Some old files can't be moved to a new container
/// as they are, those are re-encoded with `copy` off.
fn add_track(ctx: &Ctx, dir: &Path, subtitles: &str, media: &Media, copy: bool) -> Result<Outcome> {
    let is_mp4 = ["mp4", "m4v", "mov"].contains(&extension(ctx.input()).as_str());
    let format = if is_mp4 { extension(ctx.input()) } else { "mkv".into() };
    let out = ctx.output(ctx.input(), "subtitles", &format)?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-i", subtitles]);
    let mut others = 0;
    if copy {
        args.extend(args!["-map", "0:V:0", "-map", "0:a?", "-map", "0:s?"]);
        if !is_mp4 {
            // Fonts for the subtitles that are already there.
            args.extend(args!["-map", "0:t?"]);
        }
        others = media.raw["streams"].as_array().into_iter().flatten().filter(|s| s["codec_type"] == "subtitle").count();
        args.extend(args!["-c", "copy"]);
    } else {
        args.extend(main_streams(ctx, media));
        args.extend(args!["-vf", &filters(media.video()?, &[])]);
        args.extend(h264("20"));
        args.extend(aac(192));
    }
    if let Some(seconds) = media.seconds {
        // Subtitles that go on after the video would make the file look hours long.
        args.extend(args!["-t", &(seconds + 0.05).to_string()]);
    }
    let codec = if is_mp4 {
        "mov_text"
    } else if subtitles == "clean.ass" {
        "ass"
    } else {
        "srt"
    };
    args.extend(args!["-map", "1:0", &format!("-c:s:{others}"), codec]);
    args.extend(args!["-disposition:s", "0", &format!("-disposition:s:{others}"), "default", &out.path]);
    let finished = ctx.ffmpeg_in(dir, args, media.seconds)?;
    ctx.check_length(finished.seconds, media.seconds);
    if is_mp4 && subtitles == "clean.ass" {
        ctx.note("MP4 files can't keep the styling of ASS subtitles.");
    }
    Ok(Outcome::file(out.commit()?))
}

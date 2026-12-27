use std::ffi::OsString;

use serde_json::Value;

use super::extension;
use super::video::{Part, tempo};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::media::Media;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, number, time};
use crate::{Error, Result};

pub mod silence;

pub const FILES: &[&str] = &["mp3", "m4a", "wav", "flac", "ogg", "opus", "aac", "wma", "aif", "aiff", "amr", "ac3", "mka", "m4b"];
pub const FORMATS: &[(&str, &str)] =
    &[("mp3", "MP3"), ("m4a", "M4A (AAC)"), ("wav", "WAV, lossless"), ("flac", "FLAC, lossless"), ("ogg", "OGG Vorbis"), ("opus", "Opus")];

const fn tool(id: &'static str, name: &'static str, about: &'static str, fields: &'static [Field], run: fn(&Ctx) -> Result<Outcome>) -> Tool {
    Tool { id, name, about, category: Category::Audio, input: Input::EachFile { extensions: FILES }, fields, run }
}

pub const TOOLS: &[Tool] = &[
    tool(
        "convert-audio",
        "Convert audio",
        "Change audio to MP3, M4A, WAV, FLAC, OGG or Opus.",
        &[
            choice("format", "Format", "mp3", FORMATS),
            choice("bitrate", "Quality", "192", &[("128", "Small file"), ("192", "Good"), ("320", "Best")])
                .when("format", &["mp3", "m4a", "ogg", "opus"]),
        ],
        convert,
    ),
    tool(
        "trim-audio",
        "Trim audio",
        "Keep only the part between two times.",
        &[
            time("start", "Start", "0:00").help("Seconds, or minutes:seconds. Empty means the beginning."),
            time("end", "End", "end of file").help("Empty means the end."),
        ],
        trim,
    ),
    Tool {
        id: "merge-audio",
        name: "Merge audio",
        about: "Join recordings into one file, in the order you choose.",
        category: Category::Audio,
        input: Input::AllFiles { extensions: FILES, min: 2 },
        fields: &[choice("format", "Format", "mp3", FORMATS)],
        run: merge,
    },
    tool(
        "clean-up-audio",
        "Clean up audio",
        "Reduce background noise and hum, then even out the volume.",
        &[choice("strength", "Noise reduction", "12", &[("6", "Light"), ("12", "Medium"), ("24", "Strong")])
            .help("Strong can make voices sound hollow.")],
        clean_up,
    ),
    tool(
        "normalize-volume",
        "Normalize volume",
        "Bring recordings to the same loudness.",
        &[choice("target", "Loudness", "-16", &[("-14", "Streaming, −14 LUFS"), ("-16", "Podcast, −16 LUFS"), ("-23", "Broadcast, −23 LUFS")])],
        normalize,
    ),
    tool(
        "change-volume",
        "Change volume",
        "Make audio louder or quieter.",
        &[number("db", "Change", 6.0, [-40.0, 40.0, 1.0], "dB")
            .help("+6 dB is clearly louder, −6 dB clearly quieter. Loud peaks are softened so they don't distort.")],
        change_volume,
    ),
    tool(
        "change-audio-speed",
        "Change audio speed",
        "Speed audio up or slow it down. The pitch stays the same.",
        &[number("speed", "Speed", 1.5, [0.25, 4.0, 0.05], "×")],
        change_speed,
    ),
    silence::AUDIO,
];

/// AAC sound. FFmpeg's normal method can hang forever on mono recordings that go from complete
/// silence to sound, like a microphone being switched on. The fast one doesn't.
pub fn aac(kbps: u32) -> Vec<OsString> {
    args!["-c:a", "aac", "-aac_coder", "fast", "-b:a", &format!("{kbps}k")]
}

/// Encoder settings for each format in [`FORMATS`]. `deep` keeps more than 16 bits in WAV files.
pub fn audio_args(format: &str, kbps: u32, deep: bool) -> Vec<OsString> {
    let bitrate = format!("{kbps}k");
    match format {
        "mp3" => args!["-c:a", "libmp3lame", "-b:a", &bitrate],
        "m4a" => aac(kbps),
        "wav" => args!["-c:a", if deep { "pcm_s24le" } else { "pcm_s16le" }],
        "flac" => args!["-c:a", "flac"],
        // Vorbis refuses bitrates that don't suit the sample rate, but takes any quality level.
        "ogg" => args![
            "-c:a",
            "libvorbis",
            "-q:a",
            if kbps < 160 {
                "4"
            } else if kbps < 256 {
                "6"
            } else {
                "9"
            }
        ],
        // Opus only knows the common speaker layouts.
        _ => args!["-c:a", "libopus", "-b:a", &bitrate, "-filter:a", OPUS_LAYOUTS],
    }
}

const OPUS_LAYOUTS: &str = "aformat=channel_layouts=7.1|5.1|stereo|mono";

/// Edited files keep their format if it is one we can write.
fn same_format(ctx: &Ctx) -> String {
    let current = extension(ctx.input());
    if FORMATS.iter().any(|(id, _)| *id == current) { current } else { "m4a".into() }
}

/// Runs the first sound track through `filter` and saves it.
fn save(ctx: &Ctx, media: &Media, label: &str, format: &str, kbps: u32, filter: Option<&str>, seconds: Option<f64>) -> Result<Outcome> {
    let deep = media.audio()?.deep;
    let out = ctx.output(ctx.input(), label, format)?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:a:0"]);
    args.extend(audio_args(format, kbps, deep));
    let scratch = ctx.scratch()?;
    if let Some(filter) = filter {
        let layouts = if format == "opus" { format!(",{OPUS_LAYOUTS}") } else { String::new() };
        // Some filters are too long for a command line.
        let script = scratch.path.join("filter");
        std::fs::write(&script, format!("{filter}{layouts}"))?;
        args.extend(args!["-/filter:a", &script]);
    }
    if media.has_cover && media.video.is_none() && ["mp3", "m4a", "flac"].contains(&format) {
        args.extend(args!["-map", "0:v:0", "-c:v", "copy", "-disposition:v:0", "attached_pic"]);
    }
    if seconds != media.seconds {
        args.extend(media.without_chapters(ctx));
    }
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, seconds)?;
    Ok(Outcome::file(out.commit()?))
}

fn edit(ctx: &Ctx, media: &Media, label: &str, filter: &str, seconds: Option<f64>) -> Result<Outcome> {
    save(ctx, media, label, &same_format(ctx), 192, Some(filter), seconds)
}

fn convert(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    save(ctx, &media, "", ctx.values.str("format"), ctx.values.str("bitrate").parse().unwrap_or(192), None, media.seconds)
}

fn trim(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let deep = media.audio()?.deep;
    let part = Part::chosen(ctx, media.seconds)?;
    let format = same_format(ctx);
    let out = ctx.output(ctx.input(), "trimmed", &format)?;
    let mut args = part.args();
    args.extend(ctx.source(ctx.input()));
    args.extend(args!["-map", "0:a:0"]);
    args.extend(audio_args(&format, 192, deep));
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, part.length)?;
    Ok(Outcome::file(out.commit()?))
}

fn merge(ctx: &Ctx) -> Result<Outcome> {
    let (mut args, mut graph, mut joined, mut total, mut deep) = (Vec::new(), String::new(), String::new(), 0.0, false);
    for (i, path) in ctx.inputs.iter().enumerate() {
        let media = Media::read(ctx, path)?;
        total += media.seconds.unwrap_or(0.0);
        args.extend(ctx.source(path));
        deep |= media.audio()?.deep;
        graph += &format!("[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];");
        joined += &format!("[a{i}]");
    }
    graph += &format!("{joined}concat=n={}:v=0:a=1[a]", ctx.inputs.len());
    let format = ctx.values.str("format");
    let out = ctx.output(ctx.input(), "merged", format)?;
    args.extend(args!["-filter_complex", &graph, "-map", "[a]"]);
    let mut encoder = audio_args(format, 192, deep);
    // The graph above already makes stereo, and a second filter isn't allowed next to it.
    encoder.truncate(encoder.iter().position(|a| a == "-filter:a").unwrap_or(encoder.len()));
    args.extend(encoder);
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, Some(total))?;
    Ok(Outcome::file(out.commit()?))
}

fn clean_up(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let denoise = format!("highpass=f=80,afftdn=nr={}:nt=w:tn=1", ctx.values.str("strength"));
    even_out(ctx, &media, "cleaned", Some(&denoise), "-16")
}

fn normalize(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    even_out(ctx, &media, "normalized", None, ctx.values.str("target"))
}

/// Measures the loudness first and corrects it second. One pass would have to guess and would
/// pump the volume up and down.
fn even_out(ctx: &Ctx, media: &Media, label: &str, before: Option<&str>, target: &str) -> Result<Outcome> {
    let rate = media.audio()?.sample_rate.max(44_100);
    let before = before.map(|f| format!("{f},")).unwrap_or_default();
    let goal = format!("loudnorm=I={target}:TP=-1.5:LRA=11");
    ctx.step(0.0, 0.5);
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:a:0", "-af", &format!("{before}{goal}:print_format=json"), "-f", "null", "NUL"]);
    let measured = ctx.ffmpeg(args, media.seconds)?;
    let json = measured.stderr.rfind('{').and_then(|from| {
        let to = measured.stderr.rfind('}')?;
        serde_json::from_str::<Value>(measured.stderr.get(from..=to)?).ok()
    });
    let json = json.or_fail("The loudness could not be measured.")?;
    let number = |key: &str| json[key].as_str().and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    let (Some(i), Some(tp), Some(lra), Some(thresh), Some(offset)) =
        (number("input_i"), number("input_tp"), number("input_lra"), number("input_thresh"), number("target_offset"))
    else {
        return Err(Error::new("This recording is silent or too short to measure."));
    };
    let filter = format!(
        "{before}{goal}:measured_I={i}:measured_TP={tp}:measured_LRA={lra}:measured_thresh={thresh}:offset={offset}:linear=true,aresample={rate}"
    );
    ctx.step(0.5, 1.0);
    edit(ctx, media, label, &filter, media.seconds)
}

fn change_volume(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let db = ctx.values.num("db");
    let limiter = if db > 0.0 { ",alimiter=limit=0.95:level=false" } else { "" };
    edit(ctx, &media, if db < 0.0 { "quieter" } else { "louder" }, &format!("volume={db}dB{limiter}"), media.seconds)
}

fn change_speed(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let speed = ctx.values.num("speed");
    edit(ctx, &media, &format!("{speed}x"), &tempo(speed), media.seconds.map(|s| s / speed))
}

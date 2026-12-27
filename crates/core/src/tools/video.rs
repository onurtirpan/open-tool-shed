use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::audio::{aac, audio_args};
use super::{commit_if_smaller, extension};
use crate::args;
use crate::ctx::Ctx;
use crate::engine::Engines;
use crate::media::{Media, Video, measure};
use crate::output::Pending;
use crate::process;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, number, time, toggle};
use crate::{Error, Result};

mod contact_sheet;
mod music;
mod split;
mod stabilize;
mod subtitles;
mod watermark;

pub const FILES: &[&str] = &["mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "vob"];

const fn tool(id: &'static str, name: &'static str, about: &'static str, fields: &'static [Field], run: fn(&Ctx) -> Result<Outcome>) -> Tool {
    Tool { id, name, about, category: Category::Video, input: Input::EachFile { extensions: FILES }, fields, run }
}

const START: Field = time("start", "Start", "0:00").help("Seconds, or minutes:seconds. Empty means the beginning.");
const END: Field = time("end", "End", "end of file").help("Empty means the end.");
const SHAPES: &[(&str, &str)] =
    &[("1:1", "Square 1:1"), ("9:16", "Vertical 9:16"), ("16:9", "Widescreen 16:9"), ("4:5", "Portrait 4:5"), ("custom", "Exact area")];

pub const TOOLS: &[Tool] = &[
    tool(
        "compress-video",
        "Compress video",
        "Make a video much smaller. It still plays everywhere.",
        &[
            choice("mode", "Goal", "quality", &[("quality", "Keep it looking good"), ("size", "Fit under a size")]),
            choice("quality", "Quality", "28", &[("23", "High"), ("28", "Balanced"), ("33", "Smallest file")]).when("mode", &["quality"]),
            choice("height", "Largest resolution", "0", &[("0", "Keep original"), ("1080", "1080p"), ("720", "720p"), ("480", "480p")])
                .when("mode", &["quality"]),
            choice("engine", "Engine", "cpu", &[("cpu", "Best compression (processor)"), ("gpu", "Fast (graphics card)")])
                .when("mode", &["quality"])
                .help("A graphics card is much faster, but the file gets a bit larger."),
            number("megabytes", "Largest size", 10.0, [1.0, 10_000.0, 1.0], "MB").when("mode", &["size"]),
        ],
        compress,
    ),
    tool(
        "convert-video",
        "Convert video",
        "Change a video to MP4, MOV, MKV, WebM or AVI.",
        &[choice("format", "Format", "mp4", &[("mp4", "MP4"), ("mov", "MOV"), ("mkv", "MKV"), ("webm", "WebM"), ("avi", "AVI")])
            .help("When the contents already fit the new format, nothing is re-encoded and no quality is lost.")],
        convert,
    ),
    tool(
        "trim-video",
        "Trim video",
        "Keep only the part between two times.",
        &[START, END, toggle("fast", "Cut without re-encoding", false).help("Much faster and lossless, but the start can be a few seconds early.")],
        trim,
    ),
    tool(
        "resize-video",
        "Resize video",
        "Change the resolution and keep the proportions.",
        &[
            choice(
                "height",
                "Resolution",
                "720",
                &[("2160", "4K"), ("1440", "1440p"), ("1080", "1080p"), ("720", "720p"), ("480", "480p"), ("360", "360p"), ("custom", "Exact width")],
            ),
            number("width", "Width", 1280.0, [16.0, 7680.0, 2.0], "px").when("height", &["custom"]),
        ],
        resize,
    ),
    tool(
        "crop-video",
        "Crop video",
        "Cut the picture to a square, vertical, widescreen or exact area.",
        &[
            choice("shape", "Shape", "1:1", SHAPES).help("Shapes are cut from the center."),
            number("x", "Left", 0.0, [0.0, 16_000.0, 1.0], "px").when("shape", &["custom"]),
            number("y", "Top", 0.0, [0.0, 16_000.0, 1.0], "px").when("shape", &["custom"]),
            number("w", "Width", 640.0, [16.0, 16_000.0, 1.0], "px").when("shape", &["custom"]),
            number("h", "Height", 360.0, [16.0, 16_000.0, 1.0], "px").when("shape", &["custom"]),
        ],
        crop,
    ),
    Tool {
        id: "merge-videos",
        name: "Merge videos",
        about: "Join clips into one video, in the order you choose.",
        category: Category::Video,
        input: Input::AllFiles { extensions: FILES, min: 2 },
        fields: &[],
        run: merge,
    },
    tool(
        "rotate-video",
        "Rotate video",
        "Turn or mirror a video.",
        &[choice(
            "turn",
            "Turn",
            "right",
            &[
                ("right", "Quarter turn right"),
                ("left", "Quarter turn left"),
                ("half", "Upside down"),
                ("mirror", "Mirror left to right"),
                ("flip", "Flip top to bottom"),
            ],
        )],
        rotate,
    ),
    tool("mute-video", "Mute video", "Remove the sound. The picture stays untouched.", &[], mute),
    tool("reverse-video", "Reverse video", "Play a video backwards, sound included.", &[], reverse),
    tool(
        "change-video-speed",
        "Change video speed",
        "Slow a video down or speed it up. Voices keep their pitch.",
        &[number("speed", "Speed", 2.0, [0.25, 8.0, 0.25], "×").help("Below 1 is slower, above 1 is faster.")],
        change_speed,
    ),
    tool(
        "video-to-gif",
        "Video to GIF",
        "Turn a clip into an animated GIF.",
        &[
            START,
            END,
            number("width", "Width", 480.0, [32.0, 1920.0, 1.0], "px"),
            number("fps", "Frames per second", 12.0, [1.0, 50.0, 1.0], "").help("Fewer frames make a smaller file."),
        ],
        to_gif,
    ),
    tool(
        "extract-audio",
        "Extract audio",
        "Save the sound of a video as an audio file.",
        &[choice("format", "Format", "mp3", super::audio::FORMATS)],
        extract_audio,
    ),
    tool(
        "extract-frames",
        "Extract frames",
        "Save pictures from a video.",
        &[
            choice("mode", "Save", "interval", &[("interval", "One picture every few seconds"), ("all", "Every single frame")]),
            number("seconds", "Seconds between pictures", 1.0, [0.04, 3600.0, 0.5], "s").when("mode", &["interval"]),
            choice("format", "Format", "jpg", &[("jpg", "JPG"), ("png", "PNG, lossless")]),
        ],
        extract_frames,
    ),
    subtitles::TOOL,
    music::TOOL,
    watermark::TOOL,
    stabilize::TOOL,
    contact_sheet::TOOL,
    split::TOOL,
    super::audio::silence::VIDEO,
    tool("media-info", "Media info", "See the resolution, codecs, length and other details of a video.", &[], media_info),
];

/// Turns any video into plain modern video first: whole frames, square pixels, normal colors.
fn plain(video: &Video) -> Vec<String> {
    let mut chain = Vec::new();
    if video.interlaced {
        chain.push("bwdif=mode=send_frame:deint=interlaced".into());
    }
    if !video.square_pixels {
        chain.push("scale=trunc(iw*sar/2)*2:ih,setsar=1".into());
    }
    // iPhone and other HDR recordings look gray when they are simply saved as normal video.
    if let Some(curve) = &video.hdr {
        chain.push(format!(
            "setparams=color_primaries=bt2020:colorspace=bt2020nc:color_trc={curve},zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv"
        ));
    }
    chain
}

/// The complete picture filter for H.264, which needs even sizes.
pub fn filters(video: &Video, extra: &[String]) -> String {
    let mut chain = plain(video);
    chain.extend_from_slice(extra);
    chain.push(EVEN.into());
    chain.join(",")
}

const EVEN: &str = "scale=trunc(iw/2)*2:trunc(ih/2)*2,format=yuv420p";

pub fn h264(crf: &str) -> Vec<OsString> {
    args!["-c:v", "libx264", "-preset", "fast", "-crf", crf, "-movflags", "+faststart"]
}

/// Copies sound that MP4 players understand and converts everything else.
fn mp4_sound(media: &Media) -> Vec<OsString> {
    if all_in(&media.sound_codecs, &["aac", "mp3"]) { args!["-c:a", "copy"] } else { aac(160) }
}

fn all_in(codecs: &[String], allowed: &[&str]) -> bool {
    codecs.iter().all(|codec| allowed.contains(&codec.as_str()))
}

/// Picture and sound, without subtitles or data tracks.
fn main_streams(ctx: &Ctx, media: &Media) -> Vec<OsString> {
    if media.has_subtitles {
        ctx.note("Subtitles are not kept.");
    }
    args!["-map", "0:V:0", "-map", "0:a?"]
}

/// Re-encodes the whole picture through `picture` filters and leaves the sound alone.
fn edit_picture(ctx: &Ctx, label: &str, picture: &[String]) -> Result<Outcome> {
    edit_picture_in(ctx, &ctx.engines.dir, label, picture)
}

/// The same for filters that read files, which lie in `dir` under a plain name. Real paths can
/// have characters in them that mean something else in a filter.
fn edit_picture_in(ctx: &Ctx, dir: &Path, label: &str, picture: &[String]) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let out = ctx.output(ctx.input(), label, "mp4")?;
    let mut args = ctx.source(ctx.input());
    args.extend(main_streams(ctx, &media));
    args.extend(args!["-vf", &filters(media.video()?, picture)]);
    args.extend(h264("20"));
    args.extend(mp4_sound(&media));
    args.push(out.path.clone().into());
    let finished = ctx.ffmpeg_in(dir, args, media.seconds)?;
    ctx.check_length(finished.seconds, media.seconds);
    Ok(Outcome::file(out.commit()?))
}

/// Shrinks so that the short side is at most `limit`, like "1080p" for both wide and tall videos.
fn short_side(video: &Video, limit: u32) -> Option<String> {
    let short = video.width.min(video.height);
    (limit > 0 && short > limit).then(|| scale_short_side(video, limit))
}

fn scale_short_side(video: &Video, size: u32) -> String {
    if video.width >= video.height { format!("scale=-2:{size}:flags=lanczos") } else { format!("scale={size}:-2:flags=lanczos") }
}

fn compress(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    if ctx.values.str("mode") == "size" {
        return compress_to_size(ctx, &media);
    }
    let video = media.video()?;
    let smaller: Vec<String> = short_side(video, ctx.values.str("height").parse().unwrap_or(0)).into_iter().collect();
    let out = ctx.output(ctx.input(), "compressed", "mp4")?;
    let encode = |encoder: Vec<OsString>| {
        let mut args = ctx.source(ctx.input());
        args.extend(main_streams(ctx, &media));
        args.extend(args!["-vf", &filters(video, &smaller)]);
        args.extend(encoder);
        args.extend(aac(128));
        args.push(out.path.clone().into());
        ctx.ffmpeg(args, media.seconds)
    };
    let quality = ctx.values.str("quality");
    let wants_card = ctx.values.str("engine") == "gpu";
    if !wants_card || !graphics_cards(quality).into_iter().any(|card| encode(card).is_ok()) {
        if wants_card {
            ctx.note("No graphics card in this PC could compress this video, so the processor did it.");
        }
        encode(h264(quality))?;
    }
    commit_if_smaller(out, ctx.input())
}

/// Encodes a few black frames, which only works with a suitable card and driver.
pub fn a_graphics_card_works(engines: &Engines) -> bool {
    graphics_cards("28").into_iter().any(|card| {
        let Ok(mut command) = engines.command("ffmpeg.exe") else { return false };
        command.args(["-v", "quiet", "-nostdin", "-f", "lavfi", "-i", "color=black:s=640x360:d=0.1"]).args(card).args(["-f", "null", "NUL"]);
        process::run(&mut command, None, |_| {}).is_ok_and(|finished| finished.code == 0)
    })
}

/// H.264 on NVIDIA, Intel and AMD graphics cards. Their quality numbers mean something else than
/// those of x264. The offsets give about the same picture, measured with VMAF for NVIDIA and Intel.
fn graphics_cards(crf: &str) -> [Vec<OsString>; 3] {
    let quality = |offset: u32| (crf.parse().unwrap_or(28) + offset).to_string();
    let (nvidia, others) = (quality(8), quality(3));
    [
        args!["-c:v", "h264_nvenc", "-preset", "p6", "-rc", "vbr", "-cq", &nvidia, "-b:v", "0", "-movflags", "+faststart"],
        args!["-c:v", "h264_qsv", "-preset", "slow", "-global_quality", &others, "-movflags", "+faststart"],
        args!["-c:v", "h264_amf", "-rc", "cqp", "-qp_i", &others, "-qp_p", &others, "-qp_b", &others, "-movflags", "+faststart"],
    ]
}

fn compress_to_size(ctx: &Ctx, media: &Media) -> Result<Outcome> {
    let video = media.video()?;
    let seconds = media.seconds()?;
    let limit = ctx.values.num("megabytes") * 1e6;
    if std::fs::metadata(ctx.input())?.len() as f64 <= limit {
        return Ok(Outcome::note("This video already fits. Nothing was saved."));
    }
    let sound = if media.audio.is_some() { 96.0 } else { 0.0 };
    // The container and rate control need some room.
    let mut picture = limit * 8.0 / 1000.0 / seconds * 0.95 - sound;
    let scratch = ctx.scratch()?;
    // Rate control is close but not exact, so aim lower if the first result is too big.
    for from in [0.0, 0.5] {
        if picture < 60.0 {
            return Err(Error::new("This video is too long for that size. Allow a larger size or trim it first."));
        }
        let height = match picture as u32 {
            0..400 => 360,
            400..900 => 480,
            900..2500 => 720,
            2500..8000 => 1080,
            _ => 0,
        };
        let smaller: Vec<String> = short_side(video, height).into_iter().collect();
        let out = ctx.output(ctx.input(), "compressed", "mp4")?;
        let common = || {
            let mut args = ctx.source(ctx.input());
            args.extend(args!["-map", "0:V:0", "-map", "0:a:0?"]);
            args.extend(args!["-vf", &filters(video, &smaller), "-c:v", "libx264", "-preset", "fast", "-b:v", &format!("{picture:.0}k")]);
            args.extend(args!["-passlogfile", "pass", "-pass"]);
            args
        };
        let mut first = common();
        first.extend(args!["1", "-an", "-f", "null", "NUL"]);
        let mut second = common();
        second.extend(args!["2"]);
        second.extend(aac(96));
        second.extend(args!["-movflags", "+faststart", &out.path]);
        ctx.step(from, from + 0.2);
        let read = ctx.ffmpeg_in(&scratch.path, first, media.seconds)?;
        ctx.check_length(read.seconds, media.seconds);
        ctx.step(from + 0.2, from + 0.5);
        ctx.ffmpeg_in(&scratch.path, second, media.seconds)?;
        if out.size() as f64 <= limit {
            return commit_if_smaller(out, ctx.input());
        }
        let actual = out.size() as f64;
        picture = (picture + sound) * limit / actual * 0.95 - sound;
    }
    Err(Error::new("This video could not be made that small. Allow a larger size or trim it first."))
}

fn convert(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let format = ctx.values.str("format");
    let picture = std::slice::from_ref(&video.codec);
    let copy_picture = match format {
        "mkv" => true,
        "mp4" => all_in(picture, &["h264", "hevc", "av1"]),
        "mov" => all_in(picture, &["h264", "hevc", "prores"]),
        "webm" => all_in(picture, &["vp8", "vp9", "av1"]),
        _ => false,
    };
    let copy_sound = match format {
        "mkv" => true,
        "mp4" | "mov" => all_in(&media.sound_codecs, &["aac", "mp3", "alac"]),
        "webm" => all_in(&media.sound_codecs, &["opus", "vorbis"]),
        _ => all_in(&media.sound_codecs, &["mp3"]),
    };
    let subtitles = media.has_subtitles && format == "mkv";
    let first = convert_with(ctx, &media, format, copy_picture, copy_sound, subtitles);
    let outcome = match first {
        // Some old formats can't be moved to a new container as they are. Re-encoding always works.
        Err(_) if copy_picture || copy_sound || subtitles => convert_with(ctx, &media, format, false, false, false)?,
        result => result?,
    };
    if media.has_subtitles && format != "mkv" {
        ctx.note("Subtitles are only kept in MKV files.");
    }
    Ok(outcome)
}

fn convert_with(ctx: &Ctx, media: &Media, format: &str, copy_picture: bool, copy_sound: bool, subtitles: bool) -> Result<Outcome> {
    let video = media.video()?;
    let out = ctx.output(ctx.input(), "", format)?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:V:0", "-map", "0:a?"]);
    if copy_picture {
        args.extend(args!["-c:v", "copy"]);
        if video.codec == "hevc" && format != "mkv" {
            // Apple players only accept HEVC with this tag.
            args.extend(args!["-tag:v", "hvc1"]);
        }
    } else {
        args.extend(args!["-vf", &filters(video, &[])]);
        args.extend(match format {
            // FFmpeg for ARM is built without the VP9 encoder. AV1 is the other format WebM allows.
            "webm" if cfg!(target_arch = "aarch64") => args!["-c:v", "libsvtav1", "-crf", "35", "-preset", "8"],
            "webm" => args!["-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-row-mt", "1", "-cpu-used", "4"],
            "avi" => args!["-c:v", "mpeg4", "-q:v", "3"],
            _ => h264("20"),
        });
    }
    args.extend(match (copy_sound, format) {
        (true, _) => args!["-c:a", "copy"],
        (false, "webm") => audio_args("opus", 128, false),
        (false, "avi") => args!["-c:a", "libmp3lame", "-b:a", "192k"],
        (false, _) => aac(192),
    });
    if subtitles {
        // Text subtitles of MP4 files need converting, all others can stay as they are.
        let from_mp4 = ["mp4", "m4v", "mov"].contains(&extension(ctx.input()).as_str());
        args.extend(args!["-map", "0:s?", "-c:s", if from_mp4 { "srt" } else { "copy" }]);
    }
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, media.seconds)?;
    Ok(Outcome::file(out.commit()?))
}

/// The chosen part of a file.
pub struct Part {
    pub start: f64,
    /// Only set if the user chose an end. The stored length of a file can be wrong.
    end: Option<f64>,
    pub length: Option<f64>,
}

impl Part {
    pub fn chosen(ctx: &Ctx, total: Option<f64>) -> Result<Self> {
        let start = ctx.values.seconds("start").unwrap_or(0.0);
        let end = ctx.values.seconds("end");
        if total.is_some_and(|total| start >= total) {
            return Err(Error::new("The start is after the end of the file."));
        }
        if end.is_some_and(|end| end <= start) {
            return Err(Error::new("The end has to be after the start."));
        }
        let real_end = match (end, total) {
            (Some(end), Some(total)) => Some(end.min(total)),
            (end, total) => end.or(total),
        };
        Ok(Self { start, end, length: real_end.map(|end| end - start) })
    }

    /// Input options that read only this part.
    pub fn args(&self) -> Vec<OsString> {
        let mut args = args!["-ss", &self.start.to_string()];
        if let Some(end) = self.end {
            args.extend(args!["-t", &(end - self.start).to_string()]);
        }
        args
    }
}

/// A version of the input in which any time can be found exactly. Camera files (MTS, TS) have no
/// index, so they are repacked first, without re-encoding.
struct Seekable {
    path: PathBuf,
    _scratch: Option<Pending>,
}

impl Seekable {
    fn new(ctx: &Ctx, media: &Media) -> Result<Self> {
        if media.is_transport_stream {
            let scratch = ctx.scratch()?;
            let path = scratch.path.join("repacked.mkv");
            let mut args = ctx.source(ctx.input());
            args.extend(args!["-map", "0:V:0", "-map", "0:a?", "-c", "copy", &path]);
            ctx.step(0.0, 0.1);
            let repacked = ctx.ffmpeg_in(&scratch.path, args, media.seconds);
            ctx.step(0.1, 1.0);
            if repacked.is_ok() {
                return Ok(Self { path, _scratch: Some(scratch) });
            }
        }
        Ok(Self { path: ctx.input().into(), _scratch: None })
    }
}

fn trim(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let part = Part::chosen(ctx, media.seconds)?;
    let fast = ctx.values.on("fast");
    let input = Seekable::new(ctx, &media)?;
    let mut args = part.args();
    args.extend(ctx.source(&input.path));
    let format = if fast { extension(ctx.input()) } else { "mp4".into() };
    let out = ctx.output(ctx.input(), "trimmed", &format)?;
    args.extend(main_streams(ctx, &media));
    if fast {
        args.extend(args!["-c", "copy", "-avoid_negative_ts", "make_zero"]);
    } else {
        args.extend(args!["-vf", &filters(media.video()?, &[])]);
        args.extend(h264("20"));
        args.extend(aac(192));
    }
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, part.length)?;
    Ok(Outcome::file(out.commit()?))
}

fn resize(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let scale = match ctx.values.str("height").parse() {
        Ok(size) => scale_short_side(media.video()?, size),
        Err(_) => format!("scale={}:-2:flags=lanczos", ctx.values.int("width") / 2 * 2),
    };
    edit_picture(ctx, "resized", &[scale])
}

fn crop(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let v = &ctx.values;
    let area = match v.str("shape").split_once(':') {
        Some((a, b)) => format!("crop='min(iw,ih*{a}/{b})':'min(ih,iw*{b}/{a})'"),
        None => {
            let (x, y, w, h) = (v.int("x"), v.int("y"), v.int("w"), v.int("h"));
            if x + w > video.width || y + h > video.height {
                return Err(Error::new(format!("That area is outside the picture, which is {} × {} px.", video.width, video.height)));
            }
            format!("crop={w}:{h}:{x}:{y}:exact=1")
        }
    };
    edit_picture(ctx, "cropped", &[area])
}

fn rotate(ctx: &Ctx) -> Result<Outcome> {
    let turn = match ctx.values.str("turn") {
        "right" => "transpose=clock",
        "left" => "transpose=cclock",
        "half" => "hflip,vflip",
        "mirror" => "hflip",
        _ => "vflip",
    };
    edit_picture(ctx, "rotated", &[turn.into()])
}

fn merge(ctx: &Ctx) -> Result<Outcome> {
    let clips = ctx.inputs.iter().map(|path| Media::read(ctx, path)).collect::<Result<Vec<_>>>()?;
    let first = clips[0].video()?;
    let (w, h, fps) = (first.width / 2 * 2, first.height / 2 * 2, first.fps.min(60.0));
    let mut args = Vec::new();
    let mut graph = String::new();
    let mut total = 0.0;
    for (i, (path, clip)) in ctx.inputs.iter().zip(&clips).enumerate() {
        args.extend(ctx.source(path));
        let seconds = clip.seconds()?;
        total += seconds;
        let mut chain = plain(clip.video()?);
        chain.push(format!(
            "scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps},format=yuv420p"
        ));
        graph += &format!("[{i}:V:0]{}[v{i}];", chain.join(","));
        graph += &match clip.audio {
            Some(_) => format!("[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"),
            None => format!("anullsrc=r=48000:cl=stereo,atrim=0:{seconds}[a{i}];"),
        };
    }
    for i in 0..clips.len() {
        graph += &format!("[v{i}][a{i}]");
    }
    graph += &format!("concat=n={}:v=1:a=1[v][a]", clips.len());
    let out = ctx.output(ctx.input(), "merged", "mp4")?;
    args.extend(args!["-filter_complex", &graph, "-map", "[v]", "-map", "[a]"]);
    args.extend(h264("20"));
    args.extend(aac(192));
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, Some(total))?;
    Ok(Outcome::file(out.commit()?))
}

fn mute(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    media.video()?;
    if media.audio.is_none() {
        return Ok(Outcome::note("This video has no sound. Nothing was saved."));
    }
    let out = ctx.output(ctx.input(), "muted", &extension(ctx.input()))?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:V", "-map", "0:s?", "-c", "copy", &out.path]);
    ctx.ffmpeg(args, media.seconds)?;
    Ok(Outcome::file(out.commit()?))
}

/// Reversing needs every frame in memory at once. Working in short pieces, last one first, keeps
/// that under about 1 GB for videos of any length.
fn reverse(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let probed = media.seconds()?;
    let total = measure(ctx, ctx.input())?.unwrap_or(probed);
    ctx.check_length(Some(total), Some(probed));
    if media.sound_codecs.len() > 1 {
        ctx.note("Only the first sound track is kept.");
    }
    if media.has_subtitles {
        ctx.note("Subtitles are not kept.");
    }
    let input = Seekable::new(ctx, &media)?;
    let fps = video.fps;
    let bytes_per_second = f64::from(video.width) * f64::from(video.height) * 1.5 * fps;
    let piece = (1e9 / bytes_per_second).clamp(1.0, 30.0);
    let count = (total / piece).ceil().max(1.0) as usize;
    let scratch = ctx.scratch()?;
    let mut list = String::new();
    for n in 0..count {
        let start = piece * (count - 1 - n) as f64;
        let length = piece.min(total - start);
        let name = format!("{n}.mkv");
        let mut args = args!["-ss", &start.to_string(), "-t", &length.to_string()];
        args.extend(ctx.source(&input.path));
        args.extend(args!["-map", "0:V:0", "-map", "0:a:0?"]);
        args.extend(args!["-vf", &filters(video, &[format!("fps={fps}"), "reverse".into()])]);
        // Every piece of sound has to be exactly as long as its picture, or they drift apart.
        args.extend(args!["-af", &format!("aresample=48000,apad,atrim=0:{length},areverse"), "-c:a", "pcm_s16le"]);
        args.extend(h264("20"));
        args.extend(args![&name]);
        ctx.step(0.1 + 0.85 * n as f64 / count as f64, 0.1 + 0.85 * (n + 1) as f64 / count as f64);
        ctx.ffmpeg_in(&scratch.path, args, Some(length))?;
        list += &format!("file {name}\n");
    }
    std::fs::write(scratch.path.join("list.txt"), list)?;
    let out = ctx.output(ctx.input(), "reversed", "mp4")?;
    let mut join = args!["-f", "concat", "-i", "list.txt", "-c:v", "copy"];
    join.extend(aac(192));
    join.extend(args!["-movflags", "+faststart", &out.path]);
    ctx.step(0.95, 1.0);
    ctx.ffmpeg_in(&scratch.path, join, Some(total))?;
    Ok(Outcome::file(out.commit()?))
}

fn change_speed(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let speed = ctx.values.num("speed");
    let out = ctx.output(ctx.input(), &format!("{speed}x"), "mp4")?;
    let mut args = ctx.source(ctx.input());
    args.extend(main_streams(ctx, &media));
    args.extend(args!["-vf", &filters(video, &[format!("setpts=PTS/{speed},fps={}", video.fps.min(60.0))])]);
    args.extend(args!["-af", &tempo(speed)]);
    args.extend(h264("20"));
    args.extend(aac(192));
    args.extend(media.without_chapters(ctx));
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, media.seconds.map(|s| s / speed))?;
    Ok(Outcome::file(out.commit()?))
}

/// FFmpeg's speed filter can't go below half speed in one step.
pub fn tempo(speed: f64) -> String {
    if speed < 0.5 { format!("atempo=0.5,atempo={}", speed / 0.5) } else { format!("atempo={speed}") }
}

fn to_gif(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let part = Part::chosen(ctx, media.seconds)?;
    let input = Seekable::new(ctx, &media)?;
    let (width, fps) = (ctx.values.int("width").min(video.width), ctx.values.num("fps"));
    let mut chain = plain(video);
    chain.push(format!("fps={fps},scale={width}:-1:flags=lanczos"));
    let graph = format!(
        "[0:V:0]{},split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle",
        chain.join(",")
    );
    let out = ctx.output(ctx.input(), "", "gif")?;
    let mut args = part.args();
    args.extend(ctx.source(&input.path));
    args.extend(args!["-filter_complex", &graph, "-loop", "0", &out.path]);
    ctx.ffmpeg(args, part.length)?;
    Ok(Outcome::file(out.commit()?))
}

fn extract_audio(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let sound = media.audio()?;
    let format = ctx.values.str("format");
    let out = ctx.output(ctx.input(), "", format)?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-vn", "-map", "0:a:0"]);
    let same = matches!((format, sound.codec.as_str()), ("mp3", "mp3") | ("m4a", "aac") | ("opus", "opus") | ("flac", "flac") | ("ogg", "vorbis"));
    args.extend(if same { args!["-c:a", "copy"] } else { audio_args(format, 192, sound.deep) });
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, media.seconds)?;
    Ok(Outcome::file(out.commit()?))
}

fn extract_frames(ctx: &Ctx) -> Result<Outcome> {
    const LIMIT: f64 = 20_000.0;
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let every = ctx.values.num("seconds");
    let all = ctx.values.str("mode") == "all";
    let expected = media.seconds.unwrap_or(0.0) * if all { video.fps } else { 1.0 / every };
    if expected > LIMIT {
        return Err(Error::new(format!("That would make about {expected:.0} pictures. Trim the video or save fewer of them.")));
    }
    let format = ctx.values.str("format");
    let mut chain = plain(video);
    if !all {
        chain.push(format!("select='isnan(prev_selected_t)+gte(t-prev_selected_t,{every}-0.001)'"));
    }
    if format == "jpg" {
        // JPG always uses these color rules, HD video doesn't.
        chain.push("scale=out_color_matrix=bt601:out_range=pc,format=yuv444p".into());
    } else {
        chain.push("format=rgb24".into());
    }
    let folder = ctx.output_folder(ctx.input(), "frames")?;
    // "%" starts a number in this kind of file name, so any others are doubled.
    let names = format!(r"{}\%06d.{format}", folder.path.to_string_lossy().replace('%', "%%"));
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:V:0", "-vf", &chain.join(","), "-fps_mode", "passthrough", "-strict", "unofficial", "-q:v", "2", &names]);
    ctx.ffmpeg_in(&ctx.engines.dir, args, media.seconds)?;
    let count = std::fs::read_dir(&folder.path)?.count();
    if count == 0 {
        return Err(Error::new("No pictures could be read from this video."));
    }
    Ok(Outcome::file(folder.commit()?).with_note(format!("{count} pictures")))
}

fn media_info(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let mut lines = vec![format!("File: {}", ctx.input().file_name().unwrap_or_default().to_string_lossy())];
    let mut add = |name: &str, value: Option<String>| {
        if let Some(value) = value {
            lines.push(format!("{name}: {value}"));
        }
    };
    let format = &media.raw["format"];
    add("Size", Some(super::size_text(std::fs::metadata(ctx.input())?.len())));
    add("Container", format["format_long_name"].as_str().map(Into::into));
    add("Length", media.seconds.map(clock));
    add("Bitrate", format["bit_rate"].as_str().and_then(|b| b.parse::<f64>().ok()).map(|b| format!("{:.0} kbps", b / 1000.0)));
    for stream in media.raw["streams"].as_array().into_iter().flatten() {
        let codec = stream["codec_long_name"].as_str().or(stream["codec_name"].as_str()).unwrap_or("unknown");
        let details = match stream["codec_type"].as_str() {
            Some("video") => {
                let fps = stream["avg_frame_rate"].as_str().unwrap_or_default();
                format!("{} × {} px, {codec}, {fps} fps, {}", stream["width"], stream["height"], stream["pix_fmt"].as_str().unwrap_or("?"))
            }
            Some("audio") => format!("{codec}, {} Hz, {} channels", stream["sample_rate"].as_str().unwrap_or("?"), stream["channels"]),
            _ => codec.to_string(),
        };
        let language = stream["tags"]["language"].as_str().filter(|l| *l != "und").map(|l| format!(" ({l})")).unwrap_or_default();
        add(&format!("{}{language}", capitalized(stream["codec_type"].as_str().unwrap_or("other"))), Some(details));
    }
    if media.video.as_ref().is_some_and(|v| v.hdr.is_some()) {
        add("HDR", Some("yes".into()));
    }
    for (key, value) in format["tags"].as_object().into_iter().flatten() {
        add(&capitalized(key), value.as_str().map(Into::into));
    }
    Ok(Outcome::text(lines.join("\n")))
}

fn capitalized(text: &str) -> String {
    let text = text.replace('_', " ");
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn clock(seconds: f64) -> String {
    let whole = seconds as u64;
    format!("{}:{:02}:{:05.2}", whole / 3600, whole / 60 % 60, seconds % 60.0)
}

//! What is inside a video or audio file, read with ffprobe.

use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::ctx::{Ctx, SAFE_INPUT};
use crate::error::OrFail;
use crate::{Error, Result, args, process};

#[derive(Debug, Clone)]
pub struct Media {
    pub seconds: Option<f64>,
    pub video: Option<Video>,
    pub audio: Option<Audio>,
    pub has_cover: bool,
    pub has_subtitles: bool,
    /// The codec of every sound track.
    pub sound_codecs: Vec<String>,
    pub has_chapters: bool,
    /// MPEG transport streams have no index, so jumping to a time in them is not exact.
    pub is_transport_stream: bool,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct Video {
    pub codec: String,
    /// As shown on screen, after rotation.
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// The HDR curve, if this is HDR: "smpte2084" or "arib-std-b67".
    pub hdr: Option<String>,
    pub interlaced: bool,
    /// DVDs and some cameras store pixels that are not square.
    pub square_pixels: bool,
}

#[derive(Debug, Clone)]
pub struct Audio {
    pub codec: String,
    pub sample_rate: u32,
    /// More than the 16 bits of a CD.
    pub deep: bool,
}

impl Media {
    pub fn read(ctx: &Ctx, path: &Path) -> Result<Self> {
        let mut json = String::new();
        let mut command = ctx.engines.command("ffprobe.exe")?;
        command
            .args(["-v", "warning", "-print_format", "json", "-show_format", "-show_streams", "-show_chapters"])
            .args(SAFE_INPUT)
            .arg("-i")
            .arg(path);
        let finished = process::run(&mut command, None, |line| {
            json.push_str(line);
            json.push('\n');
        })?;
        if finished.code != 0 {
            return Err(Error::new("This file is damaged, incomplete or not a real media file.").detail(finished.stderr));
        }
        let raw: Value = serde_json::from_str(&json).or_fail("This file could not be read.")?;
        let mut media = Self::parse(raw);
        if let (Some(shortest), Some(seconds)) = (shortest_track(&media.raw), media.seconds) {
            ctx.sure_share.set(ctx.sure_share.get().min(shortest / seconds));
        }
        // Without a stored length, FFmpeg guesses from the bitrate and can be far off.
        let guessed = media.seconds.is_none() || finished.stderr.contains("Estimating duration from bitrate");
        if guessed && (media.video.is_some() || media.audio.is_some()) {
            media.seconds = measure(ctx, path)?.or(media.seconds);
        }
        Ok(media)
    }

    fn parse(raw: Value) -> Self {
        let streams = raw["streams"].as_array().cloned().unwrap_or_default();
        let of_type = |kind: &str| streams.iter().filter(|s| s["codec_type"] == kind).cloned().collect::<Vec<_>>();
        let (covers, videos): (Vec<_>, Vec<_>) = of_type("video").into_iter().partition(|s| s["disposition"]["attached_pic"] == 1);
        let seconds = std::iter::once(&raw["format"]).chain(&streams).find_map(|s| s["duration"].as_str()?.parse::<f64>().ok()).filter(|s| *s > 0.0);
        // Matroska counts the empty time before the first picture as part of the length.
        let start = raw["format"]["start_time"].as_str().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0).unwrap_or(0.0);
        let is_matroska = raw["format"]["format_name"].as_str().is_some_and(|name| name.contains("matroska"));
        let seconds = seconds.map(|s| if is_matroska && s > start { s - start } else { s });
        Self {
            seconds,
            video: videos.first().map(parse_video),
            audio: of_type("audio").first().map(parse_audio),
            has_cover: !covers.is_empty(),
            has_subtitles: !of_type("subtitle").is_empty(),
            sound_codecs: of_type("audio").iter().map(|s| string(&s["codec_name"])).collect(),
            has_chapters: raw["chapters"].as_array().is_some_and(|chapters| !chapters.is_empty()),
            is_transport_stream: raw["format"]["format_name"] == "mpegts",
            raw,
        }
    }

    /// For results with another length, where chapters would point to the wrong places.
    pub fn without_chapters(&self, ctx: &Ctx) -> Vec<OsString> {
        if self.has_chapters {
            ctx.note("Chapters are not kept, because the times have changed.");
        }
        args!["-map_chapters", "-1"]
    }

    pub fn video(&self) -> Result<&Video> {
        self.video.as_ref().or_fail("This file has no video in it.")
    }

    pub fn audio(&self) -> Result<&Audio> {
        self.audio.as_ref().or_fail("This file has no sound in it.")
    }

    pub fn seconds(&self) -> Result<f64> {
        self.seconds.or_fail("The length of this file could not be determined.")
    }
}

/// Sound and picture don't have to be equally long. Returns the length that all tracks reach.
fn shortest_track(raw: &Value) -> Option<f64> {
    let tracks = raw["streams"]
        .as_array()?
        .iter()
        .filter(|s| matches!(s["codec_type"].as_str(), Some("video" | "audio")) && s["disposition"]["attached_pic"] != 1);
    tracks
        .filter_map(|s| {
            let stored = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
            // Matroska keeps it as text: "00:01:30.500000000".
            stored.or_else(|| crate::tool::parse_time(s["tags"]["DURATION"].as_str()?))
        })
        .reduce(f64::min)
}

fn parse_video(stream: &Value) -> Video {
    let size = |key: &str| stream[key].as_u64().unwrap_or(0) as u32;
    let rotation = stream["side_data_list"].as_array().and_then(|list| list.iter().find_map(|d| d["rotation"].as_i64())).unwrap_or(0);
    let (mut width, mut height) = (size("width"), size("height"));
    let pixel_shape = ratio(&stream["sample_aspect_ratio"], ':').unwrap_or(1.0);
    let square_pixels = (pixel_shape - 1.0).abs() < 0.001;
    if !square_pixels {
        width = (f64::from(width) * pixel_shape).round() as u32;
    }
    if rotation % 180 != 0 {
        std::mem::swap(&mut width, &mut height);
    }
    let interlaced = matches!(stream["field_order"].as_str(), Some("tt" | "bb" | "tb" | "bt"));
    let average = ratio(&stream["avg_frame_rate"], '/').filter(|fps| *fps < 1000.0);
    // Phones and screen recorders vary their frame rate. The real rate keeps fast parts smooth.
    // For interlaced video it counts half pictures, so it doesn't help there.
    let real = ratio(&stream["r_frame_rate"], '/').filter(|fps| *fps <= 240.0 && !interlaced);
    let fps = average.into_iter().chain(real).reduce(f64::max).unwrap_or(30.0);
    let hdr = stream["color_transfer"].as_str().filter(|t| matches!(*t, "smpte2084" | "arib-std-b67")).map(Into::into);
    Video { codec: string(&stream["codec_name"]), width, height, fps, hdr, interlaced, square_pixels }
}

fn parse_audio(stream: &Value) -> Audio {
    let sample_rate = stream["sample_rate"].as_str().and_then(|r| r.parse().ok()).unwrap_or(48_000);
    let codec = string(&stream["codec_name"]);
    let bits = stream["bits_per_raw_sample"].as_str().and_then(|b| b.parse::<u32>().ok()).unwrap_or(16);
    let deep = ["pcm_s24", "pcm_s32", "pcm_f32", "pcm_f64"].iter().any(|p| codec.starts_with(p))
        || (bits > 16 && ["flac", "alac"].contains(&codec.as_str()));
    Audio { codec, sample_rate, deep }
}

fn string(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

/// "30000/1001" to 29.97, "16:15" to 1.07.
fn ratio(value: &Value, sign: char) -> Option<f64> {
    let (a, b) = value.as_str()?.split_once(sign)?;
    let result = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
    (result.is_finite() && result > 0.0).then_some(result)
}

/// Reads through the file once to find its real length.
pub fn measure(ctx: &Ctx, path: &Path) -> Result<Option<f64>> {
    let mut command = ctx.engines.command("ffmpeg.exe")?;
    command.args(["-nostdin", "-nostats", "-progress", "pipe:1"]).args(ctx.source(path));
    command.args(args!["-map", "0:V?", "-map", "0:a?", "-c", "copy", "-f", "null", "-"]);
    let mut last = None;
    process::run(&mut command, None, |line| {
        if let Some(micros) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
            last = Some(micros / 1e6);
        }
    })?;
    Ok(last.filter(|s| *s > 0.0))
}

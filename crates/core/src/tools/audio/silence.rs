//! Cuts long pauses, out of recordings and out of videos.

use super::{aac, same_format, save};
use crate::args;
use crate::ctx::Ctx;
use crate::media::Media;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice};
use crate::tools::video;
use crate::{Error, Result};

const FIELDS: &[Field] = &[
    choice("pause", "Shorten pauses longer than", "1", &[("0.5", "Half a second"), ("1", "1 second"), ("2", "2 seconds")])
        .help("About a third of a second of each pause stays, so speech still sounds natural."),
    choice("quiet", "What counts as silence", "-40", &[("-50", "Only complete silence"), ("-40", "Normal"), ("-30", "Quiet background noise too")]),
];

pub const AUDIO: Tool = Tool {
    id: "cut-silence",
    name: "Cut silence",
    about: "Remove long pauses from a recording.",
    category: Category::Audio,
    input: Input::EachFile { extensions: super::FILES },
    fields: FIELDS,
    run: cut_audio,
};

pub const VIDEO: Tool = Tool {
    id: "cut-silence-video",
    name: "Cut silence from video",
    about: "Remove the parts of a video where nothing can be heard for a while.",
    category: Category::Video,
    input: Input::EachFile { extensions: video::FILES },
    fields: FIELDS,
    run: cut_video,
};

/// All cuts lie on this grid, in steps per second. Sound is cut in blocks of exactly this length.
const GRID: f64 = 50.0;

/// Sound without gaps that starts together with the picture.
const GAPLESS: &str = "aresample=async=1:first_pts=0";

/// The pauses to remove and the length of what is left.
struct Cuts {
    pauses: Vec<(f64, f64)>,
    left: f64,
}

fn cut_audio(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let rate = media.audio()?.sample_rate;
    let Some(cuts) = find(ctx, &media)? else { return Ok(nothing()) };
    // Almost every sample rate divides evenly into the grid.
    let rate = if rate.is_multiple_of(GRID as u32) { rate } else { 48_000 };
    save(ctx, &media, "shorter", &same_format(ctx), 192, Some(&cuts.sound(rate)), Some(cuts.left))
}

fn cut_video(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let picture = media.video()?;
    media.audio()?;
    let Some(cuts) = find(ctx, &media)? else { return Ok(nothing()) };
    let scratch = ctx.scratch()?;
    // Hundreds of cuts are too long for a command line.
    std::fs::write(scratch.path.join("picture"), video::filters(picture, &[cuts.picture(picture.fps.min(60.0))]))?;
    std::fs::write(scratch.path.join("sound"), cuts.sound(48_000))?;
    if media.sound_codecs.len() > 1 {
        ctx.note("Only the first sound track is kept.");
    }
    if media.has_subtitles {
        ctx.note("Subtitles are not kept.");
    }
    let out = ctx.output(ctx.input(), "shorter", "mp4")?;
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:V:0", "-map", "0:a:0", "-/filter:v", "picture", "-/filter:a", "sound"]);
    args.extend(video::h264("20"));
    args.extend(aac(192));
    args.extend(media.without_chapters(ctx));
    args.push(out.path.clone().into());
    let finished = ctx.ffmpeg_in(&scratch.path, args, Some(cuts.left))?;
    ctx.check_length(finished.seconds, Some(cuts.left));
    Ok(Outcome::file(out.commit()?))
}

fn nothing() -> Outcome {
    Outcome::note("There are no long pauses in this file. Nothing was saved.")
}

/// Listens to the whole file once.
fn find(ctx: &Ctx, media: &Media) -> Result<Option<Cuts>> {
    /// Stays before and after each cut, so that no word loses its beginning or end.
    const REST: f64 = 0.16;
    let scratch = ctx.scratch()?;
    let detect =
        format!("{GAPLESS},silencedetect=noise={}dB:duration={},ametadata=print:file=silence.txt", ctx.values.str("quiet"), ctx.values.str("pause"));
    ctx.step(0.0, 0.3);
    let mut args = ctx.source(ctx.input());
    args.extend(args!["-map", "0:a:0", "-af", &detect, "-f", "null", "NUL"]);
    let heard = ctx.ffmpeg_in(&scratch.path, args, media.seconds)?.seconds;
    if media.video.is_none() {
        // In a video, the sound may well be shorter than the picture.
        ctx.check_length(heard, media.seconds);
    }
    ctx.step(0.3, 1.0);
    let sound = heard.or(media.seconds).unwrap_or(0.0);

    let log = std::fs::read_to_string(scratch.path.join("silence.txt"))?;
    let times = |key: &str| log.lines().filter_map(|line| line.strip_prefix(key)?.parse::<f64>().ok()).collect::<Vec<_>>();
    let ends = times("lavfi.silence_end=").into_iter().chain([sound]);
    let silences: Vec<_> = times("lavfi.silence_start=").into_iter().zip(ends).collect();
    if silences.iter().map(|(from, to)| to - from).sum::<f64>() > sound - 0.1 {
        return Err(Error::new("This file is silent from start to end."));
    }
    let pauses: Vec<_> = silences
        .into_iter()
        .map(|(from, to)| (((from.max(0.0) + REST) * GRID).ceil() / GRID, ((to - REST) * GRID).floor() / GRID))
        .filter(|(from, to)| to > from)
        .collect();
    let removed: f64 = pauses.iter().map(|(from, to)| to - from).sum();
    // The picture can go on after the sound has ended.
    let whole = if media.video.is_some() { media.seconds.unwrap_or(sound).max(sound) } else { sound };
    Ok((!pauses.is_empty()).then_some(Cuts { pauses, left: whole - removed }))
}

impl Cuts {
    fn sound(&self, rate: u32) -> String {
        format!(
            "{GAPLESS},aresample={rate},asetnsamples={}:p=0,aselect='{}',asetpts=N/SR/TB",
            f64::from(rate) / GRID,
            // Half a step early, so that rounding never moves a cut to the next block.
            lookup("t", &self.keep(0.5 / GRID))
        )
    }

    /// Every remaining picture moves forward by exactly what was cut from the sound before it. That
    /// keeps both in sync, no matter how many cuts there are.
    fn picture(&self, fps: f64) -> String {
        let mut removed = 0.0;
        let mut shifts = vec![(0.0, 0.0)];
        for (from, to) in &self.pauses {
            removed += to - from;
            shifts.push((*to, removed));
        }
        format!("fps={fps},select='{}',setpts='PTS-({})/TB',fps={fps}", lookup("t", &self.keep(0.0)), lookup("T", &shifts))
    }

    /// 1 from where something stays, 0 from where it goes.
    fn keep(&self, early: f64) -> Vec<(f64, f64)> {
        let steps = self.pauses.iter().flat_map(|(from, to)| [(from - early, 0.0), (to - early, 1.0)]);
        [(0.0, 1.0)].into_iter().chain(steps).collect()
    }
}

/// An FFmpeg expression for a value that changes at certain times. It halves the list again and
/// again, because FFmpeg refuses long sums and would be slow with them.
fn lookup(time: &str, steps: &[(f64, f64)]) -> String {
    if let [(_, value)] = steps {
        return format!("{value:.2}");
    }
    let (before, after) = steps.split_at(steps.len() / 2);
    format!("if(lt({time},{:.3}),{},{})", after[0].0, lookup(time, before), lookup(time, after))
}

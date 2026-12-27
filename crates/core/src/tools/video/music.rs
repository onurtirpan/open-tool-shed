use super::{Tool, extension, filters, h264, tool};
use crate::Result;
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::media::{Media, measure};
use crate::tool::{Outcome, choice, file, number, toggle};
use crate::tools::audio::{self, aac};

pub const TOOL: Tool = tool(
    "add-music",
    "Add music",
    "Put music or a narration under a video, or replace its sound.",
    &[
        file("music", "Music or narration", audio::FILES).required(),
        choice("mode", "Original sound", "mix", &[("mix", "Keep it"), ("replace", "Replace it")]),
        number("volume", "Music volume", 30.0, [1.0, 200.0, 1.0], "%")
            .when("mode", &["mix"])
            .help("About 30 % for music behind voices, 100 % for a narration."),
        toggle("loop", "Repeat until the video ends", true).help("Switch this off for a narration."),
        toggle("fade", "Fade out at the end", true),
    ],
    add,
);

/// Sound that starts exactly with the picture, in a form that can be mixed.
const EVEN_SOUND: &str = "aresample=48000:async=1:first_pts=0,aformat=sample_fmts=fltp:channel_layouts=stereo";

fn add(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let probed = media.seconds()?;
    let music = ctx.values.path("music").or_fail("Choose a music file.")?;
    let track = Media::read(ctx, &music)?;
    track.audio()?;
    // Repeating nothing would never end.
    let track = track.seconds.filter(|seconds| *seconds > 0.05).or_fail("There is no sound in this music file.")?;
    // The music would hide that a damaged video ends early.
    let seconds = measure(ctx, ctx.input())?.unwrap_or(probed);
    ctx.check_length(Some(seconds), Some(probed));

    if track > seconds + 1.0 {
        ctx.note("The music is longer than the video, so its end was left out.");
    }

    let mix = ctx.values.str("mode") == "mix" && media.audio.is_some();
    let volume = if ctx.values.str("mode") == "mix" { ctx.values.num("volume") / 100.0 } else { 1.0 };
    let whole = format!("apad,atrim=0:{seconds}");
    let mut graph = format!("[1:a:0]{EVEN_SOUND},volume={volume},{whole}");
    if ctx.values.on("fade") {
        let fade = (seconds / 2.0).min(3.0);
        graph += &format!(",afade=t=out:st={}:d={fade}", seconds - fade);
    }
    if mix {
        graph += &format!("[m];[0:a:0]{EVEN_SOUND},{whole}[o];[o][m]amix=inputs=2:normalize=0");
    }
    // Two sounds together can get too loud. The limiter softens peaks instead of distorting them.
    graph += ",alimiter=limit=0.95:level=false[a]";

    // These containers take the new sound next to the untouched picture.
    let keep = ["mp4", "m4v", "mov", "mkv"].contains(&extension(ctx.input()).as_str());
    let out = ctx.output(ctx.input(), "music", &if keep { extension(ctx.input()) } else { "mp4".into() })?;
    let mut args = ctx.source(ctx.input());
    if ctx.values.on("loop") {
        args.extend(args!["-stream_loop", "-1"]);
    }
    args.extend(ctx.source(&music));
    args.extend(args!["-filter_complex", &graph, "-map", "0:V:0", "-map", "[a]"]);
    if keep {
        args.extend(args!["-map", "0:s?", "-c:s", "copy", "-c:v", "copy"]);
    } else {
        args.extend(args!["-vf", &filters(video, &[])]);
        args.extend(h264("20"));
        if media.has_subtitles {
            ctx.note("Subtitles are not kept.");
        }
    }
    if mix && media.sound_codecs.len() > 1 {
        ctx.note("Only the first sound track is kept.");
    }
    args.extend(aac(192));
    args.push(out.path.clone().into());
    ctx.ffmpeg(args, Some(seconds))?;
    Ok(Outcome::file(out.commit()?))
}

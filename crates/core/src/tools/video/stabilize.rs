use super::{EVEN, Tool, edit_picture_in, filters, tool};
use crate::Result;
use crate::args;
use crate::ctx::Ctx;
use crate::media::Media;
use crate::tool::{Outcome, choice};

pub const TOOL: Tool = tool(
    "stabilize-video",
    "Stabilize video",
    "Calm a shaky video. The edges are cropped a little.",
    &[choice("strength", "Strength", "medium", &[("light", "Light"), ("medium", "Medium"), ("strong", "Strong")])
        .help("Strong looks almost like a tripod, but crops more.")],
    stabilize,
);

/// Records all camera movement first. Only then is it known which of it is shaking.
fn stabilize(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    // Movement that takes longer than this many seconds is on purpose.
    let (shakiness, calm) = match ctx.values.str("strength") {
        "light" => (5, 0.3),
        "medium" => (8, 0.7),
        _ => (10, 1.5),
    };
    let smoothing = (video.fps * calm).round().max(1.0);
    let scratch = ctx.scratch()?;
    ctx.step(0.0, 0.4);
    let mut args = ctx.source(ctx.input());
    let detect = filters(video, &[EVEN.into(), format!("vidstabdetect=result=shaking:shakiness={shakiness}")]);
    args.extend(args!["-map", "0:V:0", "-vf", &detect, "-f", "null", "NUL"]);
    ctx.ffmpeg_in(&scratch.path, args, media.seconds)?;
    ctx.step(0.4, 1.0);
    // Moving the picture makes it a little soft, so it gets sharpened.
    let correct = format!("vidstabtransform=input=shaking:smoothing={smoothing},unsharp=5:5:0.8:3:3:0.4");
    edit_picture_in(ctx, &scratch.path, "stabilized", &[EVEN.into(), correct])
}

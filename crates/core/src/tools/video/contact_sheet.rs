use super::{Seekable, Tool, plain, tool};
use crate::args;
use crate::ctx::Ctx;
use crate::fonts::{self, WindowsFont};
use crate::media::Media;
use crate::tool::{Outcome, choice, number, toggle};
use crate::{Error, Result};

pub const TOOL: Tool = tool(
    "contact-sheet",
    "Contact sheet",
    "See a whole video in one picture, as a grid of frames.",
    &[
        number("columns", "Columns", 4.0, [1.0, 10.0, 1.0], ""),
        number("rows", "Rows", 5.0, [1.0, 20.0, 1.0], ""),
        toggle("times", "Show the time on each frame", true),
        choice("width", "Width of the sheet", "1920", &[("1280", "1280 px"), ("1920", "1920 px"), ("3840", "3840 px")]),
        choice("format", "Format", "jpg", &[("jpg", "JPG"), ("png", "PNG, lossless")]),
    ],
    contact_sheet,
);

const GAP: u32 = 8;

/// Jumps to each frame, which is much faster than reading a long video from start to end.
fn contact_sheet(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let input = Seekable::new(ctx, &media)?;
    // The sound can be longer than the picture.
    let shown = media.seconds()? * picture_share(&media);
    let (columns, rows) = (ctx.values.int("columns"), ctx.values.int("rows"));
    let width = (ctx.values.str("width").parse().unwrap_or(1920) - GAP * (columns + 1)) / columns;
    let scratch = ctx.scratch()?;
    std::fs::write(scratch.path.join("font"), WindowsFont::for_text(fonts::NORMAL, "0123456789:")?.data)?;

    let (mut count, mut holes) = (0_u32, 0);
    for n in 0..columns * rows {
        let at = shown * (f64::from(n) + 0.5) / f64::from(columns * rows);
        let mut chain = plain(video);
        chain.push(format!("scale={width}:-1:flags=lanczos,format=rgb24"));
        if ctx.values.on("times") {
            std::fs::write(scratch.path.join("time.txt"), clock(at))?;
            chain.push(format!(
                "drawtext=fontfile=font:textfile=time.txt:expansion=none:fontsize={size}:fontcolor=white:\
                 box=1:boxcolor=black@0.6:boxborderw={border}:x=w-text_w-{edge}:y=h-text_h-{edge}",
                size = (width / 14).max(9),
                border = width / 60 + 1,
                edge = width / 30 + 1
            ));
        }
        let name = format!("{count}.png");
        let grab = |at: f64| {
            let mut args = args!["-ss", &at.to_string()];
            args.extend(ctx.source(&input.path));
            args.extend(args!["-map", "0:V:0", "-vf", &chain.join(","), "-frames:v", "1", "-update", "1", &name]);
            ctx.ffmpeg_in(&scratch.path, args, None).is_ok() && scratch.path.join(&name).is_file()
        };
        // The last picture of a slideshow is shown for seconds, and jumping into that time finds nothing.
        let last_picture = shown - 1.5 / video.fps;
        if grab(at) || (at > last_picture && grab(last_picture.max(0.0))) || (at > last_picture && grab(0.0)) {
            count += 1;
        } else {
            // A damaged video can have holes. The frames around them are still worth showing.
            holes += 1;
        }
        ctx.progress(f64::from(n + 1) / f64::from(columns * rows + 1));
    }
    if count == 0 {
        return Err(Error::new("No pictures could be read from this video."));
    }
    if holes > 0 {
        ctx.warn("Some frames could not be read, so the original is damaged or incomplete. Keep it.");
    }

    let format = ctx.values.str("format");
    let mut grid = format!("tile={columns}x{}:padding={GAP}:margin={GAP}:color=white", count.div_ceil(columns));
    if format == "jpg" {
        // JPG always uses these color rules.
        grid += ",scale=out_color_matrix=bt601:out_range=pc,format=yuv444p";
    }
    let out = ctx.output(ctx.input(), "contact sheet", format)?;
    let mut args = args!["-f", "image2", "-i", "%d.png", "-vf", &grid];
    args.extend(args!["-frames:v", "1", "-update", "1", "-strict", "unofficial", "-q:v", "2", &out.path]);
    ctx.ffmpeg_in(&scratch.path, args, None)?;
    Ok(Outcome::file(out.commit()?))
}

/// How much of the whole length the picture reaches, from 0 to 1.
fn picture_share(media: &Media) -> f64 {
    let streams = media.raw["streams"].as_array().into_iter().flatten();
    let picture = streams.filter(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"] != 1).find_map(|s| {
        let stored = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
        stored.or_else(|| crate::tool::parse_time(s["tags"]["DURATION"].as_str()?))
    });
    picture.zip(media.seconds).map_or(1.0, |(picture, all)| (picture / all).min(1.0))
}

/// "1:23" or "1:02:03"
fn clock(seconds: f64) -> String {
    let whole = seconds as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole / 60 % 60, whole % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

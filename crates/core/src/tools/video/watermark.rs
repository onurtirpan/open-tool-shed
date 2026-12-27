use super::{EVEN, Tool, edit_picture_in, tool};
use crate::Result;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::fonts::{self, WindowsFont};
use crate::media::Media;
use crate::tool::{Outcome, choice, file, number, text};
use crate::tools::image;

pub const TOOL: Tool = tool(
    "watermark-video",
    "Watermark video",
    "Put your name or logo on a video.",
    &[
        choice("kind", "Watermark", "text", &[("text", "Text"), ("logo", "Logo or picture")]),
        text("label", "Text", "", "© Your name").when("kind", &["text"]).required(),
        file("logo", "Picture", image::FILES).when("kind", &["logo"]).required().help("PNG and WebP can have a transparent background."),
        choice(
            "place",
            "Place",
            "bottom-right",
            &[
                ("bottom-right", "Bottom right"),
                ("bottom-left", "Bottom left"),
                ("top-right", "Top right"),
                ("top-left", "Top left"),
                ("center", "Center"),
            ],
        ),
        choice("size", "Size", "normal", &[("small", "Small"), ("normal", "Normal"), ("large", "Large")]),
        number("opacity", "Strength", 70.0, [5.0, 100.0, 5.0], "%"),
    ],
    watermark,
);

fn watermark(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    let video = media.video()?;
    let (width, height) = (f64::from(video.width), f64::from(video.height));
    let scratch = ctx.scratch()?;
    let opacity = ctx.values.num("opacity") / 100.0;
    let step = match ctx.values.str("size") {
        "small" => 0,
        "normal" => 1,
        _ => 2,
    };
    let margin = (width.min(height) * 0.04).round();
    let filter = if ctx.values.str("kind") == "logo" {
        let logo = ctx.values.path("logo").or_fail("Choose a picture.")?;
        // FFmpeg only gets to see this fresh copy, never the original.
        image::open(ctx, &logo)?.image.to_rgba8().save(scratch.path.join("logo.png")).or_fail("The picture could not be prepared.")?;
        let share = [0.12, 0.2, 0.35][step];
        let (x, y) = place(ctx.values.str("place"), ["W", "H", "w", "h"], margin);
        // Invisible pixels have a color too. Premultiplying keeps it from bleeding into the edges.
        format!(
            "{EVEN}[video];movie=logo.png,format=gbrap,premultiply=inplace=1,\
             scale={:.0}:{:.0}:force_original_aspect_ratio=decrease:flags=lanczos,unpremultiply=inplace=1,\
             format=rgba,colorchannelmixer=aa={opacity}[logo];[video][logo]overlay={x}:{y}",
            (width * share).max(2.0),
            (height * share).max(2.0)
        )
    } else {
        let text = ctx.values.str("label");
        let font = WindowsFont::for_text(fonts::NORMAL, text)?;
        std::fs::write(scratch.path.join("font"), &font.data)?;
        std::fs::write(scratch.path.join("text.txt"), text)?;
        let size = width.min(height) * [0.035, 0.055, 0.09][step];
        // Long texts shrink until they fit. FFmpeg only knows whole font sizes.
        let size = (size * (width * 0.9 / f64::from(font.width(text, size as f32))).min(1.0)).floor().max(1.0);
        let (x, y) = place(ctx.values.str("place"), ["w", "h", "text_w", "text_h"], margin);
        format!(
            "drawtext=fontfile=font:textfile=text.txt:expansion=none:fontsize={size}:fontcolor=white:\
             borderw={:.0}:bordercolor=black:alpha={opacity}:x={x}:y={y}",
            (size / 18.0).max(1.0)
        )
    };
    edit_picture_in(ctx, &scratch.path, "watermark", &[filter])
}

/// Where the mark goes, in the words of the filter for the size of the video and of the mark.
fn place(place: &str, [width, height, own_width, own_height]: [&str; 4], margin: f64) -> (String, String) {
    let along = |start: bool, all: &str, own: &str| match (place, start) {
        ("center", _) => format!("({all}-{own})/2"),
        (_, true) => margin.to_string(),
        (_, false) => format!("{all}-{own}-{margin}"),
    };
    (along(place.ends_with("left"), width, own_width), along(place.starts_with("top"), height, own_height))
}

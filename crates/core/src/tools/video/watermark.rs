use std::path::Path;

use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

use super::{EVEN, Tool, edit_picture_in, tool};
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::media::Media;
use crate::tool::{Outcome, choice, file, number, text};
use crate::tools::image;
use crate::{Error, Result};

pub const TOOL: Tool = tool(
    "watermark-video",
    "Watermark video",
    "Put your name or logo on a video.",
    &[
        choice("kind", "Watermark", "text", &[("text", "Text"), ("logo", "Logo or picture")]),
        text("text", "Text", "© My video", "© Your name").when("kind", &["text"]).required(),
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
        let text = ctx.values.str("text");
        let font = font_for(text)?;
        std::fs::write(scratch.path.join("font"), &font)?;
        std::fs::write(scratch.path.join("text.txt"), text)?;
        let size = width.min(height) * [0.035, 0.055, 0.09][step];
        // Long texts shrink until they fit. FFmpeg only knows whole font sizes.
        let size = (size * (width * 0.9 / text_width(&font, text, size)).min(1.0)).floor().max(1.0);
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

/// A font installed with Windows that has every letter of the text.
pub fn font_for(text: &str) -> Result<Vec<u8>> {
    // Latin, Greek, Cyrillic, Arabic and Hebrew first, then Chinese, Japanese, Korean, Indic, Thai and symbols.
    const FONTS: &[&str] = &[
        "segoeui.ttf",
        "arial.ttf",
        "msyh.ttc",
        "YuGothM.ttc",
        "msgothic.ttc",
        "malgun.ttf",
        "Nirmala.ttc",
        "Nirmala.ttf",
        "LeelawUI.ttf",
        "seguisym.ttf",
    ];
    let folder = Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    let covers =
        |data: &Vec<u8>| FontRef::from_index(data, 0).is_ok_and(|font| text.chars().all(|c| c.is_whitespace() || font.charmap().map(c).is_some()));
    FONTS
        .iter()
        .filter_map(|name| std::fs::read(folder.join(name)).ok())
        .find(covers)
        .ok_or_else(|| Error::new("No font on this PC has all of these letters. Try simpler text."))
}

fn text_width(font: &[u8], text: &str, size: f64) -> f64 {
    let font = FontRef::from_index(font, 0).expect("checked in font_for");
    let metrics = font.glyph_metrics(Size::new(size as f32), LocationRef::default());
    text.chars().filter_map(|c| metrics.advance_width(font.charmap().map(c)?)).map(f64::from).sum()
}

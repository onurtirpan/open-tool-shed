use std::path::{Path, PathBuf};

use image::{GrayImage, Rgba, RgbaImage, imageops};
use skrifa::MetadataProvider;

use super::{FILES, Picture, edit_picture, in_profile, lay_over, open, plain, scale};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::{Outcome, Tool, choice, file, number, text};
use crate::{Error, Result};

pub const TOOL: Tool = super::tool(
    "watermark-images",
    "Watermark images",
    "Put a text or your logo on pictures.",
    FILES,
    &[
        choice("kind", "Watermark", "text", &[("text", "Text"), ("logo", "Logo picture")]),
        text("label", "Text", "", "© Your name").when("kind", &["text"]),
        choice("color", "Color", "white", &[("white", "White"), ("black", "Black"), ("red", "Red")]).when("kind", &["text"]),
        file("logo", "Logo", FILES).required().when("kind", &["logo"]).help("A PNG with a transparent background looks best."),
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
                ("tiled", "All over the picture"),
            ],
        ),
        number("size", "Size", 25.0, [1.0, 100.0, 1.0], "%").help("Compared to the picture, so it looks the same on small and large ones."),
        number("opacity", "Opacity", 60.0, [1.0, 100.0, 1.0], "%"),
    ],
    watermark,
);

fn watermark(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    let label = v.str("label");
    if v.str("kind") == "text" && label.is_empty() {
        return Err(Error::new("Type the text of the watermark first."));
    }
    let (place, share, opacity) = (v.str("place"), v.num("size") / 100.0, v.num("opacity") / 100.0);
    edit_picture(ctx, "watermarked", |picture| {
        let (width, height) = (picture.image.width(), picture.image.height());
        let room = (f64::from(width) * share, f64::from(height) * share);
        let mut mark = match v.path("logo") {
            Some(logo) => fit_logo(ctx, &logo, picture, room)?,
            None => draw_text(ctx, label, v.str("color"), room)?,
        };
        mark.pixels_mut().for_each(|p| p.0[3] = (f64::from(p.0[3]) * opacity).round() as u8);
        let mut pixels = picture.image.to_rgba8();
        for (x, y) in spots(place, (width, height), mark.dimensions()) {
            lay_over(&mut pixels, &mark, x, y);
        }
        Ok(plain(pixels))
    })
}

fn fit_logo(ctx: &Ctx, path: &Path, picture: &Picture, room: (f64, f64)) -> Result<RgbaImage> {
    let logo = in_profile(open(ctx, path)?, picture.icc.as_deref());
    let factor = (room.0 / f64::from(logo.width())).min(room.1 / f64::from(logo.height()));
    let side = |size: u32| (f64::from(size) * factor).round().max(1.0) as u32;
    Ok(scale(&logo, side(logo.width()), side(logo.height())).to_rgba8())
}

/// Draws the text with a soft shadow in the opposite brightness, so it can be read on any picture.
fn draw_text(ctx: &Ctx, label: &str, color: &str, room: (f64, f64)) -> Result<RgbaImage> {
    let (font, width) = font_for(label)?;
    let size = (room.0 / width).min(room.1).clamp(4.0, 2000.0);
    let letters = letter_shapes(ctx, label, &font, size, width)?;
    let edge = (size * 0.12).ceil() as u32;
    let mut mask = GrayImage::new(letters.width() + 2 * edge, letters.height() + 2 * edge);
    imageops::replace(&mut mask, &letters, i64::from(edge), i64::from(edge));
    let shadow = imageops::fast_blur(&mask, size as f32 * 0.04);
    let (color, behind) = match color {
        "black" => ([0.0; 3], 255.0),
        "red" => ([215.0, 25.0, 25.0], 255.0),
        _ => ([255.0; 3], 0.0),
    };
    Ok(RgbaImage::from_fn(mask.width(), mask.height(), |x, y| {
        let letter = f32::from(mask.get_pixel(x, y).0[0]) / 255.0;
        let shadow = f32::from(shadow.get_pixel(x, y).0[0]) / 255.0 * 0.6 * (1.0 - letter);
        let alpha = letter + shadow;
        let mix = color.map(|c: f32| if alpha > 0.0 { ((c * letter + behind * shadow) / alpha).round() as u8 } else { 0 });
        Rgba([mix[0], mix[1], mix[2], (alpha * 255.0).round() as u8])
    }))
}

/// White letters on black, cut to their edges. FFmpeg also gets joined and right-to-left scripts right.
fn letter_shapes(ctx: &Ctx, label: &str, font: &Path, size: f64, width: f64) -> Result<GrayImage> {
    const FAILED: &str = "The text could not be drawn.";
    // Plain names inside a private folder need no escaping in the filter.
    let scratch = ctx.scratch()?;
    std::fs::write(scratch.path.join("text.txt"), label)?;
    std::fs::copy(font, scratch.path.join("font"))?;
    let canvas = format!("color=black:s={}x{}", (width * size * 1.2 + 2.0 * size).ceil(), (size * 3.0).ceil());
    let filter =
        format!("format=gray,drawtext=fontfile=font:textfile=text.txt:expansion=none:fontcolor=white:fontsize={size:.2}:x={size:.0}:y={size:.0}");
    ctx.ffmpeg_in(&scratch.path, args!["-f", "lavfi", "-i", canvas, "-vf", filter, "-frames:v", "1", "-update", "1", "text.png"], None)?;
    let drawn = image::open(scratch.path.join("text.png")).or_fail(FAILED)?.to_luma8();
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, _) in drawn.enumerate_pixels().filter(|(_, _, p)| p.0[0] > 0) {
        (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1));
    }
    if left > right {
        return Err(Error::new("This text has no visible letters."));
    }
    Ok(imageops::crop_imm(&drawn, left, top, right - left, bottom - top).to_image())
}

/// A font of Windows that has every letter, and the width of the text in it at size 1.
fn font_for(text: &str) -> Result<(PathBuf, f64)> {
    // Latin, Greek, Cyrillic, Arabic and Hebrew first, then Chinese, Japanese, Korean, Indic, Thai and symbols.
    const FONTS: &[&str] = &[
        "segoeuib.ttf",
        "arialbd.ttf",
        "msyhbd.ttc",
        "YuGothB.ttc",
        "msgothic.ttc",
        "malgunbd.ttf",
        "Nirmala.ttc",
        "NirmalaB.ttf",
        "LeelaUIb.ttf",
        "LeelawUI.ttf",
        "seguisym.ttf",
    ];
    let folder = Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
    for path in FONTS.iter().map(|name| folder.join(name)) {
        let Ok(data) = std::fs::read(&path) else { continue };
        let Ok(font) = skrifa::FontRef::from_index(&data, 0) else { continue };
        let metrics = font.glyph_metrics(skrifa::instance::Size::new(1.0), skrifa::instance::LocationRef::default());
        let widths: Option<Vec<f32>> =
            text.chars().map(|c| font.charmap().map(c).and_then(|glyph| metrics.advance_width(glyph)).or(c.is_whitespace().then_some(0.5))).collect();
        if let Some(widths) = widths {
            return Ok((path, f64::from(widths.iter().sum::<f32>()).max(0.1)));
        }
    }
    Err(Error::new("No font on this PC has all of these letters. Try simpler text."))
}

/// Where the top left corner of the watermark goes.
fn spots(place: &str, picture: (u32, u32), mark: (u32, u32)) -> Vec<(i64, i64)> {
    let (width, height) = (i64::from(picture.0), i64::from(picture.1));
    let (w, h) = (i64::from(mark.0), i64::from(mark.1));
    if place == "tiled" {
        let (across, down) = (w + w / 2, (h * 2).max(w / 2));
        // Every other row is shifted, so no plain strip is left to cut out.
        return (0..=height / down)
            .flat_map(|row| (0..=width / across + 1).map(move |column| (column * across - row % 2 * across / 2, row * down + h / 2)))
            .collect();
    }
    let margin = width.min(height) * 3 / 100;
    let x = if place.ends_with("left") { margin } else { width - w - margin };
    let y = if place.starts_with("top") { margin } else { height - h - margin };
    vec![if place == "center" { ((width - w) / 2, (height - h) / 2) } else { (x, y) }]
}

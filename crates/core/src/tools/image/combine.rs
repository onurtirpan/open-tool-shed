use image::{Rgba, RgbaImage};

use super::{FILES, Picture, check_size, in_profile, lay_over, open, plain, save, scale};
use crate::ctx::Ctx;
use crate::tool::{Category, Input, Outcome, Tool, choice, number, text};
use crate::{Error, Result};

pub const TOOL: Tool = Tool {
    id: "combine-images",
    name: "Combine images",
    about: "Join pictures side by side, on top of each other or in a grid, in the order you choose.",
    category: Category::Images,
    input: Input::AllFiles { extensions: FILES, min: 2 },
    fields: &[
        choice("layout", "Layout", "side", &[("side", "Side by side"), ("stacked", "On top of each other"), ("grid", "Grid")]),
        number("columns", "Pictures per row", 0.0, [0.0, 50.0, 1.0], "").when("layout", &["grid"]).help("0 chooses a fitting number."),
        choice(
            "fit",
            "Different sizes",
            "large",
            &[("large", "Enlarge to match the largest"), ("small", "Shrink to match the smallest"), ("keep", "Keep every size")],
        ),
        number("spacing", "Space between", 20.0, [0.0, 1000.0, 1.0], "px"),
        choice(
            "background",
            "Background",
            "white",
            &[("white", "White"), ("black", "Black"), ("transparent", "Transparent"), ("custom", "Own color")],
        ),
        text("color", "Color", "#F2F2F2", "#F2F2F2").when("background", &["custom"]),
        choice("format", "Save as", "jpg", &[("jpg", "JPG"), ("png", "PNG"), ("webp", "WebP")]),
    ],
    run: combine,
};

fn combine(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    let background = match v.str("background") {
        "white" => Rgba([255; 4]),
        "black" => Rgba([0, 0, 0, 255]),
        "transparent" => Rgba([0; 4]),
        _ => parse_color(v.str("color"))?,
    };
    let count = ctx.inputs.len();
    // All pictures at once could need more memory than the PC has, so they are opened twice, one by one.
    let mut sizes = Vec::with_capacity(count);
    for (i, path) in ctx.inputs.iter().enumerate() {
        let image = open(ctx, path)?.image;
        sizes.push((f64::from(image.width()), f64::from(image.height())));
        ctx.progress(0.4 * (i + 1) as f64 / count as f64);
    }
    let columns = match (v.str("layout"), v.int("columns") as usize) {
        ("side", _) => count,
        ("stacked", _) => 1,
        (_, 0) => (count as f64).sqrt().ceil() as usize,
        (_, columns) => columns.min(count),
    };
    let sizes = matched(&sizes, v.str("layout"), v.str("fit"));
    let spacing = v.num("spacing");
    let widths: Vec<f64> = (0..columns).map(|column| largest(sizes.iter().skip(column).step_by(columns).map(|s| s.0))).collect();
    let heights: Vec<f64> = sizes.chunks(columns).map(|row| largest(row.iter().map(|s| s.1))).collect();
    let length = |sides: &[f64]| sides.iter().sum::<f64>() + spacing * (sides.len() - 1) as f64;
    let (width, height) = (length(&widths), length(&heights));
    check_size(width, height)?;

    let mut canvas = RgbaImage::from_pixel(width as u32, height as u32, background);
    for (i, (path, (w, h))) in ctx.inputs.iter().zip(&sizes).enumerate() {
        let image = in_profile(open(ctx, path)?, None);
        let (w, h) = (*w as u32, *h as u32);
        let image = if (image.width(), image.height()) == (w, h) { image } else { scale(&image, w, h) };
        let (column, row) = (i % columns, i / columns);
        let start = |sides: &[f64], own: u32, at: usize| (length(&sides[..=at]) - (sides[at] + f64::from(own)) / 2.0) as i64;
        lay_over(&mut canvas, &image.to_rgba8(), start(&widths, w, column), start(&heights, h, row));
        ctx.progress(0.4 + 0.5 * (i + 1) as f64 / count as f64);
    }
    let picture = Picture::new(plain(canvas));
    let mut format = v.str("format");
    if format == "jpg" && background.0[3] == 0 && picture.image.color().has_alpha() {
        format = "png";
        ctx.note("Saved as PNG, because JPG can't be transparent.");
    }
    let out = ctx.output(ctx.input(), "combined", format)?;
    save(ctx, &picture, &out.path, format, 92)?;
    Ok(Outcome::file(out.commit()?).with_note(format!("{width} × {height} px")))
}

fn largest(sides: impl Iterator<Item = f64>) -> f64 {
    sides.fold(0.0, f64::max)
}

/// The size of each picture in the result: the same height in a row, the same width in a stack, and
/// inside the same box in a grid.
fn matched(sizes: &[(f64, f64)], layout: &str, fit: &str) -> Vec<(f64, f64)> {
    let target = |side: fn(&(f64, f64)) -> f64| {
        let sides = sizes.iter().map(side);
        if fit == "small" { sides.fold(f64::MAX, f64::min) } else { largest(sides) }
    };
    let (width, height) = (target(|s| s.0), target(|s| s.1));
    let factor = |(w, h): (f64, f64)| match layout {
        _ if fit == "keep" => 1.0,
        "side" => height / h,
        "stacked" => width / w,
        _ => (width / w).min(height / h),
    };
    sizes.iter().map(|&(w, h)| ((w * factor((w, h))).round().max(1.0), (h * factor((w, h))).round().max(1.0))).collect()
}

/// "#1E90FF", "1e90ff" or the short form "#19f".
fn parse_color(text: &str) -> Result<Rgba<u8>> {
    let hex = text.trim_start_matches('#');
    let long: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.into() };
    match u32::from_str_radix(&long, 16) {
        Ok(color) if long.len() == 6 && !long.starts_with('+') => {
            let [_, r, g, b] = color.to_be_bytes();
            Ok(Rgba([r, g, b, 255]))
        }
        _ => Err(Error::new("Write the color as a HEX code, like #1E90FF.")),
    }
}

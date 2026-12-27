use image::{GrayImage, Luma, Rgba, RgbaImage, imageops};

use super::{FILES, check_size, edit, lay_over, plain};
use crate::Result;
use crate::ctx::Ctx;
use crate::tool::{Outcome, Tool, choice, number, toggle};

pub const TOOL: Tool = super::tool(
    "frame-screenshot",
    "Frame screenshot",
    "Put a screenshot on a soft background with round corners and a shadow.",
    FILES,
    &[
        choice(
            "background",
            "Background",
            "sky",
            &[
                ("sky", "Sky blue"),
                ("dusk", "Violet to pink"),
                ("peach", "Peach"),
                ("mint", "Mint"),
                ("mist", "Light gray"),
                ("night", "Dark"),
                ("white", "White"),
            ],
        ),
        number("padding", "Space around", 8.0, [1.0, 50.0, 1.0], "%").help("Compared to the longer side of the screenshot."),
        choice("corners", "Corners", "small", &[("none", "Square"), ("small", "Slightly round"), ("large", "Round")]),
        toggle("shadow", "Shadow", true),
    ],
    frame,
);

/// The colors in the top left and bottom right corner.
fn colors(background: &str) -> [[f32; 3]; 2] {
    match background {
        "dusk" => [[150.0, 134.0, 233.0], [243.0, 178.0, 204.0]],
        "peach" => [[255.0, 224.0, 196.0], [250.0, 177.0, 160.0]],
        "mint" => [[201.0, 240.0, 222.0], [134.0, 205.0, 190.0]],
        "mist" => [[245.0, 246.0, 248.0], [218.0, 222.0, 229.0]],
        "night" => [[52.0, 58.0, 74.0], [22.0, 24.0, 33.0]],
        "white" => [[255.0; 3]; 2],
        _ => [[190.0, 221.0, 252.0], [122.0, 167.0, 237.0]],
    }
}

fn frame(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    let [from, to] = colors(v.str("background"));
    let strength = if v.on("shadow") { 0.4 } else { 0.0 };
    let radius = match v.str("corners") {
        "none" => 0.0,
        "large" => 0.02,
        _ => 0.009,
    };
    edit(ctx, "framed", |image| {
        let longer = image.width().max(image.height()) as f32;
        let edge = (longer * v.num("padding") as f32 / 100.0).ceil();
        let (width, height) = (image.width() + 2 * edge as u32, image.height() + 2 * edge as u32);
        check_size(width.into(), height.into())?;
        let mut shot = image.to_rgba8();
        round_corners(&mut shot, longer * radius);

        // The shadow follows the visible parts, so windows that are already round keep their shape.
        let mut shadow = GrayImage::new(width, height);
        if strength > 0.0 {
            let shape = GrayImage::from_fn(shot.width(), shot.height(), |x, y| Luma([shot.get_pixel(x, y).0[3]]));
            imageops::replace(&mut shadow, &shape, edge as i64, (edge * 1.12) as i64);
            shadow = imageops::fast_blur(&shadow, edge * 0.22);
        }
        let mut canvas = RgbaImage::from_fn(width, height, |x, y| {
            let along = (x as f32 / width as f32 + y as f32 / height as f32) / 2.0;
            let light = 1.0 - strength * f32::from(shadow.get_pixel(x, y).0[0]) / 255.0;
            let mix = |i: usize| ((from[i] + (to[i] - from[i]) * along) * light).round() as u8;
            Rgba([mix(0), mix(1), mix(2), 255])
        });
        lay_over(&mut canvas, &shot, edge as i64, edge as i64);
        Ok(plain(canvas))
    })
}

fn round_corners(image: &mut RgbaImage, radius: f32) {
    let (width, height) = (image.width() as f32, image.height() as f32);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        // How far the middle of the pixel is beyond the center of the corner's circle.
        let beyond = |at: u32, size: f32| (radius - at as f32 - 0.5).max(at as f32 + 0.5 - size + radius).max(0.0);
        let (dx, dy) = (beyond(x, width), beyond(y, height));
        if dx > 0.0 && dy > 0.0 {
            let covered = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            pixel.0[3] = (f32::from(pixel.0[3]) * covered).round() as u8;
        }
    }
}

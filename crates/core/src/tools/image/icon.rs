use image::{DynamicImage, RgbaImage, imageops};

use super::{FILES, Picture, in_profile, open, save, scale};
use crate::Result;
use crate::ctx::Ctx;
use crate::tool::{Outcome, Tool, choice};

pub const TOOL: Tool = super::tool(
    "make-icon",
    "Make icon",
    "Turn a picture into a Windows icon or the icons of a website.",
    FILES,
    &[
        choice("kind", "Make", "ico", &[("ico", "Windows icon with all sizes"), ("web", "Icons for a website")]),
        choice("shape", "Pictures that aren't square", "fit", &[("fit", "Add transparent edges"), ("cut", "Cut from the center")]),
    ],
    make_icon,
);

/// What browsers and phones ask for. Paste it into the page.
const HTML: &str = r#"<link rel="icon" href="/favicon.ico" sizes="32x32">
<link rel="icon" href="/icon-192.png" type="image/png" sizes="192x192">
<link rel="icon" href="/icon-512.png" type="image/png" sizes="512x512">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">"#;

fn make_icon(ctx: &Ctx) -> Result<Outcome> {
    let image = in_profile(open(ctx, ctx.input())?, None);
    let square = square(&image, ctx.values.str("shape") == "cut");
    let web = ctx.values.str("kind") == "web";
    let largest = if web { 512 } else { 256 };
    if square.width() < largest {
        ctx.note(format!("The picture is smaller than {largest} px, so the large icons look soft."));
    }
    if !web {
        let out = ctx.output(ctx.input(), "", "ico")?;
        std::fs::write(&out.path, ico(ctx, &square, &[16, 20, 24, 32, 40, 48, 64, 128, 256])?)?;
        return Ok(Outcome::file(out.commit()?));
    }
    let folder = ctx.output_folder(ctx.input(), "website icons")?;
    let file = |name: &str| folder.path.join(name);
    std::fs::write(file("favicon.ico"), ico(ctx, &square, &[16, 32, 48])?)?;
    for (name, size) in [("favicon-16.png", 16), ("favicon-32.png", 32), ("icon-192.png", 192), ("icon-512.png", 512)] {
        save(ctx, &Picture::new(scale(&square, size, size)), &file(name), "png", 100)?;
    }
    // iPhones fill transparent parts with black.
    let apple = super::on_white(&scale(&square, 180, 180));
    save(ctx, &Picture::new(apple), &file("apple-touch-icon.png"), "png", 100)?;
    let outcome =
        Outcome::file(folder.commit()?).with_note("Put the files in the main folder of the website and this text into the head of its pages.");
    Ok(Outcome { text: Some(HTML.into()), ..outcome })
}

fn square(image: &DynamicImage, cut: bool) -> DynamicImage {
    let (width, height) = (image.width(), image.height());
    if cut {
        let side = width.min(height);
        return image.crop_imm((width - side) / 2, (height - side) / 2, side, side);
    }
    if width == height {
        return image.clone();
    }
    let side = width.max(height);
    let mut canvas = RgbaImage::new(side, side);
    imageops::replace(&mut canvas, &image.to_rgba8(), i64::from((side - width) / 2), i64::from((side - height) / 2));
    DynamicImage::ImageRgba8(canvas)
}

/// An icon file: a list of sizes, then the pictures. Only the largest one is a PNG, because older
/// programs can't read small ones in that form.
fn ico(ctx: &Ctx, square: &DynamicImage, sizes: &[u32]) -> Result<Vec<u8>> {
    let mut list = [0u16, 1, sizes.len() as u16].map(u16::to_le_bytes).concat();
    let mut pictures = Vec::new();
    for &size in sizes {
        let small = scale(square, size, size);
        let bytes = if size == 256 { png(ctx, small)? } else { bitmap(&small.to_rgba8()) };
        // 256 doesn't fit into a byte and is written as 0.
        list.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        list.extend((bytes.len() as u32).to_le_bytes());
        list.extend(((6 + 16 * sizes.len() + pictures.len()) as u32).to_le_bytes());
        pictures.extend(bytes);
    }
    list.extend(pictures);
    Ok(list)
}

fn png(ctx: &Ctx, image: DynamicImage) -> Result<Vec<u8>> {
    let scratch = ctx.scratch()?;
    let path = scratch.path.join("icon.png");
    save(ctx, &Picture::new(DynamicImage::ImageRgba8(image.to_rgba8())), &path, "png", 100)?;
    Ok(std::fs::read(path)?)
}

/// A bitmap without its file header: bottom row first, blue before red, then one bit per pixel for
/// programs that don't know transparency.
fn bitmap(pixels: &RgbaImage) -> Vec<u8> {
    let size = pixels.width();
    let mut bytes = [40, size, size * 2, 1 | 32 << 16, 0, 0, 0, 0, 0, 0].map(u32::to_le_bytes).concat();
    for row in pixels.rows().rev() {
        bytes.extend(row.flat_map(|p| [p.0[2], p.0[1], p.0[0], p.0[3]]));
    }
    for row in pixels.rows().rev() {
        // Each row takes up a multiple of four bytes.
        let mut bits = vec![0u8; size.div_ceil(32) as usize * 4];
        for (x, _) in row.enumerate().filter(|(_, p)| p.0[3] < 128) {
            bits[x / 8] |= 0x80 >> (x % 8);
        }
        bytes.extend(bits);
    }
    bytes
}

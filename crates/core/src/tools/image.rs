use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::path::Path;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::imageops::{self, ColorMap, FilterType as Resample};
use image::metadata::Orientation;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Rgba, RgbaImage};
use img_parts::ImageICC;
use moxcms::{ColorProfile, Layout, TransformOptions};

use super::{commit_if_smaller, extension};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::output::Pending;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, number, text};
use crate::{Error, Result};

mod combine;
mod frame;
mod icon;
mod inspect;
mod watermark;

pub const FILES: &[&str] = &["jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "bmp", "tif", "tiff", "gif"];
const WEB_FILES: &[&str] = &["jpg", "jpeg", "png", "webp"];
const UNREADABLE: &str = "This picture is damaged or in a format that can't be read.";

const fn tool(
    id: &'static str,
    name: &'static str,
    about: &'static str,
    extensions: &'static [&'static str],
    fields: &'static [Field],
    run: fn(&Ctx) -> Result<Outcome>,
) -> Tool {
    Tool { id, name, about, category: Category::Images, input: Input::EachFile { extensions }, fields, run }
}

pub const TOOLS: &[Tool] = &[
    tool(
        "compress-images",
        "Compress images",
        "Make JPG, PNG and WebP pictures smaller with little visible loss.",
        WEB_FILES,
        &[choice("quality", "Quality", "75", &[("88", "High"), ("75", "Balanced"), ("55", "Smallest file")])],
        compress,
    ),
    tool(
        "convert-images",
        "Convert images",
        "Change pictures to JPG, PNG, WebP, TIFF or BMP. Opens iPhone HEIC photos.",
        FILES,
        &[
            choice("format", "Format", "jpg", &[("jpg", "JPG"), ("png", "PNG"), ("webp", "WebP"), ("tiff", "TIFF"), ("bmp", "BMP")]),
            number("quality", "Quality", 90.0, [1.0, 100.0, 1.0], "%").when("format", &["jpg", "webp"]),
        ],
        convert,
    ),
    tool(
        "resize-images",
        "Resize images",
        "Make pictures smaller or larger and keep the proportions.",
        FILES,
        &[
            choice("by", "Resize by", "side", &[("side", "Longest side"), ("percent", "Percent"), ("exact", "Exact size")]),
            number("side", "Longest side", 1920.0, [1.0, 20_000.0, 1.0], "px").when("by", &["side"]),
            number("percent", "Percent", 50.0, [1.0, 1000.0, 1.0], "%").when("by", &["percent"]),
            number("width", "Width", 1200.0, [1.0, 20_000.0, 1.0], "px").when("by", &["exact"]),
            number("height", "Height", 800.0, [1.0, 20_000.0, 1.0], "px").when("by", &["exact"]).help("Exact size can stretch the picture."),
        ],
        resize,
    ),
    tool(
        "crop-images",
        "Crop images",
        "Cut pictures to a shape or an exact area.",
        FILES,
        &[
            choice(
                "shape",
                "Shape",
                "1:1",
                &[
                    ("1:1", "Square 1:1"),
                    ("4:5", "Portrait 4:5"),
                    ("3:2", "Photo 3:2"),
                    ("16:9", "Widescreen 16:9"),
                    ("9:16", "Vertical 9:16"),
                    ("custom", "Exact area"),
                ],
            )
            .help("Shapes are cut from the center."),
            number("x", "Left", 0.0, [0.0, 50_000.0, 1.0], "px").when("shape", &["custom"]),
            number("y", "Top", 0.0, [0.0, 50_000.0, 1.0], "px").when("shape", &["custom"]),
            number("w", "Width", 800.0, [1.0, 50_000.0, 1.0], "px").when("shape", &["custom"]),
            number("h", "Height", 600.0, [1.0, 50_000.0, 1.0], "px").when("shape", &["custom"]),
        ],
        crop,
    ),
    tool(
        "rotate-images",
        "Rotate images",
        "Turn or mirror pictures.",
        FILES,
        &[choice(
            "turn",
            "Turn",
            "right",
            &[
                ("right", "Quarter turn right"),
                ("left", "Quarter turn left"),
                ("half", "Upside down"),
                ("mirror", "Mirror left to right"),
                ("flip", "Flip top to bottom"),
            ],
        )],
        rotate,
    ),
    tool(
        "remove-metadata",
        "Remove metadata",
        "Take location, camera and date out of photos. The picture itself stays untouched.",
        WEB_FILES,
        &[],
        remove_metadata,
    ),
    watermark::TOOL,
    combine::TOOL,
    frame::TOOL,
    icon::TOOL,
    inspect::COLORS,
    inspect::INFO,
    Tool {
        id: "images-to-gif",
        name: "Images to GIF",
        about: "Turn pictures into an animated GIF, in the order you choose.",
        category: Category::Images,
        input: Input::AllFiles { extensions: FILES, min: 2 },
        fields: &[number("seconds", "Seconds per picture", 0.5, [0.02, 60.0, 0.1], "s"), number("width", "Width", 640.0, [16.0, 1920.0, 1.0], "px")],
        run: to_gif,
    },
    tool(
        "text-from-images",
        "Text from images",
        "Read the text in a photo or screenshot with the text recognition built into Windows.",
        FILES,
        &[text("language", "Language", "", "Automatic")
            .help("A code like en, tr or de. Windows needs that language installed. Empty uses your Windows languages.")],
        read_text,
    ),
];

pub struct Picture {
    pub image: DynamicImage,
    /// Color profile, only when it describes RGB colors.
    icc: Option<Vec<u8>>,
    /// Camera details, with the rotation already taken out.
    exif: Option<Vec<u8>>,
}

impl Picture {
    pub fn new(image: DynamicImage) -> Self {
        Self { image, icc: None, exif: None }
    }
}

/// Opens a picture the right way up. Of files with several pages, only the first.
pub fn open(ctx: &Ctx, path: &Path) -> Result<Picture> {
    let bytes = std::fs::read(path)?;
    if tiff_pages(&bytes).len() > 1 {
        ctx.warn("This file has several pages. Only the first one was used. Images to PDF keeps them all.");
    }
    open_bytes(ctx, path, bytes)
}

/// Opens every page of a scanned TIFF, or the one picture of any other file.
pub fn open_pages(ctx: &Ctx, path: &Path, mut each: impl FnMut(Picture) -> Result<()>) -> Result<()> {
    let bytes = std::fs::read(path)?;
    let pages = tiff_pages(&bytes);
    if pages.len() < 2 {
        return each(open_bytes(ctx, path, bytes)?);
    }
    for page in pages {
        // The header points at the first page. Point it at this one instead.
        let mut bytes = bytes.clone();
        bytes[4..8].copy_from_slice(&page);
        each(decode(bytes)?)?;
    }
    Ok(())
}

fn open_bytes(ctx: &Ctx, path: &Path, bytes: Vec<u8>) -> Result<Picture> {
    // The contents decide, not the extension: phones save HEIC photos named .jpg.
    if bytes.get(4..8) == Some(b"ftyp") {
        return open_with_ffmpeg(ctx, path);
    }
    if bytes.starts_with(&[0xff, 0xd8]) && jpeg_length(&bytes).is_none() {
        ctx.warn(INCOMPLETE);
    }
    decode(bytes)
}

const INCOMPLETE: &str = "The original is incomplete, so a part of the picture is missing. Keep it.";

/// Where each page of a TIFF starts, in the byte order of the file.
fn tiff_pages(bytes: &[u8]) -> Vec<[u8; 4]> {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        _ => return Vec::new(),
    };
    let four = |at: usize| bytes.get(at..at + 4).and_then(|b| b.try_into().ok());
    let number = |b: [u8; 4]| if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize;
    let mut pages = Vec::new();
    let mut next = four(4);
    while let Some(page) = next.filter(|page| number(*page) != 0 && !pages.contains(page)) {
        pages.push(page);
        let at = number(page);
        next = bytes.get(at..at + 2).and_then(|b| {
            let count = if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) };
            four(at + 2 + usize::from(count) * 12)
        });
    }
    pages
}

fn open_with_ffmpeg(ctx: &Ctx, path: &Path) -> Result<Picture> {
    let scratch = ctx.scratch()?;
    let mut args = ctx.source(path);
    args.extend(args!["-frames:v", "1", "-update", "1", "picture.png"]);
    ctx.ffmpeg_in(&scratch.path, args, None).map_err(|e| Error::new(UNREADABLE).detail(e.detail))?;
    decode(std::fs::read(scratch.path.join("picture.png"))?)
}

fn decode(bytes: Vec<u8>) -> Result<Picture> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(3 << 30);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().or_fail(UNREADABLE)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let icc = decoder.icc_profile().ok().flatten().filter(|icc| icc.get(16..20) == Some(b"RGB "));
    let exif = decoder.exif_metadata().ok().flatten().map(|mut exif| {
        let _ = Orientation::remove_from_exif_chunk(&mut exif);
        remove_thumbnail(&mut exif);
        exif
    });
    let mut image = DynamicImage::from_decoder(decoder).or_fail(UNREADABLE)?;
    image.apply_orientation(orientation);
    Ok(Picture { image, icc, exif })
}

/// Cameras store a small copy of the photo in its details. After cropping, it would still show what
/// was cut away.
fn remove_thumbnail(exif: &mut [u8]) {
    let Some(thumbnail) = tiff_pages(exif).get(1).copied() else { return };
    let little = exif[0] == b'I';
    let number = |b: &[u8]| {
        let all = b.iter().map(|b| *b as usize);
        if little { all.rev().fold(0, |n, b| n << 8 | b) } else { all.fold(0, |n, b| n << 8 | b) }
    };
    let at = number(&thumbnail);
    let entries = exif.get(at..at + 2).map_or(0, &number);
    let (mut start, mut size) = (0, 0);
    for entry in (0..entries).filter_map(|i| exif.get(at + 2 + i * 12..at + 14 + i * 12)) {
        match number(&entry[..2]) {
            0x0201 => start = number(&entry[8..12]),
            0x0202 => size = number(&entry[8..12]),
            _ => {}
        }
    }
    // Clear the picture, its description and the link to it.
    let first = number(&exif[4..8]);
    let link = first + 2 + exif.get(first..first + 2).map_or(0, &number) * 12;
    for range in [start..start.saturating_add(size), at..at + 2 + entries * 12, link..link + 4] {
        if let Some(bytes) = exif.get_mut(range) {
            bytes.fill(0);
        }
    }
}

/// The pixels of a picture in another color profile, or in sRGB, which is what pictures without a
/// profile use. Only then do the same numbers mean the same color.
fn in_profile(picture: Picture, wanted: Option<&[u8]>) -> DynamicImage {
    let Picture { image, icc, .. } = picture;
    if icc.as_deref() == wanted {
        return image;
    }
    let read = |icc: Option<&[u8]>| icc.map_or_else(|| Ok(ColorProfile::new_srgb()), ColorProfile::new_from_slice);
    let transform =
        read(icc.as_deref()).and_then(|from| from.create_transform_8bit(Layout::Rgba, &read(wanted)?, Layout::Rgba, TransformOptions::default()));
    // Without a readable profile, every app shows the plain numbers. So does this one.
    let Ok(transform) = transform else { return image };
    let (source, mut pixels) = (image.to_rgba8(), image.to_rgba8());
    match transform.transform(&source, &mut pixels) {
        Ok(()) => plain(pixels),
        Err(_) => image,
    }
}

/// Pictures without transparent parts are saved without a transparency layer.
fn plain(pixels: RgbaImage) -> DynamicImage {
    let image = DynamicImage::ImageRgba8(pixels);
    if image.as_rgba8().is_some_and(|p| p.pixels().all(|p| p.0[3] == 255)) { DynamicImage::ImageRgb8(image.into_rgb8()) } else { image }
}

/// Lays one picture over another. `imageops::overlay` rounds down, which leaves opaque pictures
/// very slightly transparent.
fn lay_over(canvas: &mut RgbaImage, top: &RgbaImage, left: i64, up: i64) {
    for (x, y, pixel) in top.enumerate_pixels().filter(|(_, _, p)| p.0[3] > 0) {
        let (Ok(x), Ok(y)) = (u32::try_from(left + i64::from(x)), u32::try_from(up + i64::from(y))) else { continue };
        let Some(below) = canvas.get_pixel_mut_checked(x, y) else { continue };
        let front = u32::from(pixel.0[3]) * 255;
        let back = u32::from(below.0[3]) * (255 - u32::from(pixel.0[3]));
        let sum = front + back;
        for (below, above) in below.0.iter_mut().zip(pixel.0).take(3) {
            *below = ((u32::from(above) * front + u32::from(*below) * back + sum / 2) / sum) as u8;
        }
        below.0[3] = ((sum + 127) / 255) as u8;
    }
}

fn check_size(width: f64, height: f64) -> Result<()> {
    if width * height > 400e6 {
        return Err(Error::new("The result would be larger than 400 megapixels. Choose a smaller size."));
    }
    Ok(())
}

/// Writes the picture in the format given by an extension.
pub fn save(ctx: &Ctx, picture: &Picture, path: &Path, format: &str, quality: u8) -> Result<()> {
    const FAILED: &str = "The picture could not be saved.";
    let image = &picture.image;
    let mut bytes = Vec::new();
    match format {
        "jpg" | "jpeg" => bytes = to_jpeg(picture, quality)?,
        "webp" => bytes = to_webp(ctx, picture, quality)?,
        "png" => {
            let mut encoder = PngEncoder::new_with_quality(&mut bytes, CompressionType::Best, FilterType::Adaptive);
            if let Some(icc) = &picture.icc {
                let _ = encoder.set_icc_profile(icc.clone());
            }
            if let Some(exif) = &picture.exif {
                let _ = encoder.set_exif_metadata(exif.clone());
            }
            image.write_with_encoder(encoder).or_fail(FAILED)?;
        }
        "bmp" => {
            if picture.icc.is_some() {
                ctx.note("BMP can't store color profiles, so colors can look slightly different.");
            }
            on_white(image).write_to(&mut Cursor::new(&mut bytes), ImageFormat::Bmp).or_fail(FAILED)?;
        }
        _ => {
            // TIFF has no form for gray with transparency.
            let image = if image.color().has_alpha() && !image.color().has_color() { &DynamicImage::ImageRgba8(image.to_rgba8()) } else { image };
            let mut file = Cursor::new(&mut bytes);
            let mut encoder = image::codecs::tiff::TiffEncoder::new(&mut file);
            if let Some(icc) = &picture.icc {
                let _ = encoder.set_icc_profile(icc.clone());
            }
            image.write_with_encoder(encoder).or_fail(FAILED)?;
        }
    }
    Ok(std::fs::write(path, bytes)?)
}

fn to_jpeg(picture: &Picture, quality: u8) -> Result<Vec<u8>> {
    let rgb = on_white(&picture.image).into_rgb8();
    let (Ok(width), Ok(height)) = (u16::try_from(rgb.width()), u16::try_from(rgb.height())) else {
        return Err(Error::new("JPG pictures can't be larger than 65,535 pixels on a side. Resize it or choose PNG."));
    };
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, quality);
    encoder.set_progressive(true);
    encoder.set_optimized_huffman_tables(true);
    let detail = if quality >= 90 { jpeg_encoder::SamplingFactor::F_1_1 } else { jpeg_encoder::SamplingFactor::F_2_2 };
    encoder.set_sampling_factor(detail);
    if let Some(icc) = &picture.icc {
        let _ = encoder.add_icc_profile(icc);
    }
    if let Some(exif) = &picture.exif {
        let _ = encoder.add_exif_metadata(exif);
    }
    encoder.encode(rgb.as_raw(), width, height, jpeg_encoder::ColorType::Rgb).or_fail("The JPG could not be saved.")?;
    Ok(bytes)
}

fn to_webp(ctx: &Ctx, picture: &Picture, quality: u8) -> Result<Vec<u8>> {
    if picture.image.width().max(picture.image.height()) > 16_383 {
        return Err(Error::new("WebP pictures can't be larger than 16,383 pixels on a side. Resize it or choose PNG."));
    }
    let scratch = ctx.scratch()?;
    picture.image.to_rgba8().save(scratch.path.join("picture.png")).or_fail(UNREADABLE)?;
    // Without this, fully opaque pictures would still store transparency.
    let pixels = if picture.image.color().has_alpha() { "yuva420p" } else { "yuv420p" };
    let quality = quality.to_string();
    let mut args = args!["-i", "picture.png", "-c:v", "libwebp", "-pix_fmt", pixels, "-quality", &quality];
    args.extend(args!["-compression_level", "6", "-update", "1", "picture.webp"]);
    ctx.ffmpeg_in(&scratch.path, args, None)?;
    let bytes = std::fs::read(scratch.path.join("picture.webp"))?;
    Ok(match img_parts::webp::WebP::from_bytes(bytes.clone().into()) {
        Ok(mut webp) if picture.icc.is_some() => {
            webp.set_icc_profile(picture.icc.clone().map(Into::into));
            webp.encoder().bytes().to_vec()
        }
        _ => bytes,
    })
}

/// JPG and BMP have no transparency. White looks right on almost everything.
fn on_white(image: &DynamicImage) -> DynamicImage {
    if !image.color().has_alpha() {
        return DynamicImage::ImageRgb8(image.to_rgb8());
    }
    let mut canvas = RgbaImage::from_pixel(image.width(), image.height(), Rgba([255; 4]));
    imageops::overlay(&mut canvas, &image.to_rgba8(), 0, 0);
    DynamicImage::ImageRgb8(DynamicImage::ImageRgba8(canvas).into_rgb8())
}

/// Edited pictures keep their format if it is one we can write.
fn same_format(path: &Path) -> &'static str {
    match extension(path).as_str() {
        "png" | "gif" => "png",
        "webp" => "webp",
        "bmp" => "bmp",
        "tif" | "tiff" => "tiff",
        _ => "jpg",
    }
}

fn is_animated(path: &Path) -> bool {
    let Ok(file) = File::open(path) else { return false };
    let file = std::io::BufReader::new(file);
    match extension(path).as_str() {
        "webp" => image::codecs::webp::WebPDecoder::new(file).is_ok_and(|d| d.has_animation()),
        "png" => image::codecs::png::PngDecoder::new(file).is_ok_and(|d| d.is_apng().unwrap_or(false)),
        "gif" => {
            use image::AnimationDecoder;
            image::codecs::gif::GifDecoder::new(file).is_ok_and(|d| d.into_frames().take(2).count() == 2)
        }
        _ => false,
    }
}

/// Opens, changes and saves a picture in its own format.
fn edit(ctx: &Ctx, label: &str, change: impl Fn(&DynamicImage) -> Result<DynamicImage>) -> Result<Outcome> {
    edit_picture(ctx, label, |picture| change(&picture.image))
}

/// Like [`edit`], for changes that need to know the color profile.
fn edit_picture(ctx: &Ctx, label: &str, change: impl Fn(&Picture) -> Result<DynamicImage>) -> Result<Outcome> {
    let animated = is_animated(ctx.input());
    let mut picture = open(ctx, ctx.input())?;
    picture.image = change(&picture)?;
    let format = same_format(ctx.input());
    let out = ctx.output(ctx.input(), label, format)?;
    save(ctx, &picture, &out.path, format, 92)?;
    let outcome = Outcome::file(out.commit()?);
    Ok(if animated { outcome.with_note("This picture is animated. Only the first frame was saved.") } else { outcome })
}

fn compress(ctx: &Ctx) -> Result<Outcome> {
    if is_animated(ctx.input()) {
        return Err(Error::new("Animated pictures can't be compressed here, because the animation would be lost."));
    }
    let picture = open(ctx, ctx.input())?;
    let quality: u8 = ctx.values.str("quality").parse().unwrap_or(75);
    let format = same_format(ctx.input());
    let out = ctx.output(ctx.input(), "compressed", format)?;
    if format == "png" {
        // PNG has no quality setting. Fewer colors are what makes it small.
        match quality {
            80.. => save(ctx, &picture, &out.path, "png", 100)?,
            60.. => save_png_with_palette(&picture, &out.path, 256)?,
            _ => save_png_with_palette(&picture, &out.path, 64)?,
        }
    } else {
        save(ctx, &picture, &out.path, format, quality)?;
    }
    commit_if_smaller(out, ctx.input())
}

fn save_png_with_palette(picture: &Picture, path: &Path, colors: usize) -> Result<()> {
    const FAILED: &str = "The PNG could not be saved.";
    let mut pixels = picture.image.to_rgba8();
    let (palette, indexes) = match exact_palette(&pixels, colors) {
        Some(exact) => exact,
        None => {
            let colors = Palette(color_quant::NeuQuant::new(3, colors, &pixels));
            imageops::colorops::dither(&mut pixels, &colors);
            let indexes = pixels.pixels().map(|p| colors.index_of(p) as u8).collect();
            (colors.0.color_map_rgba().as_chunks().0.to_vec(), indexes)
        }
    };
    let mut info = png::Info::with_size(pixels.width(), pixels.height());
    info.color_type = png::ColorType::Indexed;
    info.bit_depth = png::BitDepth::Eight;
    info.palette = Some(palette.iter().flat_map(|c| [c[0], c[1], c[2]]).collect::<Vec<u8>>().into());
    info.trns = palette.iter().any(|c| c[3] < 255).then(|| palette.iter().map(|c| c[3]).collect::<Vec<u8>>().into());
    info.icc_profile = picture.icc.as_deref().map(Into::into);
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::with_info(&mut bytes, info).or_fail(FAILED)?;
    encoder.set_compression(png::Compression::High);
    encoder.set_filter(png::Filter::NoFilter);
    let mut writer = encoder.write_header().or_fail(FAILED)?;
    writer.write_image_data(&indexes).or_fail(FAILED)?;
    writer.finish().or_fail(FAILED)?;
    Ok(std::fs::write(path, bytes)?)
}

struct Palette(color_quant::NeuQuant);

impl ColorMap for Palette {
    type Color = Rgba<u8>;

    fn index_of(&self, color: &Rgba<u8>) -> usize {
        self.0.index_of(&color.0)
    }

    fn map_color(&self, color: &mut Rgba<u8>) {
        self.0.map_pixel(&mut color.0);
    }
}

/// Logos and screenshots often have few colors. Then nothing has to change at all.
fn exact_palette(pixels: &RgbaImage, limit: usize) -> Option<(Vec<[u8; 4]>, Vec<u8>)> {
    let mut known = HashMap::new();
    let mut palette = Vec::new();
    let mut indexes = Vec::with_capacity(pixels.len() / 4);
    for pixel in pixels.pixels() {
        let index = *known.entry(pixel.0).or_insert_with(|| {
            palette.push(pixel.0);
            palette.len() - 1
        });
        if index >= limit {
            return None;
        }
        indexes.push(index as u8);
    }
    Some((palette, indexes))
}

fn convert(ctx: &Ctx) -> Result<Outcome> {
    let format = ctx.values.str("format");
    let animated = is_animated(ctx.input());
    let picture = open(ctx, ctx.input())?;
    let out = ctx.output(ctx.input(), "", format)?;
    save(ctx, &picture, &out.path, format, ctx.values.int("quality") as u8)?;
    let outcome = Outcome::file(out.commit()?);
    Ok(if animated { outcome.with_note("This picture is animated. Only the first frame was saved.") } else { outcome })
}

fn resize(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    edit(ctx, "resized", |image| {
        let (w, h) = (f64::from(image.width()), f64::from(image.height()));
        let (w, h) = match v.str("by") {
            "exact" => (v.num("width"), v.num("height")),
            by => {
                let factor = if by == "percent" { v.num("percent") / 100.0 } else { v.num("side") / w.max(h) };
                (w * factor, h * factor)
            }
        };
        check_size(w, h)?;
        Ok(scale(image, w.round().max(1.0) as u32, h.round().max(1.0) as u32))
    })
}

/// Resizes without dark edges around transparent parts: invisible pixels have a color too, and it
/// must not mix with the visible ones.
fn scale(image: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    if !image.color().has_alpha() {
        return image.resize_exact(width, height, Resample::Lanczos3);
    }
    let mut pixels = image.to_rgba32f();
    for p in pixels.pixels_mut() {
        let alpha = p.0[3];
        p.0[..3].iter_mut().for_each(|c| *c *= alpha);
    }
    let mut pixels = imageops::resize(&pixels, width, height, Resample::Lanczos3);
    for p in pixels.pixels_mut() {
        let alpha = p.0[3].clamp(0.0, 1.0);
        p.0[3] = alpha;
        p.0[..3].iter_mut().for_each(|c| *c = if alpha > 0.0 { (*c / alpha).clamp(0.0, 1.0) } else { 0.0 });
    }
    DynamicImage::ImageRgba8(DynamicImage::ImageRgba32F(pixels).to_rgba8())
}

fn crop(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    edit(ctx, "cropped", |image| {
        let (width, height) = image.dimensions();
        let ratio = v.str("shape").split_once(':').and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?));
        let (x, y, w, h) = match ratio {
            Some(ratio) => {
                let w = f64::from(width).min(f64::from(height) * ratio).round().max(1.0) as u32;
                let h = f64::from(height).min(f64::from(width) / ratio).round().max(1.0) as u32;
                ((width - w) / 2, (height - h) / 2, w, h)
            }
            None => (v.int("x"), v.int("y"), v.int("w"), v.int("h")),
        };
        if x + w > width || y + h > height {
            return Err(Error::new(format!("That area is outside the picture, which is {width} × {height} px.")));
        }
        Ok(image.crop_imm(x, y, w, h))
    })
}

fn rotate(ctx: &Ctx) -> Result<Outcome> {
    let turn = ctx.values.str("turn");
    edit(ctx, "rotated", |image| {
        Ok(match turn {
            "right" => image.rotate90(),
            "left" => image.rotate270(),
            "half" => image.rotate180(),
            "mirror" => image.fliph(),
            _ => image.flipv(),
        })
    })
}

/// Drops everything that isn't needed to show the picture, without re-encoding it.
fn remove_metadata(ctx: &Ctx) -> Result<Outcome> {
    let bytes = std::fs::read(ctx.input())?;
    let orientation = ImageReader::new(Cursor::new(&bytes))
        .with_guessed_format()?
        .into_decoder()
        .or_fail(UNREADABLE)?
        .orientation()
        .unwrap_or(Orientation::NoTransforms);
    if bytes.starts_with(&[0xff, 0xd8]) && jpeg_length(&bytes).is_none() {
        ctx.warn(INCOMPLETE);
    }
    let cleaned = clean(&bytes, orientation)?;
    let out = ctx.output(ctx.input(), "no metadata", &extension(ctx.input()))?;
    std::fs::write(&out.path, cleaned)?;
    Ok(Outcome::file(out.commit()?))
}

fn clean(bytes: &[u8], orientation: Orientation) -> Result<Vec<u8>> {
    match image::guess_format(bytes).or_fail(UNREADABLE)? {
        ImageFormat::Jpeg => clean_jpeg(bytes, orientation),
        ImageFormat::Png => clean_png(bytes, orientation),
        ImageFormat::WebP => clean_webp(bytes, orientation),
        _ => Err(Error::new("Only JPG, PNG and WebP pictures are supported. Convert this one first.")),
    }
}

/// The smallest possible EXIF block: only "this picture is rotated". Without it, phone photos
/// would lie on their side.
fn rotation_only(orientation: Orientation) -> Option<Vec<u8>> {
    let value = orientation.to_exif();
    (value > 1).then(|| {
        let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        exif.extend([value, 0, 0, 0, 0, 0, 0]);
        exif
    })
}

/// Where the picture really ends, or `None` if the end is missing. Phones append a short video or a
/// second photo after that point, with its own location data.
fn jpeg_length(bytes: &[u8]) -> Option<usize> {
    let mut at = 2;
    loop {
        let &[mark, kind] = bytes.get(at..at + 2)? else { return None };
        at += match (mark, kind) {
            (0xff, 0xd9) => return Some(at + 2),
            // Fill bytes, escaped data and restart marks stand alone.
            (0xff, 0xff) => 1,
            (0xff, 0x00 | 0x01 | 0xd0..=0xd8) => 2,
            (0xff, _) => {
                let size = bytes.get(at + 2..at + 4)?;
                2 + usize::from(u16::from_be_bytes([size[0], size[1]]))
            }
            _ => 1,
        };
    }
}

fn clean_jpeg(bytes: &[u8], orientation: Orientation) -> Result<Vec<u8>> {
    use img_parts::jpeg::{Jpeg, JpegSegment, markers};
    let end = jpeg_length(bytes).unwrap_or(bytes.len());
    let mut jpeg = Jpeg::from_bytes(bytes[..end].to_vec().into()).or_fail(UNREADABLE)?;
    for segment in jpeg.segments_mut().iter_mut().filter(|s| s.marker() == markers::APP0 && s.contents().starts_with(b"JFIF\0")) {
        // This header can hold a small copy of the picture. Keep the header, say "no copy".
        if let Some(header) = segment.contents().get(..12) {
            *segment = JpegSegment::new_with_contents(markers::APP0, [header, &[0, 0]].concat().into());
        }
    }
    jpeg.segments_mut().retain(|segment| match segment.marker() {
        markers::APP0 => segment.contents().starts_with(b"JFIF\0"),
        markers::APP2 => segment.contents().starts_with(b"ICC_PROFILE\0"),
        // Adobe's marker says how the colors are stored.
        markers::APP14 => segment.contents().starts_with(b"Adobe"),
        markers::APP1..=markers::APP15 | markers::COM => false,
        _ => true,
    });
    if let Some(exif) = rotation_only(orientation) {
        let at = usize::from(jpeg.segments().first().is_some_and(|s| s.marker() == markers::APP0));
        jpeg.segments_mut().insert(at, JpegSegment::new_with_contents(markers::APP1, [b"Exif\0\0".as_slice(), &exif].concat().into()));
    }
    Ok(jpeg.encoder().bytes().to_vec())
}

fn clean_png(bytes: &[u8], orientation: Orientation) -> Result<Vec<u8>> {
    use img_parts::png::{Png, PngChunk};
    const KEEP: &[&[u8; 4]] = &[
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"iCCP", b"sRGB", b"gAMA", b"cHRM", b"cICP", b"sBIT", b"pHYs", b"bKGD", b"acTL", b"fcTL",
        b"fdAT",
    ];
    let mut png = Png::from_bytes(bytes.to_vec().into()).or_fail(UNREADABLE)?;
    png.chunks_mut().retain(|chunk| KEEP.contains(&&chunk.kind()));
    if let Some(exif) = rotation_only(orientation) {
        png.chunks_mut().insert(1, PngChunk::new(*b"eXIf", exif.into()));
    }
    Ok(png.encoder().bytes().to_vec())
}

fn clean_webp(bytes: &[u8], orientation: Orientation) -> Result<Vec<u8>> {
    use img_parts::ImageEXIF;
    let mut webp = img_parts::webp::WebP::from_bytes(bytes.to_vec().into()).or_fail(UNREADABLE)?;
    webp.chunks_mut().retain(|chunk| matches!(&chunk.id(), b"VP8X" | b"VP8 " | b"VP8L" | b"ALPH" | b"ICCP" | b"ANIM" | b"ANMF"));
    webp.set_exif(rotation_only(orientation).map(Into::into));
    let mut bytes = webp.encoder().bytes().to_vec();
    // The header announces which extras follow. Say that there is no XMP any more.
    if bytes.get(12..16) == Some(b"VP8X") {
        bytes[20] &= !0x04;
    }
    Ok(bytes)
}

fn to_gif(ctx: &Ctx) -> Result<Outcome> {
    let scratch = ctx.scratch()?;
    let mut canvas = (0, 0);
    for (i, path) in ctx.inputs.iter().enumerate() {
        ctx.progress(0.7 * i as f64 / ctx.inputs.len() as f64);
        let image = open(ctx, path)?.image;
        if i == 0 {
            let width = ctx.values.int("width").min(image.width());
            canvas = (width, (u64::from(image.height()) * u64::from(width) / u64::from(image.width())).max(1) as u32);
        }
        let fit = (f64::from(canvas.0) / f64::from(image.width())).min(f64::from(canvas.1) / f64::from(image.height()));
        let side = |size: u32, limit: u32| ((f64::from(size) * fit).round() as u32).clamp(1, limit);
        let small = scale(&image, side(image.width(), canvas.0), side(image.height(), canvas.1)).to_rgba8();
        let mut frame = RgbaImage::from_pixel(canvas.0, canvas.1, Rgba([255; 4]));
        imageops::overlay(&mut frame, &small, i64::from((canvas.0 - small.width()) / 2), i64::from((canvas.1 - small.height()) / 2));
        frame.save(scratch.path.join(format!("{i:05}.png"))).or_fail("A picture could not be prepared.")?;
    }
    let out = ctx.output(ctx.input(), "animated", "gif")?;
    let args = args![
        "-framerate",
        &format!("1/{}", ctx.values.num("seconds")),
        "-i",
        "%05d.png",
        "-filter_complex",
        "split[a][b];[a]palettegen=reserve_transparent=0[p];[b][p]paletteuse",
        "-loop",
        "0",
        &out.path
    ];
    ctx.ffmpeg_in(&scratch.path, args, None)?;
    Ok(Outcome::file(out.commit()?))
}

fn read_text(ctx: &Ctx) -> Result<Outcome> {
    let picture = open(ctx, ctx.input())?;
    let text = recognize(&picture.image, ctx.values.str("language"))?;
    if text.trim().is_empty() {
        return Ok(Outcome::note("No text was found in this picture."));
    }
    let out: Pending = ctx.output(ctx.input(), "text", "txt")?;
    std::fs::write(&out.path, &text)?;
    Ok(Outcome { files: vec![out.commit()?], text: Some(text), ..Outcome::default() })
}

fn recognize(image: &DynamicImage, language: &str) -> Result<String> {
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;
    const FAILED: &str = "The text recognition of Windows could not read this picture.";

    let engine = if language.is_empty() {
        OcrEngine::TryCreateFromUserProfileLanguages()
    } else {
        Language::CreateLanguage(&language.into()).and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
    };
    let engine = engine.map_err(|e| {
        let installed: Vec<String> = OcrEngine::AvailableRecognizerLanguages()
            .map(|list| list.into_iter().filter_map(|l| Some(l.LanguageTag().ok()?.to_string())).collect())
            .unwrap_or_default();
        let hint = if installed.is_empty() { "none".into() } else { installed.join(", ") };
        Error::new(format!("Windows can't read this language yet. Add it in Windows Settings under Time & language. Installed now: {hint}."))
            .detail(e)
    })?;
    let limit = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let image = on_white(image);
    let image = if image.width().max(image.height()) > limit { image.resize(limit, limit, Resample::Triangle) } else { image };
    let gray = image.to_luma8();
    let read = || -> windows::core::Result<String> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(gray.as_raw())?;
        let bitmap =
            SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, gray.width() as i32, gray.height() as i32)?;
        let lines = engine.RecognizeAsync(&bitmap)?.join()?.Lines()?;
        Ok(lines.into_iter().filter_map(|line| Some(line.Text().ok()?.to_string())).collect::<Vec<_>>().join("\n"))
    };
    read().or_fail(FAILED)
}

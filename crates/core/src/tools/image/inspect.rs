//! Tools that only look at a picture.

use std::io::Cursor;
use std::path::Path;

use image::metadata::Orientation;
use image::{ImageDecoder, ImageFormat, ImageReader};
use moxcms::{ColorProfile, ProfileText};

use super::{FILES, UNREADABLE, clean, in_profile, is_animated, jpeg_length, open, open_with_ffmpeg, tiff_pages};
use crate::Result;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::{Outcome, Tool, number};
use crate::tools::{extension, size_text};

pub const COLORS: Tool = super::tool(
    "picture-colors",
    "Picture colors",
    "Get the main colors of a picture as HEX and RGB codes.",
    FILES,
    &[number("count", "How many at most", 6.0, [1.0, 20.0, 1.0], "")],
    main_colors,
);

pub const INFO: Tool =
    super::tool("pictures-info", "Picture info", "See the size, format, camera, date and whether a photo gives away its location.", FILES, &[], info);

fn main_colors(ctx: &Ctx) -> Result<Outcome> {
    let pixels = in_profile(open(ctx, ctx.input())?, None).to_rgba8();
    // Count similar pixels together: 32 steps per channel, with their sum to get the exact average.
    let mut groups = vec![[0u64; 4]; 1 << 15];
    for [r, g, b, _] in pixels.pixels().map(|p| p.0).filter(|p| p[3] >= 128) {
        let group = &mut groups[usize::from(r >> 3) << 10 | usize::from(g >> 3) << 5 | usize::from(b >> 3)];
        for (sum, value) in group.iter_mut().zip([1, r.into(), g.into(), b.into()]) {
            *sum += value;
        }
    }
    groups.retain(|group| group[0] > 0);
    groups.sort_by_key(|group| std::cmp::Reverse(group[0]));
    let total: u64 = groups.iter().map(|group| group[0]).sum();
    // The most common shade stands for all shades close to it.
    let mut colors: Vec<([u8; 3], u64)> = Vec::new();
    for [count, r, g, b] in groups {
        let color = [r, g, b].map(|sum| ((sum + count / 2) / count) as u8);
        match colors.iter_mut().find(|(known, _)| difference(*known, color) < 70.0) {
            Some((_, sum)) => *sum += count,
            None => colors.push((color, count)),
        }
    }
    colors.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    // Smooth edges between two colors make traces of others.
    colors.retain(|(_, count)| count * 200 >= total);
    colors.truncate(ctx.values.int("count") as usize);
    if colors.is_empty() {
        return Ok(Outcome::note("This picture is completely transparent, so it has no colors."));
    }
    let lines: Vec<String> = colors
        .iter()
        .map(|([r, g, b], count)| format!("#{r:02X}{g:02X}{b:02X}  rgb({r}, {g}, {b})  {:.0}%", *count as f64 * 100.0 / total as f64))
        .collect();
    Ok(Outcome { preview: Some(swatches(&colors)), ..Outcome::text(lines.join("\n")) })
}

/// How different two colors look, from 0 to about 765. The eye is most sensitive to green, and
/// more to red in warm colors and to blue in cold ones.
fn difference(a: [u8; 3], b: [u8; 3]) -> f64 {
    let warm = (f64::from(a[0]) + f64::from(b[0])) / 512.0;
    let square = |i: usize| (f64::from(a[i]) - f64::from(b[i])).powi(2);
    ((2.0 + warm) * square(0) + 4.0 * square(1) + (3.0 - warm) * square(2)).sqrt()
}

fn swatches(colors: &[([u8; 3], u64)]) -> String {
    const SIDE: usize = 96;
    let tiles: String = colors
        .iter()
        .enumerate()
        .map(|(i, ([r, g, b], _))| {
            let bright = 299 * u32::from(*r) + 587 * u32::from(*g) + 114 * u32::from(*b) > 140_000;
            let (hex, ink) = (format!("#{r:02X}{g:02X}{b:02X}"), if bright { "#000" } else { "#FFF" });
            let (x, y) = (i % 6 * SIDE, i / 6 * SIDE);
            format!(
                r#"<rect x="{x}" y="{y}" width="{SIDE}" height="{SIDE}" fill="{hex}"/><text x="{}" y="{}" fill="{ink}">{hex}</text>"#,
                x + SIDE / 2,
                y + SIDE - 12
            )
        })
        .collect();
    let (width, height) = (colors.len().min(6) * SIDE, colors.len().div_ceil(6) * SIDE);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="Segoe UI, sans-serif" font-size="14" text-anchor="middle">{tiles}</svg>"#
    )
}

fn info(ctx: &Ctx) -> Result<Outcome> {
    let path = ctx.input();
    let bytes = std::fs::read(path)?;
    let mut lines = vec![format!("File: {}", path.file_name().unwrap_or_default().to_string_lossy())];
    let mut add = |name: &str, value: String| lines.push(format!("{name}: {value}"));

    // HEIC and AVIF are both boxes that start with their kind.
    let boxed = bytes.get(4..8) == Some(b"ftyp");
    let (size, bits, transparent, icc, exif) = if boxed {
        let picture = open_with_ffmpeg(ctx, path)?;
        let color = picture.image.color();
        let bits = color.bits_per_pixel() / u16::from(color.channel_count());
        ((picture.image.width(), picture.image.height()), bits, color.has_alpha(), picture.icc, find_exif(&bytes).map(<[u8]>::to_vec))
    } else {
        let mut decoder = ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?.into_decoder().or_fail(UNREADABLE)?;
        let color = decoder.original_color_type();
        let (width, height) = decoder.dimensions();
        let turned = decoder
            .orientation()
            .is_ok_and(|o| matches!(o, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH));
        let exif = if tiff_pages(&bytes).is_empty() { decoder.exif_metadata().ok().flatten() } else { Some(bytes.clone()) };
        let size = if turned { (height, width) } else { (width, height) };
        let bits = color.bits_per_pixel() / u16::from(color.channel_count());
        (size, bits, decoder.color_type().has_alpha(), decoder.icc_profile().ok().flatten(), exif)
    };
    add("Format", format_name(path, &bytes, boxed));
    add("Size", format!("{} × {} px, {:.1} megapixels", size.0, size.1, f64::from(size.0) * f64::from(size.1) / 1e6));
    add("File size", size_text(bytes.len() as u64));
    add("Colors", format!("{bits} bits per channel{}", if transparent { ", can be transparent" } else { "" }));
    add("Color profile", icc.map_or("none, so apps show it as sRGB".into(), |icc| profile_name(&icc)));
    match tiff_pages(&bytes).len() {
        0 | 1 => {}
        pages => add("Pages", pages.to_string()),
    }
    if is_animated(path) {
        add("Animated", "yes".into());
    }

    let exif = exif.or_else(|| exif_anywhere(&bytes));
    let exif = exif.as_deref().map(|exif| exif.strip_prefix(b"Exif\0\0").unwrap_or(exif)).and_then(Exif::new);
    let read = |inside: Option<u16>, tag: u16| exif.as_ref().and_then(|exif| exif.text(exif.directory(inside)?, tag));
    let camera = match (read(None, 0x010f), read(None, 0x0110)) {
        // Many models already start with the name of the maker.
        (Some(maker), Some(model)) if !model.to_lowercase().starts_with(&maker.to_lowercase()) => Some(format!("{maker} {model}")),
        (maker, model) => model.or(maker),
    };
    add("Camera", camera.unwrap_or("not stored".into()));
    // Stored as 2026:05:03 14:22:10.
    let date = |inside, tag| read(inside, tag).map(|date| date.replacen(':', "-", 2));
    add("Taken", date(Some(PHOTO), 0x9003).unwrap_or("not stored".into()));
    if let Some(date) = date(None, 0x0132) {
        add("Last changed", date);
    }
    let details = [("Software", None, 0x0131), ("Author", None, 0x013b), ("Copyright", None, 0x8298), ("Description", None, 0x010e)];
    for (name, inside, tag) in details.into_iter().chain([("Lens", Some(PHOTO), 0xa434), ("Camera serial number", Some(PHOTO), 0xa431)]) {
        if let Some(value) = read(inside, tag) {
            add(name, value);
        }
    }
    let located = exif.as_ref().is_some_and(|exif| exif.directory(Some(GPS)).is_some_and(|gps| exif.entry(gps, 0x0002).is_some()));
    // Editing programs keep a second copy of the details as text.
    let located = located || bytes.windows(16).any(|w| w == b"exif:GPSLatitude");
    let answer = match (located, has_packed_details(&bytes)) {
        (true, _) => "YES, this file says where it was taken",
        (false, true) => "not known, because some details are packed in a way this tool can't read. Remove metadata takes them out",
        (false, false) => "none found",
    };
    add("Location (GPS)", answer.into());

    if let Some(end) = jpeg_length(&bytes).filter(|end| bytes.starts_with(&[0xff, 0xd8]) && *end < bytes.len()) {
        add("After the picture", format!("{} of other data, often a short video", size_text((bytes.len() - end) as u64)));
    }
    let hidden = clean(&bytes, Orientation::NoTransforms).map(|clean| bytes.len().saturating_sub(clean.len()));
    add(
        "Remove metadata",
        match hidden {
            Ok(0) => "nothing to take out".into(),
            Ok(size) => format!("would take out {} of details that aren't needed to show the picture", size_text(size as u64)),
            Err(_) => "works with JPG, PNG and WebP only, so convert this picture first".into(),
        },
    );
    Ok(Outcome::text(lines.join("\n")))
}

/// Some programs store the camera details behind the picture, where the decoder doesn't look.
fn exif_anywhere(bytes: &[u8]) -> Option<Vec<u8>> {
    use img_parts::ImageEXIF;
    let file = || bytes.to_vec().into();
    let png = img_parts::png::Png::from_bytes(file()).ok().and_then(|png| png.exif());
    png.or_else(|| img_parts::webp::WebP::from_bytes(file()).ok()?.exif()).map(|exif| exif.to_vec())
}

/// PNG files can hold compressed text, and ImageMagick writes camera details as numbers in text.
fn has_packed_details(bytes: &[u8]) -> bool {
    let Ok(png) = img_parts::png::Png::from_bytes(bytes.to_vec().into()) else { return false };
    png.chunks().iter().any(|chunk| {
        let text = chunk.contents();
        // After the name of an international text and its end mark follows 1 if it is compressed.
        let is_compressed = || text.iter().position(|b| *b == 0).is_some_and(|end| text.get(end + 1) == Some(&1));
        chunk.kind() == *b"zTXt"
            || (chunk.kind() == *b"iTXt" && is_compressed())
            || (chunk.kind() == *b"tEXt" && text.starts_with(b"Raw profile type"))
    })
}

fn format_name(path: &Path, bytes: &[u8], boxed: bool) -> String {
    let (name, endings): (&str, &[&str]) = match image::guess_format(bytes) {
        _ if boxed && bytes.get(8..11) == Some(b"avi") => ("AVIF", &["avif"]),
        _ if boxed => ("HEIC", &["heic", "heif"]),
        Ok(ImageFormat::Jpeg) => ("JPG", &["jpg", "jpeg"]),
        Ok(ImageFormat::Png) => ("PNG", &["png"]),
        Ok(ImageFormat::WebP) => ("WebP", &["webp"]),
        Ok(ImageFormat::Gif) => ("GIF", &["gif"]),
        Ok(ImageFormat::Tiff) => ("TIFF", &["tif", "tiff"]),
        _ => ("BMP", &["bmp"]),
    };
    let ending = extension(path);
    if endings.contains(&ending.as_str()) { name.into() } else { format!("{name}, although the name ends in .{ending}") }
}

fn profile_name(icc: &[u8]) -> String {
    let name = match ColorProfile::new_from_slice(icc).ok().and_then(|profile| profile.description) {
        Some(ProfileText::PlainString(name)) => name,
        Some(ProfileText::Localizable(names)) => names.into_iter().next().map(|name| name.value).unwrap_or_default(),
        Some(ProfileText::Description(name)) => name.ascii_string,
        None => String::new(),
    };
    let name = name.trim_matches(['\0', ' ']);
    if name.is_empty() { "unnamed".into() } else { name.into() }
}

/// HEIC and AVIF store the camera details somewhere between their boxes. They almost always start
/// with the same eight bytes.
fn find_exif(bytes: &[u8]) -> Option<&[u8]> {
    let start = bytes.windows(8).position(|w| w == b"II*\0\x08\0\0\0" || w == b"MM\0*\0\0\0\x08")?;
    Some(&bytes[start..])
}

/// The directories inside the camera details.
const PHOTO: u16 = 0x8769;
const GPS: u16 = 0x8825;

struct Exif<'a> {
    bytes: &'a [u8],
    little: bool,
}

impl<'a> Exif<'a> {
    fn new(bytes: &'a [u8]) -> Option<Self> {
        let little = match bytes.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self { bytes, little })
    }

    fn number(&self, at: usize, size: usize) -> Option<usize> {
        let bytes = self.bytes.get(at..at.checked_add(size)?)?.iter().map(|b| usize::from(*b));
        Some(if self.little { bytes.rev().fold(0, |n, b| n << 8 | b) } else { bytes.fold(0, |n, b| n << 8 | b) })
    }

    /// Where the main directory starts, or the one that the main directory points to.
    fn directory(&self, tag: Option<u16>) -> Option<usize> {
        let main = self.number(4, 4)?;
        tag.map_or(Some(main), |tag| self.number(self.entry(main, tag)? + 8, 4))
    }

    fn entry(&self, directory: usize, tag: u16) -> Option<usize> {
        let count = self.number(directory, 2)?;
        (0..count).map(|i| directory + 2 + i * 12).find(|at| self.number(*at, 2) == Some(tag.into()))
    }

    fn text(&self, directory: usize, tag: u16) -> Option<String> {
        const TEXT: usize = 2;
        let entry = self.entry(directory, tag)?;
        let size = self.number(entry + 4, 4)?;
        // Up to four letters fit into the entry itself.
        let start = if size <= 4 { entry + 8 } else { self.number(entry + 8, 4)? };
        let bytes = self.bytes.get(start..start.checked_add(size)?).filter(|_| self.number(entry + 2, 2) == Some(TEXT))?;
        let text = String::from_utf8_lossy(bytes);
        let line = text.trim_matches(['\0', ' ']).split_whitespace().collect::<Vec<_>>().join(" ");
        (!line.is_empty()).then_some(line)
    }
}

use std::path::Path;
use std::sync::OnceLock;

use krilla::geom::{Size, Transform};
use krilla::page::PageSettings;
use krilla::{Document, image::Image};
use pdfium_render::prelude::{PdfDocument, PdfRenderConfig, Pdfium};

use super::super::extension;
use super::super::image::{self as pictures, Picture};
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::output::Pending;
use crate::tool::Outcome;
use crate::{Error, Result};

pub fn from_images(ctx: &Ctx) -> Result<Outcome> {
    let page = match ctx.values.str("page") {
        "a4" => Size::from_wh(595.28, 841.89),
        "letter" => Size::from_wh(612.0, 792.0),
        _ => None,
    };
    let margin = ctx.values.num("margin") as f32 * 72.0 / 25.4;
    let mut document = Document::new();
    for (i, path) in ctx.inputs.iter().enumerate() {
        ctx.progress(i as f64 / ctx.inputs.len() as f64);
        pictures::open_pages(ctx, path, |picture| {
            let (w, h) = (picture.image.width() as f32, picture.image.height() as f32);
            let size = match page {
                // Turn the paper for wide pictures.
                Some(p) if w > h => Size::from_wh(p.height(), p.width()),
                Some(p) => Some(p),
                // PDF viewers limit pages to 14,400 points.
                None => {
                    let scale = 0.5_f32.min(14_400.0 / w.max(h));
                    Size::from_wh((w * scale).max(3.0), (h * scale).max(3.0))
                }
            };
            let size = size.or_fail("This picture has no size.")?;
            add_picture(ctx, &mut document, &picture, Some(path), size, if page.is_some() { margin } else { 0.0 }, 92)
        })?;
    }
    let out = ctx.output(ctx.input(), if ctx.inputs.len() > 1 { "and more" } else { "" }, "pdf")?;
    write(document, &out)?;
    Ok(Outcome::file(out.commit()?))
}

/// Adds a page with one centered picture.
pub fn add_picture(
    ctx: &Ctx,
    document: &mut Document,
    picture: &Picture,
    original: Option<&Path>,
    page: Size,
    margin: f32,
    quality: u8,
) -> Result<()> {
    const FAILED: &str = "A picture could not be put into the PDF.";
    let image = match original.and_then(untouched_jpeg) {
        Some(image) => image,
        None => {
            let scratch = ctx.scratch()?;
            let format = if picture.image.color().has_alpha() { "png" } else { "jpg" };
            let file = scratch.path.join("page");
            pictures::save(ctx, picture, &file, format, quality)?;
            let data = std::fs::read(&file)?.into();
            if format == "png" { Image::from_png(data, true) } else { Image::from_jpeg(data, true) }.or_fail(FAILED)?
        }
    };
    let (w, h) = (image.size().0 as f32, image.size().1 as f32);
    let (free_w, free_h) = ((page.width() - 2.0 * margin).max(1.0), (page.height() - 2.0 * margin).max(1.0));
    let scale = (free_w / w).min(free_h / h);
    let shown = Size::from_wh(w * scale, h * scale).or_fail(FAILED)?;
    let mut sheet = document.start_page_with(PageSettings::new(page));
    let mut surface = sheet.surface();
    surface.push_transform(&Transform::from_translate((page.width() - shown.width()) / 2.0, (page.height() - shown.height()) / 2.0));
    surface.draw_image(image, shown);
    surface.pop();
    surface.finish();
    sheet.finish();
    Ok(())
}

/// A JPG that needs no turning goes in as it is, without losing quality.
fn untouched_jpeg(path: &Path) -> Option<Image> {
    use image::ImageDecoder;
    if !matches!(extension(path).as_str(), "jpg" | "jpeg") {
        return None;
    }
    let mut decoder = image::ImageReader::open(path).ok()?.into_decoder().ok()?;
    let upright = decoder.orientation().ok()? == image::metadata::Orientation::NoTransforms;
    let rgb = decoder.original_color_type() == image::ExtendedColorType::Rgb8;
    if !upright || !rgb { None } else { Image::from_jpeg(std::fs::read(path).ok()?.into(), true).ok() }
}

pub fn to_images(ctx: &Ctx) -> Result<Outcome> {
    let format = ctx.values.str("format");
    let dpi: f32 = ctx.values.str("dpi").parse().unwrap_or(150.0);
    let folder = ctx.output_folder(ctx.input(), "pages")?;
    let count = render(ctx, Some(ctx.values.str("pages")), dpi, |page, _, picture| {
        pictures::save(ctx, &picture, &folder.path.join(format!("page {page:03}.{format}")), format, 90)
    })?;
    Ok(Outcome::file(folder.commit()?).with_note(format!("{count} pictures")))
}

/// Draws the chosen pages and hands them over one by one. Returns how many there were.
pub fn render(ctx: &Ctx, pages: Option<&str>, dpi: f32, mut each: impl FnMut(usize, Size, Picture) -> Result<()>) -> Result<usize> {
    const FAILED: &str = "A page could not be drawn.";
    with_pdf(ctx, |pdf| {
        let pages = super::parse_pages(pages.unwrap_or_default(), pdf.pages().len() as usize)?;
        for (i, number) in pages.iter().enumerate() {
            let page = pdf.pages().get(*number as i32 - 1).or_fail(FAILED)?;
            let (w, h) = (page.width().value, page.height().value);
            // Posters and plans would need gigabytes at full sharpness.
            let scale = (dpi / 72.0).min((100e6 / (w * h)).sqrt());
            let config = PdfRenderConfig::new().set_target_size((w * scale).round().max(1.0) as i32, (h * scale).round().max(1.0) as i32);
            let bitmap = page.render_with_config(&config).or_fail(FAILED)?;
            let pixels = image::RgbaImage::from_raw(bitmap.width() as u32, bitmap.height() as u32, bitmap.as_rgba_bytes()).or_fail(FAILED)?;
            let image = image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(pixels).into_rgb8());
            each(*number, Size::from_wh(w, h).or_fail(FAILED)?, Picture::new(image))?;
            ctx.progress((i + 1) as f64 / pages.len() as f64);
        }
        Ok(pages.len())
    })
}

pub fn to_text(ctx: &Ctx) -> Result<Outcome> {
    let text = with_pdf(ctx, |pdf| {
        let mut parts = Vec::new();
        for page in pdf.pages().iter() {
            let text = page.text().or_fail("The text could not be read.")?;
            parts.push(page_text(text.chars().iter().map(|c| c.unicode_value())));
        }
        Ok(parts.join("\n\n"))
    })?;
    if text.trim().is_empty() {
        return Ok(Outcome::note("This PDF has no text in it, so it is probably a scan. Use PDF to images, then Text from images."));
    }
    let out = ctx.output(ctx.input(), "text", "txt")?;
    std::fs::write(&out.path, &text)?;
    Ok(Outcome { files: vec![out.commit()?], text: Some(text), ..Outcome::default() })
}

/// Joins PDFium's characters. Its own "all text" function loses letters close to other text.
fn page_text(characters: impl Iterator<Item = u32>) -> String {
    let mut units: Vec<u16> = Vec::new();
    for value in characters {
        match char::from_u32(value) {
            // How PDFium marks a hyphen at the end of a line.
            Some('\u{2}') => units.push(u16::from(b'-')),
            Some(c) if c == '\n' || !c.is_control() => units.extend(c.encode_utf16(&mut [0; 2]).iter()),
            // Half of an emoji or rare letter. The other half follows.
            None => units.extend(u16::try_from(value)),
            Some(_) => {}
        }
    }
    let text = String::from_utf16_lossy(&units);
    text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_string()
}

pub fn with_pdf<T>(ctx: &Ctx, work: impl FnOnce(&PdfDocument) -> Result<T>) -> Result<T> {
    open(ctx, ctx.input(), work)
}

/// Opens a PDF with PDFium. The library is loaded once per worker process.
pub fn open<T>(ctx: &Ctx, path: &Path, work: impl FnOnce(&PdfDocument) -> Result<T>) -> Result<T> {
    static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
    let library = ctx.engines.path("pdfium.dll")?;
    let pdfium = PDFIUM
        .get_or_init(|| Pdfium::bind_to_library(library).map(Pdfium::new).map_err(|e| e.to_string()))
        .as_ref()
        .or_fail("The PDF engine could not start. Reinstall the app to fix this.")?;
    let document = pdfium.load_pdf_from_file(path, None).map_err(|e| {
        let detail = format!("{e:?}");
        let locked = detail.contains("Password");
        Error::new(if locked {
            "This PDF is locked with a password. Use the Remove password tool first."
        } else {
            "This file is damaged or not a real PDF."
        })
        .detail(detail)
    })?;
    work(&document)
}

pub fn write(document: Document, out: &Pending) -> Result<()> {
    Ok(std::fs::write(&out.path, finish(document)?)?)
}

pub fn finish(document: Document) -> Result<Vec<u8>> {
    document.finish().map_err(|e| Error::new("The PDF could not be written.").detail(format!("{e:?}")))
}

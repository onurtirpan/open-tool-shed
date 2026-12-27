use krilla::color::rgb;
use krilla::geom::{Size, Transform};
use krilla::page::PageSettings;
use krilla::surface::Surface;
use krilla::{Document, SerializeSettings};

use super::boxes::{PageBoxes, UNREADABLE};
use super::typeface::Typeface;
use super::view::finish;
use crate::Result;
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::Outcome;

pub fn watermark(ctx: &Ctx) -> Result<Outcome> {
    let label = ctx.values.str("label");
    let face = Typeface::for_text(label)?;
    let color = match ctx.values.str("color") {
        "red" => rgb::Color::new(200, 30, 30),
        "blue" => rgb::Color::new(30, 80, 190),
        "black" => rgb::Color::new(0, 0, 0),
        _ => rgb::Color::new(110, 110, 110),
    };
    let opacity = ctx.values.num("opacity") as f32 / 100.0;
    let place = ctx.values.str("place");
    overlay(ctx, "watermarked", finish, |surface, _, _, size| {
        let (w, h) = (size.width(), size.height());
        if place == "diagonal" {
            let length = w.hypot(h);
            let points = (0.7 * length / face.width(label, 1.0)).min(h / 4.0);
            let angle = -(h / w).atan().to_degrees();
            surface.push_transform(&Transform::from_translate(w / 2.0, h / 2.0));
            surface.push_transform(&Transform::from_rotate(angle));
            face.draw(surface, label, -face.width(label, points) / 2.0, points * 0.35, points, color, opacity);
            surface.pop();
            surface.pop();
        } else {
            let points = (0.9 * w / face.width(label, 1.0)).min(24.0);
            let y = if place == "top" { points * 1.6 } else { h - points };
            face.draw(surface, label, (w - face.width(label, points)) / 2.0, y, points, color, opacity);
        }
    })
}

pub fn number_pages(ctx: &Ctx) -> Result<Outcome> {
    let face = Typeface::for_text("Page 0123456789 of /")?;
    let (first, skip) = (ctx.values.int("start") as usize, ctx.values.on("skip"));
    let (style, place) = (ctx.values.str("style"), ctx.values.str("place"));
    overlay(ctx, "numbered", finish, |surface, index, count, size| {
        const POINTS: f32 = 10.0;
        const EDGE: f32 = 28.0;
        if skip && index == 0 {
            return;
        }
        let (n, last) = (first + index, first + count - 1);
        let label = match style {
            "of" => format!("{n} / {last}"),
            "page" => format!("Page {n}"),
            "page-of" => format!("Page {n} of {last}"),
            _ => n.to_string(),
        };
        let free = size.width() - face.width(&label, POINTS);
        let x = if place.ends_with("left") {
            EDGE
        } else if place.ends_with("right") {
            free - EDGE
        } else {
            free / 2.0
        };
        let y = if place.starts_with("top") { EDGE } else { size.height() - EDGE + POINTS * 0.7 };
        face.draw(surface, &label, x, y, POINTS, rgb::Color::new(40, 40, 40), 1.0);
    })
}

/// Draws one overlay page per PDF page and lays them on top with qpdf, which leaves the original
/// contents alone. `finish` turns the overlay pages into a PDF.
pub fn overlay(
    ctx: &Ctx,
    label: &str,
    finish: impl Fn(Document) -> Result<Vec<u8>>,
    mut draw: impl FnMut(&mut Surface, usize, usize, Size),
) -> Result<Outcome> {
    let scratch = ctx.scratch()?;
    let file = |name: &str| scratch.path.join(name);
    // qpdf aligns layers by the crop and trim boxes and cuts off what is outside. So these boxes are
    // set aside, the layer covers the whole sheet, and then they are put back.
    let flat = file("flat.pdf");
    ctx.qpdf(&args![ctx.input(), "--pages", ".", "1-z", "--", &flat], None)?;
    let pages = PageBoxes::read(ctx, &flat)?;
    let whole = file("whole.pdf");
    PageBoxes::write(ctx, &flat, &whole, pages.iter().map(|page| page.whole_sheet()).collect())?;

    // qpdf compresses them later. Until then `finish` can still change them.
    let mut document = Document::new_with(SerializeSettings { compress_content_streams: false, ..SerializeSettings::default() });
    for (index, boxes) in pages.iter().enumerate() {
        let (sheet, corner, visible) = boxes.layout().or_fail(UNREADABLE)?;
        let mut page = document.start_page_with(PageSettings::new(sheet));
        let mut surface = page.surface();
        surface.push_transform(&Transform::from_translate(corner.x, corner.y));
        draw(&mut surface, index, pages.len(), visible);
        surface.pop();
        surface.finish();
        page.finish();
    }
    let layer = file("layer.pdf");
    std::fs::write(&layer, finish(document)?)?;
    let marked = file("marked.pdf");
    ctx.qpdf(&args![&whole, "--overlay", &layer, "--", &marked], None)?;
    let out = ctx.output(ctx.input(), label, "pdf")?;
    PageBoxes::write(ctx, &marked, &out.path, pages.into_iter().map(|page| page.boxes).collect())?;
    Ok(Outcome::file(out.commit()?))
}

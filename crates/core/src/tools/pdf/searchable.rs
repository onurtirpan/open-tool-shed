use std::collections::HashMap;

use krilla::Document;
use krilla::color::rgb;
use krilla::geom::{Size, Transform};
use krilla::surface::Surface;
use pdfium_render::prelude::{PdfPage, PdfPageObject, PdfPageObjectCommon, PdfPageObjectsCommon, PdfPageTextRenderMode};

use super::marks::overlay;
use super::to_qpdf;
use super::typeface::Typeface;
use super::view::{finish, render, with_pdf};
use crate::Result;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::ocr::{self, Line, Reading};
use crate::tool::Outcome;

pub fn searchable(ctx: &Ctx) -> Result<Outcome> {
    let (scans, count) = with_pdf(ctx, |pdf| {
        let mut scans = Vec::new();
        for (i, page) in pdf.pages().iter().enumerate() {
            if is_scan(&page)? {
                scans.push(i + 1);
            }
        }
        Ok((scans, pdf.pages().len() as usize))
    })?;
    if scans.is_empty() {
        return Ok(Outcome::note("Every page already has text that can be searched and copied. Nothing was saved."));
    }
    let mut readings = HashMap::new();
    ctx.step(0.0, 0.9);
    render(ctx, Some(&to_qpdf(&scans)), 300.0, |number, _, picture| {
        let reading = ocr::recognize(&picture.image, ctx.values.str("language"))?;
        if !reading.lines.is_empty() {
            readings.insert(number, reading);
        }
        Ok(())
    })?;
    if readings.is_empty() {
        return Ok(Outcome::note("No text was found on the scanned pages. If they lie on their side, use Rotate PDF first."));
    }
    let letters = |reading: &Reading| {
        reading.lines.iter().flat_map(|l| &l.words).map(|w| w.text.chars().filter(|c| c.is_alphanumeric()).count()).sum::<usize>()
    };
    let doubtful = readings.values().filter(|reading| letters(reading) < 10).count();
    if doubtful > 0 {
        ctx.warn(format!("Very little text was found on {doubtful} of the scanned pages. If they lie on their side, use Rotate PDF first."));
    }
    ctx.step(0.9, 1.0);
    let mut faces = Vec::new();
    let outcome = overlay(ctx, "searchable", finish_hidden, |surface, index, _, size| {
        if let Some(reading) = readings.get(&(index + 1)) {
            write_over(surface, reading, size, &mut faces);
        }
    })?;
    if scans.len() < count {
        ctx.note(format!("{} of {count} pages already had text and were left as they are.", count - scans.len()));
    }
    if readings.len() < scans.len() {
        ctx.note(format!("No text was found on {} of the scanned pages.", scans.len() - readings.len()));
    }
    Ok(outcome)
}

/// Scanners and courts stamp a line of real text on pages that are otherwise only a picture.
fn is_scan(page: &PdfPage) -> Result<bool> {
    const STAMP: usize = 300;
    let text = page.text().or_fail("The text could not be read.")?;
    let letters = text.chars().iter().filter_map(|c| c.unicode_char()).filter(|c| !c.is_whitespace() && !c.is_control()).count();
    // Invisible text is what a tool like this one adds.
    if text.chars().iter().any(|c| matches!(c.render_mode(), Ok(PdfPageTextRenderMode::Invisible))) {
        return Ok(false);
    }
    let sheet = page.width().value * page.height().value;
    let covers_most = |object: PdfPageObject| {
        // Programs that add the stamp often wrap up the old page as one object.
        let is_picture = match &object {
            PdfPageObject::Image(_) => true,
            PdfPageObject::XObjectForm(wrapped) => wrapped.iter().any(|inner| matches!(inner, PdfPageObject::Image(_))),
            _ => false,
        };
        is_picture && object.bounds().is_ok_and(|b| b.width().value * b.height().value > 0.6 * sheet)
    };
    Ok(letters == 0 || (letters < STAMP && page.objects().iter().any(covers_most)))
}

/// Writes every word where it was read.
fn write_over(surface: &mut Surface, reading: &Reading, size: Size, faces: &mut Vec<Typeface>) {
    surface.push_transform(&Transform::from_scale(size.width() / reading.width, size.height() / reading.height));
    surface.push_transform(&Transform::from_rotate_at(reading.angle, reading.width / 2.0, reading.height / 2.0));
    for line in &reading.lines {
        write_line(surface, line, faces);
    }
    surface.pop();
    surface.pop();
}

fn write_line(surface: &mut Surface, line: &Line, faces: &mut Vec<Typeface>) {
    let words: Vec<_> = line.words.iter().filter_map(|word| Some((word, face_for(&word.text, faces)?))).collect();
    // Letters like "a" and "g" have different heights, so size and base line come from the whole line.
    let (mut top, mut bottom, mut below, mut above) = (f32::MAX, f32::MIN, 0.0_f32, 0.0_f32);
    for (word, face) in &words {
        let (low, high) = faces[*face].ink(&word.text);
        (top, bottom) = (top.min(word.y), bottom.max(word.y + word.height));
        (below, above) = (below.min(low), above.max(high));
    }
    // A line of nothing but dashes would get giant letters.
    let points = (bottom - top) / (above - below).max(0.4);
    for (word, face) in words {
        let face = &faces[face];
        let stretch = word.width / face.width(&word.text, points);
        if !stretch.is_finite() || stretch <= 0.0 {
            continue;
        }
        surface.push_transform(&Transform::from_translate(word.x, bottom + below * points));
        surface.push_transform(&Transform::from_scale(stretch, 1.0));
        face.draw(surface, &word.text, 0.0, 0.0, points, rgb::Color::black(), 1.0);
        surface.pop();
        surface.pop();
    }
}

/// The position of a font in `faces` that has these letters. Fonts are big, so each is loaded once.
fn face_for(text: &str, faces: &mut Vec<Typeface>) -> Option<usize> {
    faces.iter().position(|face| face.covers(text)).or_else(|| {
        faces.push(Typeface::for_text(text).ok()?);
        Some(faces.len() - 1)
    })
}

/// krilla can't write text without ink, only text with "0 Tr", which means filled letters. "3 Tr"
/// means no ink, and is just as long, so nothing in the file moves.
fn finish_hidden(document: Document) -> Result<Vec<u8>> {
    const FILLED: &[u8] = b"BT 0 Tr/";
    let mut pdf = finish(document)?;
    for at in 0..pdf.len().saturating_sub(FILLED.len()) {
        if pdf[at..].starts_with(FILLED) {
            pdf[at + 3] = b'3';
        }
    }
    Ok(pdf)
}

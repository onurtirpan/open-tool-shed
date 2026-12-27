use std::path::Path;

use pdfium_render::prelude::{PdfPageAnnotation, PdfPageAnnotationCommon, PdfPagePaperSize, PdfPoints, PdfRenderConfig};
use serde_json::{Map, Value, json};

use super::boxes::{UNREADABLE, objects, page_objects, update};
use super::view::{open, with_pdf};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::Outcome;
use crate::{Error, Result};

const FAILED: &str = "The PDF could not be written.";

pub fn flatten(ctx: &Ctx) -> Result<Outcome> {
    let out = ctx.output(ctx.input(), "flattened", "pdf")?;
    if !flatten_to(ctx, &out.path)? {
        return Ok(Outcome::note("This PDF has no form fields or notes. Nothing was saved."));
    }
    Ok(Outcome::file(out.commit()?))
}

/// Makes form entries and notes a part of the pages. Returns false, and writes nothing, if there are none.
fn flatten_to(ctx: &Ctx, to: &Path) -> Result<bool> {
    let scratch = ctx.scratch()?;
    let drawn = scratch.path.join("drawn.pdf");
    // Many programs save only the text of a field, not how it looks. qpdf would drop such fields or
    // turn "ş" into "?". PDFium adds the missing looks when it draws a page.
    let found = with_pdf(ctx, |pdf| {
        let mut found = false;
        for page in pdf.pages().iter() {
            for note in page.annotations().iter() {
                found |= !matches!(note, PdfPageAnnotation::Link(_) | PdfPageAnnotation::Popup(_));
                let shows_its_text = matches!(note, PdfPageAnnotation::FreeText(_) | PdfPageAnnotation::Widget(_) | PdfPageAnnotation::Link(_));
                if !shows_its_text && note.contents().is_some_and(|text| !text.trim().is_empty()) {
                    ctx.warn("Comments stay visible as marks or icons, but the text inside them is gone. Keep the original.");
                }
            }
            page.render_with_config(&PdfRenderConfig::new().set_target_size(50, 50)).or_fail(UNREADABLE)?;
        }
        if found {
            std::fs::write(&drawn, pdf.save_to_bytes().or_fail(FAILED)?)?;
        }
        Ok(found)
    })?;
    if found {
        let mut changes = looks_are_ready(ctx, &drawn)?;
        changes.extend(without_unseen(ctx, &drawn)?);
        update(ctx, &drawn, changes, &["--flatten-annotations=all"], to)?;
        check_letters(ctx, &drawn, to)?;
    }
    Ok(found)
}

/// Takes notes off the pages that nobody sees. qpdf would leave the windows of comments behind, with
/// the text and attached files in them, and would print fields that are never shown.
fn without_unseen(ctx: &Ctx, pdf: &Path) -> Result<Map<String, Value>> {
    const NEVER_SHOWN: u64 = 32;
    const PRINTED: u64 = 4;
    let is_reference = |value: &Value| value.as_str().is_some_and(|text| text.ends_with(" R"));
    let all = |numbers: &[String]| if numbers.is_empty() { Ok(Value::Null) } else { objects(ctx, pdf, numbers) };
    let names = |list: &[Value]| list.iter().filter(|v| is_reference(v)).filter_map(|v| Some(v.as_str()?.to_string())).collect::<Vec<_>>();

    let pages = page_objects(ctx, pdf)?;
    // The list of notes can be a part of the page or an object of its own.
    let lists: Vec<Value> = pages.iter().filter_map(|(_, page)| page.get("/Annots").cloned()).collect();
    let own_lists = all(&names(&lists))?;
    let read = |list: &Value| match list.as_str() {
        Some(number) => own_lists[format!("obj:{number}")]["value"].as_array().cloned().unwrap_or_default(),
        None => list.as_array().cloned().unwrap_or_default(),
    };
    let notes = all(&names(&lists.iter().flat_map(read).collect::<Vec<_>>()))?;
    let is_unseen = |note: &Value| {
        let note = note.as_str().map_or(note, |number| &notes[format!("obj:{number}")]["value"]);
        let flags = note["/F"].as_u64().unwrap_or(0);
        note["/Subtype"] == "/Popup" || (flags & NEVER_SHOWN != 0 && flags & PRINTED == 0)
    };
    if notes.as_object().into_iter().flatten().any(|(_, note)| note["value"]["/Subtype"] == "/FileAttachment") {
        ctx.warn("Files attached to the pages are not kept. Keep the original.");
    }
    let mut changes = Map::new();
    for (number, mut page) in pages {
        let Some(list) = page.get("/Annots").map(read) else { continue };
        let kept: Vec<Value> = list.iter().filter(|note| !is_unseen(note)).cloned().collect();
        if kept.len() < list.len() {
            page.insert("/Annots".into(), kept.into());
            changes.insert(format!("obj:{number}"), json!({"value": page}));
        }
    }
    Ok(changes)
}

/// Takes away the mark that says "draw the form fields again". qpdf skips fields while it is there.
fn looks_are_ready(ctx: &Ctx, pdf: &Path) -> Result<Map<String, Value>> {
    let read = |number: &str| Ok::<_, Error>(objects(ctx, pdf, &[number.into()])?[format!("obj:{number}")]["value"].take());
    let trailer = objects(ctx, pdf, &["trailer".into()])?;
    let mut number = trailer["trailer"]["value"]["/Root"].as_str().or_fail(UNREADABLE)?.to_string();
    let mut object = read(&number)?;
    // The form is a part of the catalog or an object of its own.
    let mut form = &mut object["/AcroForm"];
    if let Some(own) = form.as_str().map(str::to_string) {
        object = read(&own)?;
        number = own;
        form = &mut object;
    }
    let marked = form.as_object_mut().and_then(|form| form.remove("/NeedAppearances")).is_some();
    Ok(if marked { Map::from_iter([(format!("obj:{number}"), json!({"value": object}))]) } else { Map::new() })
}

/// PDFium can't draw every letter in every field.
fn check_letters(ctx: &Ctx, form: &Path, flat: &Path) -> Result<()> {
    const HIDDEN: u64 = 2 | 32;
    const PASSWORD: u64 = 1 << 13;
    let shown = open(ctx, flat, |pdf| {
        let mut shown = std::collections::HashSet::new();
        for page in pdf.pages().iter() {
            shown.extend(page.text().or_fail(UNREADABLE)?.chars().iter().filter_map(|c| c.unicode_char()));
        }
        Ok(shown)
    })?;
    let fields = ctx.qpdf_json(args![form, "--json=2", "--json-key=acroform"])?;
    for field in fields["acroform"]["fields"].as_array().into_iter().flatten().filter(|field| field["istext"] == true) {
        let flag = |value: &Value, bits: u64| value.as_u64().unwrap_or(0) & bits != 0;
        if flag(&field["annotation"]["annotationflags"], HIDDEN) || flag(&field["fieldflags"], PASSWORD) {
            continue;
        }
        let text = field["value"].as_str().unwrap_or_default();
        if text.strip_prefix("u:").is_some_and(|text| text.chars().any(|c| c.is_alphabetic() && !shown.contains(&c))) {
            ctx.warn("Some letters in the form could not be drawn, so check the result. Printing the original to PDF from another app may work.");
        }
    }
    Ok(())
}

pub fn pages_per_sheet(ctx: &Ctx) -> Result<Outcome> {
    let scratch = ctx.scratch()?;
    // Only what is part of the pages gets onto the sheets.
    let flat = scratch.path.join("flat.pdf");
    let source = if flatten_to(ctx, &flat)? { flat.as_path() } else { ctx.input() };
    let four = ctx.values.str("count") == "4";
    let (short, long) = if ctx.values.str("paper") == "letter" { (612.0, 792.0) } else { (595.28, 841.89) };
    let out = ctx.output(ctx.input(), if four { "4 per sheet" } else { "2 per sheet" }, "pdf")?;
    let sheets = open(ctx, source, |pdf| {
        let pages = pdf.pages();
        let wide = pages.iter().filter(|page| page.width() > page.height()).count() * 2 > pages.len() as usize;
        // Two upright pages fill a wide sheet, two wide pages an upright one.
        let (rows, columns) = match (four, wide) {
            (true, _) => (2, 2),
            (false, true) => (2, 1),
            (false, false) => (1, 2),
        };
        let (width, height) = if four == wide { (long, short) } else { (short, long) };
        let paper = PdfPagePaperSize::Custom(PdfPoints::new(width), PdfPoints::new(height));
        let sheets = pages.tile_into_new_document(rows, columns, paper).or_fail(FAILED)?;
        std::fs::write(&out.path, sheets.save_to_bytes().or_fail(FAILED)?)?;
        Ok(sheets.pages().len())
    })?;
    ctx.note("Links and bookmarks are not carried over.");
    Ok(Outcome::file(out.commit()?).with_note(if sheets == 1 { "1 sheet.".into() } else { format!("{sheets} sheets.") }))
}

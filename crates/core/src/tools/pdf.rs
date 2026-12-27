use std::path::Path;
use std::sync::{Arc, OnceLock};

use krilla::color::rgb;
use krilla::geom::{Point, Size, Transform};
use krilla::num::NormalizedF32;
use krilla::page::PageSettings;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};
use krilla::{Document, image::Image};
use pdfium_render::prelude::{PdfDocument, PdfRenderConfig, Pdfium};
use serde_json::{Map, Value, json};
use skrifa::MetadataProvider;

use super::image::{self as pictures, Picture};
use super::{commit_if_smaller, extension};
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::output::Pending;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, number, password, text, toggle};
use crate::{Error, Result};

const FILES: &[&str] = &["pdf"];
const PAGES_HELP: &str = "Like 1-3, 5, 8-. A dash at the end means up to the last page.";

const fn tool(id: &'static str, name: &'static str, about: &'static str, fields: &'static [Field], run: fn(&Ctx) -> Result<Outcome>) -> Tool {
    Tool { id, name, about, category: Category::Pdf, input: Input::EachFile { extensions: FILES }, fields, run }
}

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "merge-pdfs",
        name: "Merge PDFs",
        about: "Join PDFs into one, in the order you choose.",
        category: Category::Pdf,
        input: Input::AllFiles { extensions: FILES, min: 2 },
        fields: &[],
        run: merge,
    },
    tool(
        "split-pdf",
        "Split PDF",
        "Break a PDF into several files.",
        &[
            choice("mode", "Split", "every", &[("every", "Every few pages"), ("ranges", "By page numbers")]),
            number("every", "Pages per file", 1.0, [1.0, 10_000.0, 1.0], "").when("mode", &["every"]),
            text("ranges", "Pages", "", "1-3, 4-10, 11-").help("Each part between commas becomes one file.").required().when("mode", &["ranges"]),
        ],
        split,
    ),
    tool(
        "compress-pdf",
        "Compress PDF",
        "Make a PDF smaller.",
        &[choice(
            "level",
            "Goal",
            "75",
            &[("75", "Good quality"), ("50", "Smaller pictures, lower quality"), ("scan", "Smallest: turn pages into pictures")],
        )
        .help("Turning pages into pictures suits scans. Text can't be selected or searched afterwards.")],
        compress,
    ),
    tool(
        "rotate-pdf",
        "Rotate PDF",
        "Turn all or some pages.",
        &[
            choice("turn", "Turn", "+90", &[("+90", "Quarter turn right"), ("-90", "Quarter turn left"), ("+180", "Upside down")]),
            text("pages", "Pages", "", "All pages").help(PAGES_HELP),
        ],
        rotate,
    ),
    tool(
        "remove-pdf-pages",
        "Remove pages",
        "Take pages out of a PDF.",
        &[text("pages", "Pages to remove", "", "2, 5-7").help(PAGES_HELP).required()],
        remove_pages,
    ),
    tool(
        "protect-pdf",
        "Add password",
        "Lock a PDF so it only opens with a password.",
        &[password("password", "Password").help("Keep it safe. Nobody can open the file without it, and it can't be recovered.")],
        protect,
    ),
    tool(
        "unlock-pdf",
        "Remove password",
        "Save a copy that opens without a password. You need to know the current one.",
        &[password("password", "Current password")],
        unlock,
    ),
    tool(
        "watermark-pdf",
        "Watermark PDF",
        "Put text like “Draft” or your name on every page.",
        &[
            text("label", "Text", "DRAFT", "Draft").required(),
            choice("place", "Place", "diagonal", &[("diagonal", "Diagonal, large"), ("top", "Top"), ("bottom", "Bottom")]),
            choice("color", "Color", "gray", &[("gray", "Gray"), ("red", "Red"), ("blue", "Blue"), ("black", "Black")]),
            number("opacity", "Strength", 25.0, [5.0, 100.0, 5.0], "%"),
        ],
        watermark,
    ),
    tool(
        "number-pdf-pages",
        "Page numbers",
        "Add page numbers to a PDF.",
        &[
            choice(
                "place",
                "Place",
                "bottom-center",
                &[
                    ("bottom-center", "Bottom center"),
                    ("bottom-right", "Bottom right"),
                    ("bottom-left", "Bottom left"),
                    ("top-center", "Top center"),
                    ("top-right", "Top right"),
                    ("top-left", "Top left"),
                ],
            ),
            choice("style", "Style", "n", &[("n", "1"), ("of", "1 / 10"), ("page", "Page 1"), ("page-of", "Page 1 of 10")]),
            number("start", "First number", 1.0, [0.0, 100_000.0, 1.0], ""),
            toggle("skip", "No number on the first page", false),
        ],
        number_pages,
    ),
    Tool {
        id: "images-to-pdf",
        name: "Images to PDF",
        about: "Put pictures into one PDF, one per page, in the order you choose.",
        category: Category::Pdf,
        input: Input::AllFiles { extensions: pictures::FILES, min: 1 },
        fields: &[
            choice("page", "Page size", "fit", &[("fit", "Same as the picture"), ("a4", "A4"), ("letter", "Letter")]),
            number("margin", "Margin", 10.0, [0.0, 80.0, 1.0], "mm").when("page", &["a4", "letter"]),
        ],
        run: from_images,
    },
    tool(
        "pdf-to-images",
        "PDF to images",
        "Save every page as a picture.",
        &[
            choice("format", "Format", "jpg", &[("jpg", "JPG"), ("png", "PNG, lossless")]),
            choice("dpi", "Sharpness", "150", &[("96", "Screen, 96 dpi"), ("150", "Good, 150 dpi"), ("300", "Print, 300 dpi")]),
            text("pages", "Pages", "", "All pages").help(PAGES_HELP),
        ],
        to_images,
    ),
    tool("pdf-to-text", "Extract text", "Save the text of a PDF as a text file.", &[], to_text),
];

/// Runs qpdf from `ctx.input()` to a new file.
fn edit(ctx: &Ctx, label: &str, before: Vec<std::ffi::OsString>, after: Vec<std::ffi::OsString>) -> Result<Outcome> {
    let out = ctx.output(ctx.input(), label, "pdf")?;
    let mut args = before;
    args.extend(args![ctx.input()]);
    args.extend(after);
    args.push(out.path.clone().into());
    ctx.qpdf(&args, None)?;
    Ok(Outcome::file(out.commit()?))
}

fn merge(ctx: &Ctx) -> Result<Outcome> {
    let out = ctx.output(ctx.input(), "merged", "pdf")?;
    let mut args = args!["--empty", "--pages"];
    args.extend(ctx.inputs.iter().map(Into::into));
    args.extend(args!["--", &out.path]);
    ctx.qpdf(&args, None)?;
    Ok(Outcome::file(out.commit()?).with_note("Bookmarks are not carried over."))
}

fn split(ctx: &Ctx) -> Result<Outcome> {
    let count = page_count(ctx)?;
    let folder = ctx.output_folder(ctx.input(), "split")?;
    // qpdf can't work in a folder with a very long path, so the parts are made elsewhere and moved.
    let parts_folder = ctx.scratch()?;
    if ctx.values.str("mode") == "every" {
        let every = ctx.values.int("every");
        ctx.qpdf(&args![&format!("--split-pages={every}"), ctx.input(), "page.pdf"], Some(&parts_folder.path))?;
    } else {
        let parts: Vec<&str> = ctx.values.str("ranges").split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
        for (i, part) in parts.iter().enumerate() {
            let pages = to_qpdf(&parse_pages(part, count)?);
            let name = format!("part {:02}, pages {}.pdf", i + 1, part.trim_end_matches('-'));
            ctx.qpdf(&args![ctx.input(), "--pages", ".", &pages, "--", &name], Some(&parts_folder.path))?;
            ctx.progress((i + 1) as f64 / parts.len() as f64);
        }
    }
    let mut files = 0;
    for part in std::fs::read_dir(&parts_folder.path)? {
        let part = part?;
        std::fs::copy(part.path(), folder.path.join(part.file_name()))?;
        files += 1;
    }
    Ok(Outcome::file(folder.commit()?).with_note(format!("{files} files")))
}

fn compress(ctx: &Ctx) -> Result<Outcome> {
    let level = ctx.values.str("level");
    let scan = level == "scan";
    let out = ctx.output(ctx.input(), "compressed", "pdf")?;
    let quality = format!("--jpeg-quality={}", if scan { "50" } else { level });
    let options =
        args!["--object-streams=generate", "--recompress-flate", "--compression-level=9", "--optimize-images", &quality, ctx.input(), &out.path];
    ctx.qpdf(&options, None)?;
    if !scan {
        return commit_if_smaller(out, ctx.input());
    }
    let pictures = ctx.output(ctx.input(), "compressed", "pdf")?;
    let mut document = Document::new();
    render(ctx, None, 150.0, |_, size, picture| add_picture(ctx, &mut document, &picture, None, size, 0.0, 50))?;
    write(document, &pictures)?;
    // Pages of plain text are often smaller as they were.
    commit_if_smaller(if pictures.size() < out.size() { pictures } else { out }, ctx.input())
}

fn rotate(ctx: &Ctx) -> Result<Outcome> {
    let pages = parse_pages(ctx.values.str("pages"), page_count(ctx)?)?;
    edit(ctx, "rotated", args![], args![&format!("--rotate={}:{}", ctx.values.str("turn"), to_qpdf(&pages))])
}

fn remove_pages(ctx: &Ctx) -> Result<Outcome> {
    let count = page_count(ctx)?;
    let remove = parse_pages(ctx.values.str("pages"), count)?;
    let keep: Vec<usize> = (1..=count).filter(|page| !remove.contains(page)).collect();
    if keep.is_empty() {
        return Err(Error::new("That would remove every page."));
    }
    edit(ctx, "pages removed", args![], args!["--pages", ".", &to_qpdf(&keep), "--"])
}

fn protect(ctx: &Ctx) -> Result<Outcome> {
    let password = ctx.values.raw("password");
    if password.len() > 127 {
        return Err(Error::new("PDF passwords can't be longer than 127 letters."));
    }
    edit(
        ctx,
        "protected",
        args![],
        args!["--encrypt", &format!("--user-password={password}"), &format!("--owner-password={password}"), "--bits=256", "--"],
    )
}

fn unlock(ctx: &Ctx) -> Result<Outcome> {
    let password = format!("--password={}", ctx.values.raw("password"));
    edit(ctx, "unlocked", args![&password, "--decrypt"], args![])
        .map_err(|e| if e.detail.contains("invalid password") { Error::new("That password is not right for this PDF.").detail(e.detail) } else { e })
}

fn watermark(ctx: &Ctx) -> Result<Outcome> {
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
    overlay(ctx, "watermarked", |surface, _, _, size| {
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

fn number_pages(ctx: &Ctx) -> Result<Outcome> {
    let face = Typeface::for_text("Page 0123456789 of /")?;
    let (first, skip) = (ctx.values.int("start") as usize, ctx.values.on("skip"));
    let (style, place) = (ctx.values.str("style"), ctx.values.str("place"));
    overlay(ctx, "numbered", |surface, index, count, size| {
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
/// contents alone.
fn overlay(ctx: &Ctx, label: &str, draw: impl Fn(&mut Surface, usize, usize, Size)) -> Result<Outcome> {
    const FAILED: &str = "The pages could not be read.";
    let scratch = ctx.scratch()?;
    let file = |name: &str| scratch.path.join(name);
    // qpdf aligns layers by the crop and trim boxes and cuts off what is outside. So these boxes are
    // set aside, the layer covers the whole sheet, and then they are put back.
    let flat = file("flat.pdf");
    ctx.qpdf(&args![ctx.input(), "--pages", ".", "1-z", "--", &flat], None)?;
    let pages = PageBoxes::read(ctx, &flat)?;
    let whole = file("whole.pdf");
    PageBoxes::write(ctx, &flat, &whole, pages.iter().map(|page| page.whole_sheet()).collect())?;

    let mut document = Document::new();
    for (index, boxes) in pages.iter().enumerate() {
        let (sheet, corner, visible) = boxes.layout().or_fail(FAILED)?;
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

/// The boxes of a page: the whole sheet, and the parts of it that are shown or printed.
struct PageBoxes {
    boxes: Map<String, Value>,
    /// Quarter turns clockwise.
    turns: i64,
}

/// `/UserUnit` is a scale for very large sheets. It is set aside together with the boxes.
const BOXES: [&str; 6] = ["/MediaBox", "/CropBox", "/TrimBox", "/BleedBox", "/ArtBox", "/UserUnit"];

impl PageBoxes {
    fn read(ctx: &Ctx, pdf: &Path) -> Result<Vec<Self>> {
        let mut pages: Vec<Map<String, Value>> = page_objects(ctx, pdf)?
            .into_iter()
            .map(|(_, page)| page.into_iter().filter(|(key, _)| BOXES.contains(&key.as_str()) || key == "/Rotate").collect())
            .collect();
        resolve(ctx, pdf, &mut pages)?;
        Ok(pages
            .into_iter()
            .map(|mut boxes| {
                let turns = boxes.remove("/Rotate").and_then(|r| r.as_i64()).unwrap_or(0).rem_euclid(360) / 90;
                Self { boxes, turns }
            })
            .collect())
    }

    /// Gives every page these boxes and no others.
    fn write(ctx: &Ctx, from: &Path, to: &Path, boxes: Vec<Map<String, Value>>) -> Result<()> {
        let mut changes = Map::new();
        for ((object, mut page), boxes) in page_objects(ctx, from)?.into_iter().zip(boxes) {
            page.retain(|key, _| !BOXES.contains(&key.as_str()));
            page.extend(boxes);
            changes.insert(format!("obj:{object}"), json!({"value": page}));
        }
        let scratch = ctx.scratch()?;
        let update = scratch.path.join("update.json");
        std::fs::write(&update, json!({"qpdf": [{"jsonversion": 2}, changes]}).to_string())?;
        ctx.qpdf(&args![from, &format!("--update-from-json={}", update.display()), to], None)
    }

    fn whole_sheet(&self) -> Map<String, Value> {
        self.boxes.iter().filter(|(key, _)| *key == "/MediaBox").map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The sheet as seen on screen, where its visible part starts and how large that is.
    fn layout(&self) -> Option<(Size, Point, Size)> {
        let corners = |key: &str| {
            let n: Vec<f32> = self.boxes.get(key)?.as_array()?.iter().filter_map(|v| Some(v.as_f64()? as f32)).collect();
            let [a, b, c, d] = n[..] else { return None };
            Some([a.min(c), b.min(d), a.max(c), b.max(d)])
        };
        let sheet = corners("/MediaBox")?;
        let crop = corners("/CropBox").map_or(sheet, |c| [c[0].max(sheet[0]), c[1].max(sheet[1]), c[2].min(sheet[2]), c[3].min(sheet[3])]);
        let crop = if crop[0] < crop[2] && crop[1] < crop[3] { crop } else { sheet };
        // What is cut off on each side: left, top, right, bottom.
        let cut = [crop[0] - sheet[0], sheet[3] - crop[3], sheet[2] - crop[2], crop[1] - sheet[1]];
        let (x, y) = match self.turns {
            1 => (cut[3], cut[0]),
            2 => (cut[2], cut[3]),
            3 => (cut[1], cut[2]),
            _ => (cut[0], cut[1]),
        };
        let size = |b: [f32; 4]| {
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            if self.turns % 2 == 1 { Size::from_wh(h, w) } else { Size::from_wh(w, h) }
        };
        Some((size(sheet)?, Point::from_xy(x, y), size(crop)?))
    }
}

/// Replaces references like "7 0 R" by what they point at. Boxes that several pages share are often
/// stored that way.
fn resolve(ctx: &Ctx, pdf: &Path, pages: &mut [Map<String, Value>]) -> Result<()> {
    fn references<'a>(value: &'a mut Value, found: &mut Vec<&'a mut Value>) {
        match value {
            Value::Array(list) => list.iter_mut().for_each(|v| references(v, found)),
            Value::String(text) if text.ends_with(" R") => found.push(value),
            _ => {}
        }
    }
    // A box can be a reference, and so can the numbers inside it. More levels than that are damage.
    for _ in 0..3 {
        let mut found = Vec::new();
        pages.iter_mut().flat_map(Map::values_mut).for_each(|value| references(value, &mut found));
        if found.is_empty() {
            break;
        }
        let numbers: Vec<String> = found.iter().filter_map(|v| Some(v.as_str()?.to_string())).collect();
        let objects = objects(ctx, pdf, &numbers)?;
        for value in found {
            let target = value.as_str().map(|number| objects[format!("obj:{number}")]["value"].clone());
            *value = target.unwrap_or_default();
        }
    }
    Ok(())
}

/// The objects with these numbers, like "4 0 R", in qpdf's JSON form.
fn objects(ctx: &Ctx, pdf: &Path, numbers: &[String]) -> Result<Value> {
    let mut args = args![pdf, "--json=2", "--json-key=qpdf", "--json-stream-data=none"];
    let unique: std::collections::BTreeSet<&String> = numbers.iter().collect();
    // "4 0 R" is asked for as "4,0".
    args.extend(unique.iter().map(|n| format!("--json-object={}", n.trim_end_matches(" R").replace(' ', ",")).into()));
    Ok(ctx.qpdf_json(args)?["qpdf"][1].take())
}

/// The dictionary of every page with its object number, like "4 0 R".
fn page_objects(ctx: &Ctx, pdf: &Path) -> Result<Vec<(String, Map<String, Value>)>> {
    const FAILED: &str = "The pages could not be read.";
    let list: Value = ctx.qpdf_json(args![pdf, "--json=2", "--json-key=pages"])?;
    let numbers: Vec<String> = list["pages"].as_array().into_iter().flatten().filter_map(|p| Some(p["object"].as_str()?.to_string())).collect();
    let mut objects = objects(ctx, pdf, &numbers)?;
    numbers
        .into_iter()
        .map(|n| match objects[format!("obj:{n}")]["value"].take() {
            Value::Object(page) => Ok((n, page)),
            _ => Err(Error::new(FAILED).detail(n)),
        })
        .collect()
}

fn from_images(ctx: &Ctx) -> Result<Outcome> {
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
fn add_picture(ctx: &Ctx, document: &mut Document, picture: &Picture, original: Option<&Path>, page: Size, margin: f32, quality: u8) -> Result<()> {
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

fn to_images(ctx: &Ctx) -> Result<Outcome> {
    let format = ctx.values.str("format");
    let dpi: f32 = ctx.values.str("dpi").parse().unwrap_or(150.0);
    let folder = ctx.output_folder(ctx.input(), "pages")?;
    let count = render(ctx, Some(ctx.values.str("pages")), dpi, |page, _, picture| {
        pictures::save(ctx, &picture, &folder.path.join(format!("page {page:03}.{format}")), format, 90)
    })?;
    Ok(Outcome::file(folder.commit()?).with_note(format!("{count} pictures")))
}

/// Draws the chosen pages and hands them over one by one. Returns how many there were.
fn render(ctx: &Ctx, pages: Option<&str>, dpi: f32, mut each: impl FnMut(usize, Size, Picture) -> Result<()>) -> Result<usize> {
    const FAILED: &str = "A page could not be drawn.";
    with_pdf(ctx, |pdf| {
        let pages = parse_pages(pages.unwrap_or_default(), pdf.pages().len() as usize)?;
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

fn to_text(ctx: &Ctx) -> Result<Outcome> {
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

/// Opens the input with PDFium. The library is loaded once per worker process.
fn with_pdf<T>(ctx: &Ctx, work: impl FnOnce(&PdfDocument) -> Result<T>) -> Result<T> {
    static PDFIUM: OnceLock<std::result::Result<Pdfium, String>> = OnceLock::new();
    let library = ctx.engines.path("pdfium.dll")?;
    let pdfium = PDFIUM
        .get_or_init(|| Pdfium::bind_to_library(library).map(Pdfium::new).map_err(|e| e.to_string()))
        .as_ref()
        .or_fail("The PDF engine could not start. Reinstall the app to fix this.")?;
    let document = pdfium.load_pdf_from_file(ctx.input(), None).map_err(|e| {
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

fn page_count(ctx: &Ctx) -> Result<usize> {
    with_pdf(ctx, |pdf| Ok(pdf.pages().len() as usize))
}

fn write(document: Document, out: &Pending) -> Result<()> {
    Ok(std::fs::write(&out.path, finish(document)?)?)
}

fn finish(document: Document) -> Result<Vec<u8>> {
    document.finish().map_err(|e| Error::new("The PDF could not be written.").detail(format!("{e:?}")))
}

/// "1-3, 5, 8-" to page numbers in ascending order. Empty means all pages.
fn parse_pages(text: &str, count: usize) -> Result<Vec<usize>> {
    let all = || (1..=count).collect::<Vec<_>>();
    if text.trim().is_empty() {
        return Ok(all());
    }
    let mut wanted = vec![false; count + 1];
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (from, to) = match part.split_once('-') {
            Some((from, "")) => (from.trim(), None),
            Some((from, to)) => (from.trim(), Some(to.trim())),
            None => (part, Some(part)),
        };
        let page = |text: &str| text.parse::<usize>().map_err(|_| Error::new(format!("“{part}” isn't a page range. Write pages like 1-3, 5, 8-.")));
        let (from, to) = (page(from)?, to.map_or(Ok(count), page)?);
        if from == 0 || from > to || to > count {
            return Err(Error::new(format!("“{part}” doesn't fit. This PDF has {count} pages.")));
        }
        wanted[from..=to].fill(true);
    }
    let pages: Vec<usize> = all().into_iter().filter(|page| wanted[*page]).collect();
    if pages.is_empty() { Err(Error::new("Write at least one page number.")) } else { Ok(pages) }
}

/// Page numbers back to short ranges, so even huge PDFs give short commands.
fn to_qpdf(pages: &[usize]) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &page in pages {
        match ranges.last_mut() {
            Some((_, to)) if *to + 1 == page => *to = page,
            _ => ranges.push((page, page)),
        }
    }
    ranges.iter().map(|(from, to)| if from == to { from.to_string() } else { format!("{from}-{to}") }).collect::<Vec<_>>().join(",")
}

/// A font installed with Windows that has every letter of the text.
struct Typeface {
    font: Font,
    data: Arc<Vec<u8>>,
    index: u32,
}

impl Typeface {
    fn for_text(text: &str) -> Result<Self> {
        // Latin, Greek, Cyrillic, Arabic and Hebrew first, then Chinese, Japanese, Korean, Indic, Thai and symbols.
        const FONTS: &[&str] = &[
            "segoeui.ttf",
            "arial.ttf",
            "msyh.ttc",
            "YuGothM.ttc",
            "msgothic.ttc",
            "malgun.ttf",
            "Nirmala.ttc",
            "Nirmala.ttf",
            "LeelawUI.ttf",
            "seguisym.ttf",
        ];
        let folder = Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
        for name in FONTS {
            let Ok(data) = std::fs::read(folder.join(name)) else { continue };
            let covers =
                skrifa::FontRef::from_index(&data, 0).is_ok_and(|font| text.chars().all(|c| c.is_whitespace() || font.charmap().map(c).is_some()));
            if !covers {
                continue;
            }
            let data = Arc::new(data);
            if let Some(font) = Font::new(data.clone().into(), 0) {
                return Ok(Self { font, data, index: 0 });
            }
        }
        Err(Error::new("No font on this PC has all of these letters. Try simpler text."))
    }

    fn width(&self, text: &str, points: f32) -> f32 {
        let font = skrifa::FontRef::from_index(&self.data, self.index).expect("checked in for_text");
        let metrics = font.glyph_metrics(skrifa::instance::Size::new(points), skrifa::instance::LocationRef::default());
        text.chars().filter_map(|c| metrics.advance_width(font.charmap().map(c)?)).sum()
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(&self, surface: &mut Surface, text: &str, x: f32, y: f32, points: f32, color: rgb::Color, opacity: f32) {
        surface.set_fill(Some(Fill {
            paint: color.into(),
            opacity: NormalizedF32::new(opacity).unwrap_or(NormalizedF32::ONE),
            rule: Default::default(),
        }));
        surface.draw_text(Point::from_xy(x, y), self.font.clone(), points, text, false, TextDirection::Auto);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_page_ranges() {
        assert_eq!(parse_pages("", 3).unwrap(), [1, 2, 3]);
        assert_eq!(parse_pages("5, 1-2,4-", 6).unwrap(), [1, 2, 4, 5, 6]);
        for bad in ["0", "7", "3-2", "a", "-", "1-9", ","] {
            assert!(parse_pages(bad, 6).is_err(), "{bad}");
        }
        assert_eq!(to_qpdf(&[1, 2, 4, 5, 6, 9]), "1-2,4-6,9");
    }
}

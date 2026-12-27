use std::path::Path;

use krilla::geom::{Point, Size};
use serde_json::{Map, Value, json};

use super::view::render;
use crate::args;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::Outcome;
use crate::{Error, Result};

pub const UNREADABLE: &str = "The pages could not be read.";

/// The boxes of a page: the whole sheet, and the parts of it that are shown or printed.
pub struct PageBoxes {
    pub boxes: Map<String, Value>,
    /// Quarter turns clockwise.
    turns: usize,
}

/// `/UserUnit` is a scale for very large sheets. It is set aside together with the boxes.
const BOXES: [&str; 6] = ["/MediaBox", "/CropBox", "/TrimBox", "/BleedBox", "/ArtBox", "/UserUnit"];

impl PageBoxes {
    pub fn read(ctx: &Ctx, pdf: &Path) -> Result<Vec<Self>> {
        let mut pages: Vec<Map<String, Value>> = page_objects(ctx, pdf)?
            .into_iter()
            .map(|(_, page)| page.into_iter().filter(|(key, _)| BOXES.contains(&key.as_str()) || key == "/Rotate").collect())
            .collect();
        resolve(ctx, pdf, &mut pages)?;
        Ok(pages
            .into_iter()
            .map(|mut boxes| {
                let turns = boxes.remove("/Rotate").and_then(|r| r.as_i64()).unwrap_or(0).rem_euclid(360) as usize / 90;
                Self { boxes, turns }
            })
            .collect())
    }

    /// Gives every page these boxes and no others.
    pub fn write(ctx: &Ctx, from: &Path, to: &Path, boxes: Vec<Map<String, Value>>) -> Result<()> {
        let mut changes = Map::new();
        for ((object, mut page), boxes) in page_objects(ctx, from)?.into_iter().zip(boxes) {
            page.retain(|key, _| !BOXES.contains(&key.as_str()));
            page.extend(boxes);
            changes.insert(format!("obj:{object}"), json!({"value": page}));
        }
        update(ctx, from, changes, &[], to)
    }

    pub fn whole_sheet(&self) -> Map<String, Value> {
        self.boxes.iter().filter(|(key, _)| *key == "/MediaBox").map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The whole sheet and its visible part: left, bottom, right, top.
    fn rects(&self) -> Option<([f32; 4], [f32; 4])> {
        let corners = |key: &str| {
            let n: Vec<f32> = self.boxes.get(key)?.as_array()?.iter().filter_map(|v| Some(v.as_f64()? as f32)).collect();
            let [a, b, c, d] = n[..] else { return None };
            Some([a.min(c), b.min(d), a.max(c), b.max(d)])
        };
        let sheet = corners("/MediaBox")?;
        let crop = corners("/CropBox").map_or(sheet, |c| [c[0].max(sheet[0]), c[1].max(sheet[1]), c[2].min(sheet[2]), c[3].min(sheet[3])]);
        Some((sheet, if crop[0] < crop[2] && crop[1] < crop[3] { crop } else { sheet }))
    }

    /// The sheet as seen on screen, where its visible part starts and how large that is.
    pub fn layout(&self) -> Option<(Size, Point, Size)> {
        let (sheet, crop) = self.rects()?;
        // What is cut off on each side: left, top, right, bottom.
        let mut cut = [crop[0] - sheet[0], sheet[3] - crop[3], sheet[2] - crop[2], crop[1] - sheet[1]];
        cut.rotate_right(self.turns);
        let size = |b: [f32; 4]| {
            let (w, h) = (b[2] - b[0], b[3] - b[1]);
            if self.turns % 2 == 1 { Size::from_wh(h, w) } else { Size::from_wh(w, h) }
        };
        Some((size(sheet)?, Point::from_xy(cut[0], cut[1]), size(crop)?))
    }

    /// How many millimeters one unit of this page is.
    fn unit(&self) -> f32 {
        self.boxes.get("/UserUnit").and_then(Value::as_f64).unwrap_or(1.0) as f32 * 25.4 / 72.0
    }

    /// Shows less of the page. `cut` is what goes away on each side as seen: left, top, right, bottom.
    fn crop(&mut self, mut cut: [f32; 4]) -> Option<()> {
        let (_, shown) = self.rects()?;
        cut.rotate_left(self.turns);
        let [left, top, right, bottom] = cut;
        let crop = [shown[0] + left, shown[1] + bottom, shown[2] - right, shown[3] - top];
        // PDF viewers don't show pages under 3 points.
        if crop[2] - crop[0] < 3.0 || crop[3] - crop[1] < 3.0 {
            return None;
        }
        // The other boxes are for print shops. Without them, the visible part counts.
        self.boxes.retain(|key, _| matches!(key.as_str(), "/MediaBox" | "/UserUnit"));
        self.boxes.insert("/CropBox".into(), json!(crop.map(|n| (f64::from(n) * 1000.0).round() / 1000.0)));
        Some(())
    }
}

pub fn crop(ctx: &Ctx) -> Result<Outcome> {
    let scratch = ctx.scratch()?;
    // Pages can share one size. Afterwards each has its own.
    let flat = scratch.path.join("flat.pdf");
    ctx.qpdf(&args![ctx.input(), "--pages", ".", "1-z", "--", &flat], None)?;
    let mut pages = PageBoxes::read(ctx, &flat)?;
    let cuts = if ctx.values.str("mode") == "auto" {
        empty_edges(ctx, &pages)?
    } else {
        let sides = ["left", "top", "right", "bottom"].map(|side| ctx.values.num(side) as f32);
        pages.iter().map(|page| sides.map(|mm| mm / page.unit())).collect()
    };
    if cuts.iter().flatten().all(|cut| *cut <= 0.0) {
        return Ok(Outcome::note("There is nothing to cut off. Nothing was saved."));
    }
    for (i, (page, cut)) in pages.iter_mut().zip(cuts).enumerate() {
        page.crop(cut).ok_or_else(|| Error::new(format!("That would cut away all of page {}. Use smaller numbers.", i + 1)))?;
    }
    let out = ctx.output(ctx.input(), "cropped", "pdf")?;
    PageBoxes::write(ctx, &flat, &out.path, pages.into_iter().map(|page| page.boxes).collect())?;
    Ok(Outcome::file(out.commit()?).with_note("The parts cut off are hidden, not deleted."))
}

/// How much of every page can go on each side without touching its content.
fn empty_edges(ctx: &Ctx, pages: &[PageBoxes]) -> Result<Vec<[f32; 4]>> {
    let mut edges = Vec::new();
    render(ctx, None, 100.0, |number, _, picture| {
        let page = &pages[number - 1];
        let (_, _, shown) = page.layout().or_fail(UNREADABLE)?;
        let (w, h) = (shown.width(), shown.height());
        // Parts of the page to millimeters.
        edges.push(content(&picture.image.to_rgb8()).map(|[l, t, r, b]| [l * w, t * h, r * w, b * h].map(|n| n * page.unit())));
        Ok(())
    })?;
    if ctx.values.on("same") {
        let least = edges.iter().flatten().copied().reduce(|a, b| std::array::from_fn(|side| a[side].min(b[side])));
        edges.fill(least);
    }
    let space = ctx.values.num("space") as f32;
    Ok(edges
        .iter()
        .zip(pages)
        // Empty pages stay as they are.
        .map(|(edges, page)| edges.map_or([0.0; 4], |edges| edges.map(|mm| (mm - space).max(0.0) / page.unit())))
        .collect())
}

/// The empty share of a picture on each side: left, top, right, bottom. `None` if all of it is empty.
fn content(image: &image::RgbImage) -> Option<[f32; 4]> {
    let (w, h) = image.dimensions();
    // The paper of a scan is rarely white. Its color is what most corners agree on.
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| image.get_pixel(x, y).0);
    let paper: [u8; 3] = std::array::from_fn(|channel| {
        let mut values = corners.map(|corner| corner[channel]);
        values.sort_unstable();
        values[2]
    });
    // Scanned paper has spots. On paper that is purely white, even light gray is meant to be seen.
    let limit = if paper.iter().all(|channel| *channel >= 254) { 12 } else { 40 };
    let ink = image.enumerate_pixels().filter(|(_, _, p)| p.0.iter().zip(paper).any(|(a, b)| a.abs_diff(b) > limit));
    let edges = ink.fold(None, |edges, (x, y, _)| {
        let (left, top, right, bottom) = edges.unwrap_or((x, y, x, y));
        Some((left.min(x), top.min(y), right.max(x), bottom.max(y)))
    });
    let (left, top, right, bottom) = edges?;
    let (w, h) = (w as f32, h as f32);
    Some([left as f32 / w, top as f32 / h, 1.0 - (right + 1) as f32 / w, 1.0 - (bottom + 1) as f32 / h])
}

/// Replaces objects of a PDF. `changes` is in qpdf's JSON form.
pub fn update(ctx: &Ctx, from: &Path, changes: Map<String, Value>, options: &[&str], to: &Path) -> Result<()> {
    let scratch = ctx.scratch()?;
    let update = scratch.path.join("update.json");
    std::fs::write(&update, json!({"qpdf": [{"jsonversion": 2}, changes]}).to_string())?;
    let mut args = args![from, &format!("--update-from-json={}", update.display())];
    args.extend(options.iter().map(Into::into));
    args.push(to.into());
    ctx.qpdf(&args, None)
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
pub fn objects(ctx: &Ctx, pdf: &Path, numbers: &[String]) -> Result<Value> {
    let mut args = args![pdf, "--json=2", "--json-key=qpdf", "--json-stream-data=none"];
    let unique: std::collections::BTreeSet<&String> = numbers.iter().collect();
    // "4 0 R" is asked for as "4,0".
    args.extend(unique.iter().map(|n| format!("--json-object={}", n.trim_end_matches(" R").replace(' ', ",")).into()));
    Ok(ctx.qpdf_json(args)?["qpdf"][1].take())
}

/// The dictionary of every page with its object number, like "4 0 R".
pub fn page_objects(ctx: &Ctx, pdf: &Path) -> Result<Vec<(String, Map<String, Value>)>> {
    let list: Value = ctx.qpdf_json(args![pdf, "--json=2", "--json-key=pages"])?;
    let numbers: Vec<String> = list["pages"].as_array().into_iter().flatten().filter_map(|p| Some(p["object"].as_str()?.to_string())).collect();
    let mut objects = objects(ctx, pdf, &numbers)?;
    numbers
        .into_iter()
        .map(|n| match objects[format!("obj:{n}")]["value"].take() {
            Value::Object(page) => Ok((n, page)),
            _ => Err(Error::new(UNREADABLE).detail(n)),
        })
        .collect()
}

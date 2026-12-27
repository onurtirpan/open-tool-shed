use std::collections::HashSet;
use std::path::Path;

use image::metadata::Orientation;
use serde_json::{Map, Value};

use super::super::image::clean_jpeg;
use super::boxes::update;
use crate::Result;
use crate::args;
use crate::ctx::Ctx;
use crate::tool::Outcome;

/// Entries that only describe the PDF or run by themselves. The pages look the same without them.
const HIDDEN: &[&str] = &[
    "/Metadata",
    "/PieceInfo",
    "/LastModified",
    "/SpiderInfo",
    "/Thumb",
    "/CreatorInfo",
    // Scripts.
    "/AA",
    "/JS",
    "/JavaScript",
    // Attached files.
    "/AF",
    "/EmbeddedFiles",
    "/Collection",
];

/// Parts of a page's resources.
const NAMED: &[&str] = &["/XObject", "/Font", "/ExtGState", "/ColorSpace", "/Pattern", "/Shading", "/Properties"];

pub fn clean(ctx: &Ctx) -> Result<Outcome> {
    let scratch = ctx.scratch()?;
    // qpdf can't read a list from a file with a very long path.
    let source = scratch.path.join("source.pdf");
    std::fs::copy(ctx.input(), &source)?;
    let list = ctx.qpdf_json(args![&source, "--json=2", "--json-key=qpdf", "--json-stream-data=none"])?;
    let Some(objects) = list["qpdf"][1].as_object() else { return Ok(Outcome::default()) };

    let mut gone = Gone::default();
    for (number, object) in objects {
        gone.look(object.get("value").unwrap_or(&object["stream"]["dict"]), Some(number.trim_start_matches("obj:")));
    }
    let mut changes = Map::new();
    for (number, object) in objects {
        // qpdf leaves out what nothing points at anymore.
        if gone.objects.contains(number.trim_start_matches("obj:")) {
            continue;
        }
        let mut cleaned = object.clone();
        gone.clean(&mut cleaned);
        if number == "trailer"
            && let Some(trailer) = cleaned["value"].as_object_mut()
        {
            trailer.remove("/Info");
            // Files with a password or restrictions can't do without it.
            if !trailer.contains_key("/Encrypt") {
                trailer.remove("/ID");
            }
        }
        if cleaned != *object {
            changes.insert(number.clone(), cleaned);
        }
    }
    clean_photos(ctx, &source, objects, &mut changes)?;

    let out = ctx.output(ctx.input(), "cleaned", "pdf")?;
    update(ctx, &source, changes, &["--remove-info", "--remove-metadata"], &out.path)?;
    if gone.files > 0 {
        ctx.note(format!("Attached files removed: {}.", gone.files));
    }
    if gone.scripts > 0 {
        ctx.note(format!("Scripts removed: {}.", gone.scripts));
    }
    if gone.signatures > 0 {
        ctx.warn("The digital signature was removed. It holds a name and a date, and no change to a signed PDF is valid anyway.");
    }
    if objects.values().any(|object| object.to_string().contains("\"/XFA\"")) {
        ctx.warn("This PDF has an old kind of form (XFA). Details inside the form were not removed.");
    }
    Ok(Outcome::file(out.commit()?))
}

/// What has to go as a whole, together with everything that points at it.
#[derive(Default)]
struct Gone {
    objects: HashSet<String>,
    files: usize,
    scripts: usize,
    signatures: usize,
}

impl Gone {
    /// Finds attached files, scripts and digital signatures. `number` is set for whole objects.
    fn look(&mut self, value: &Value, number: Option<&str>) {
        match value {
            Value::Object(entries) => {
                if let Some(kind) = Self::kind(entries) {
                    match kind {
                        Kind::File => self.files += 1,
                        Kind::Script => self.scripts += 1,
                        // Adobe also "signs" forms to switch on features of its reader. That is nobody's signature.
                        Kind::Signature if value.to_string().contains("\"/UR3\"") => {}
                        Kind::Signature => self.signatures += 1,
                        Kind::FileIcon => {}
                    }
                    self.objects.extend(number.map(str::to_string));
                }
                entries.values().for_each(|value| self.look(value, None));
            }
            Value::Array(list) => list.iter().for_each(|value| self.look(value, None)),
            _ => {}
        }
    }

    fn kind(entries: &Map<String, Value>) -> Option<Kind> {
        let is = |key: &str, value: &str| entries.get(key).is_some_and(|v| v == value);
        if entries.contains_key("/EF") {
            Some(Kind::File)
        } else if is("/S", "/JavaScript") {
            Some(Kind::Script)
        } else if entries.contains_key("/ByteRange") {
            Some(Kind::Signature)
        } else {
            is("/Subtype", "/FileAttachment").then_some(Kind::FileIcon)
        }
    }

    fn is_gone(&self, value: &Value) -> bool {
        match value {
            Value::String(text) => text.strip_suffix(" R").is_some() && self.objects.contains(text),
            Value::Object(entries) => Self::kind(entries).is_some(),
            _ => false,
        }
    }

    fn clean(&self, value: &mut Value) {
        match value {
            Value::Object(entries) => {
                entries.retain(|key, value| !HIDDEN.contains(&key.as_str()) && !self.is_gone(value));
                // Who wrote a comment, and when. In form fields, /T is the name of the field.
                if let Some(kind) = entries.get("/Subtype").filter(|_| entries.contains_key("/Rect")) {
                    let is_field = kind == "/Widget";
                    entries.retain(|key, _| !matches!(key.as_str(), "/M" | "/CreationDate" | "/NM") && (is_field || key != "/T"));
                }
                for (key, value) in entries {
                    match value {
                        // Here the keys are names that the author chose, so "/AF" can be a drawing.
                        Value::Object(names) if NAMED.contains(&key.as_str()) => names.values_mut().for_each(|value| self.clean(value)),
                        value => self.clean(value),
                    }
                }
            }
            Value::Array(list) => {
                list.retain(|value| !self.is_gone(value));
                list.iter_mut().for_each(|value| self.clean(value));
            }
            _ => {}
        }
    }
}

enum Kind {
    File,
    /// The paper clip on a page that opens an attached file.
    FileIcon,
    Script,
    Signature,
}

/// Photos in a PDF can still say where and when they were taken.
fn clean_photos(ctx: &Ctx, source: &Path, objects: &Map<String, Value>, changes: &mut Map<String, Value>) -> Result<()> {
    let mut photos = Vec::new();
    for (number, object) in objects {
        match &object["stream"]["dict"]["/Filter"] {
            Value::String(filter) if filter == "/DCTDecode" => photos.push(number),
            Value::Array(filters) if filters.last().is_some_and(|last| last == "/DCTDecode") => {
                if filters.len() == 1 {
                    photos.push(number);
                } else {
                    ctx.warn("Some photos are packed twice, so their own hidden details could not be removed.");
                }
            }
            _ => {}
        }
    }
    if photos.is_empty() {
        return Ok(());
    }
    let photo_file = |number: &str| source.with_file_name(format!("photo-{number}"));
    let prefix = format!("--json-stream-prefix={}", source.with_file_name("photo").display());
    let mut args = args![source, "--json=2", "--json-key=qpdf", "--decode-level=none", "--json-stream-data=file", &prefix];
    // "obj:4 0 R" is asked for as "4,0", and its data goes to a file that ends in "-4".
    let ids: Vec<String> = photos.iter().map(|n| n.trim_start_matches("obj:").trim_end_matches(" R").replace(' ', ",")).collect();
    args.extend(ids.iter().map(|id| format!("--json-object={id}").into()));
    ctx.qpdf_json(args)?;
    for (number, id) in photos.into_iter().zip(&ids) {
        let file = photo_file(id.split(',').next().unwrap_or_default());
        let photo = std::fs::read(&file)?;
        // A photo that can't be read stays as it is, like it does in PDF viewers.
        let Ok(cleaned) = clean_jpeg(&photo, Orientation::NoTransforms) else { continue };
        if cleaned.len() < photo.len() {
            std::fs::write(&file, cleaned)?;
            let object = changes.entry(number.as_str()).or_insert_with(|| objects[number].clone());
            if let Some(dict) = object["stream"]["dict"].as_object_mut() {
                dict.remove("/Length");
            }
            object["stream"]["datafile"] = file.to_string_lossy().into();
        }
    }
    Ok(())
}

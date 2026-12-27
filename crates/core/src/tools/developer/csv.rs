use std::collections::HashMap;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::RawValue;

use super::{read_file, spaced_json};
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::{Input, Outcome, Tool, choice, toggle};
use crate::tools::extension;
use crate::{Error, Result};

pub const TOOL: Tool = super::tool(
    "csv-json",
    "CSV and JSON",
    "Turn a CSV table into JSON, or a JSON list into a CSV table for Excel.",
    Input::EachFile { extensions: &["csv", "tsv", "txt", "json"] },
    &[
        choice("separator", "Separator", "auto", &[("auto", "Automatic"), (",", "Comma"), (";", "Semicolon"), ("tab", "Tab")])
            .help("Between the columns of the CSV. Excel expects a semicolon in countries that write 1,5 instead of 1.5."),
        toggle("header", "First row has the column names", true).help("For CSV to JSON."),
        toggle("values", "Recognize numbers", true).help("For CSV to JSON. Columns with codes like 007 stay text."),
        toggle("excel", "Mark for Excel", true).help("For JSON to CSV. Excel needs the mark to show letters like é or ş."),
    ],
    convert,
);

fn convert(ctx: &Ctx) -> Result<Outcome> {
    let source = read_file(ctx, ctx.input())?;
    if source.trim().is_empty() {
        return Err(Error::new("This file is empty."));
    }
    let separator = match ctx.values.str("separator") {
        "auto" => None,
        "tab" => Some('\t'),
        other => other.chars().next(),
    };
    let to_json = extension(ctx.input()) != "json";
    let (result, rows) = if to_json { csv_to_json(ctx, &source, separator)? } else { json_to_csv(ctx, &source, separator.unwrap_or(','))? };
    let out = ctx.output(ctx.input(), "", if to_json { "json" } else { "csv" })?;
    std::fs::write(&out.path, result)?;
    Ok(Outcome::file(out.commit()?).with_note(if rows == 1 { "1 row".into() } else { format!("{rows} rows") }))
}

fn csv_to_json(ctx: &Ctx, source: &str, separator: Option<char>) -> Result<(String, usize)> {
    // Excel can write the separator into the first line.
    let (first, rest) = source.split_once('\n').unwrap_or((source, ""));
    let stated = first.trim_end().strip_prefix("sep=").filter(|s| s.chars().count() == 1).and_then(|s| s.chars().next());
    let source = if stated.is_some() { rest } else { source };
    let separator = separator.or(stated).unwrap_or_else(|| {
        let guess = guess_separator(source);
        let name = match guess {
            ';' => "semicolons",
            '\t' => "tabs",
            '|' => "vertical bars",
            _ => "commas",
        };
        ctx.note(format!("Columns were split at {name}."));
        guess
    });

    let mut rows = parse(source, separator, usize::MAX)?;
    let width = rows.iter().map(Vec::len).max().or_fail("This table is empty.")?;
    let names = ctx.values.on("header").then(|| column_names(rows.remove(0), width));
    rows.iter_mut().for_each(|row| row.resize(width, String::new()));
    let plain: Vec<bool> = (0..width).map(|i| ctx.values.on("values") && is_plain(rows.iter().map(|row| row[i].as_str()))).collect();
    let text = |value: &str| serde_json::to_string(value).expect("text is always valid JSON");
    let line = |row: &Vec<String>| {
        let cells = row.iter().zip(&plain).map(|(cell, plain)| match plain {
            true if cell.is_empty() => "null".into(),
            true => cell.clone(),
            false => text(cell),
        });
        match &names {
            Some(names) => {
                format!("{{{}}}", names.iter().zip(cells).map(|(name, cell)| format!("{}:{cell}", text(name))).collect::<Vec<_>>().join(","))
            }
            None => format!("[{}]", cells.collect::<Vec<_>>().join(",")),
        }
    };
    let lines: Vec<String> = rows.iter().map(line).collect();
    Ok((spaced_json(&format!("[{}]", lines.join(",")), 2)?, rows.len()))
}

/// The separator that splits most of the first rows into the same number of columns. A comma loses a
/// tie, because it also stands in numbers and names.
fn guess_separator(source: &str) -> char {
    let score = |separator: &char| {
        let widths: Vec<usize> = parse(source, *separator, 20).unwrap_or_default().iter().map(Vec::len).filter(|width| *width > 1).collect();
        widths.iter().map(|width| widths.iter().filter(|other| *other == width).count()).max().unwrap_or(0)
    };
    ['|', '\t', ';', ','].into_iter().max_by_key(|separator| (score(separator), score(separator) > 0 && *separator != ',')).unwrap_or(',')
}

/// Splits a table into cells. Quoted cells can contain separators, line breaks and doubled quotes.
fn parse(source: &str, separator: char, limit: usize) -> Result<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut chars = source.chars().peekable();
    let mut line = 1;
    while chars.peek().is_some() && rows.len() < limit {
        let mut cell = String::new();
        let quoted = chars.next_if_eq(&'"').is_some();
        if quoted {
            let start = line;
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_none() => break,
                    Some(c) => {
                        line += usize::from(c == '\n');
                        cell.push(c);
                    }
                    None => return Err(Error::new(format!("The quote that opens in line {start} is never closed."))),
                }
            }
        }
        while let Some(c) = chars.next_if(|c| *c != separator && !matches!(c, '\r' | '\n')) {
            cell.push(c);
        }
        let blank = row.is_empty() && cell.is_empty() && !quoted;
        row.push(cell);
        if chars.next_if_eq(&separator).is_some() {
            // The last cell of the file can be an empty one.
            if chars.peek().is_none() {
                row.push(String::new());
            }
            continue;
        }
        chars.next_if_eq(&'\r');
        chars.next_if_eq(&'\n');
        line += 1;
        let done = std::mem::take(&mut row);
        if !blank {
            rows.push(done);
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    Ok(rows)
}

/// Every column needs its own name, or its values would be lost.
fn column_names(mut names: Vec<String>, width: usize) -> Vec<String> {
    names.resize(width, String::new());
    let mut unique: Vec<String> = Vec::new();
    for (i, name) in names.into_iter().enumerate() {
        let name = if name.trim().is_empty() { format!("column {}", i + 1) } else { name };
        let free = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") }).find(|name| !unique.contains(name));
        unique.extend(free);
    }
    unique
}

/// Whether a column holds only numbers, or only true and false. Decided for the whole column, so that
/// 01234 and 90210 don't end up as different types.
fn is_plain<'a>(cells: impl Iterator<Item = &'a str>) -> bool {
    let filled: Vec<&str> = cells.filter(|cell| !cell.is_empty()).collect();
    !filled.is_empty() && (filled.iter().all(|cell| is_number(cell)) || filled.iter().all(|cell| matches!(*cell, "true" | "false")))
}

/// Only what every program reads back unchanged. Longer numbers lose digits, and 007 or +90 are codes.
fn is_number(cell: &str) -> bool {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let (whole, fraction) = cell.split_once('.').map_or((cell, None), |(whole, fraction)| (whole, Some(fraction)));
    let whole = whole.strip_prefix('-').unwrap_or(whole);
    let length = whole.len() + fraction.map_or(0, str::len);
    digits(whole) && fraction.is_none_or(digits) && (whole == "0" || !whole.starts_with('0')) && length <= 15 && cell != "-0"
}

/// The fields of a JSON object in their order, with every value exactly as written.
struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Fields<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Visit;
        impl<'de> Visitor<'de> for Visit {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        deserializer.deserialize_map(Visit)
    }
}

fn json_to_csv(ctx: &Ctx, source: &str, separator: char) -> Result<(String, usize)> {
    let whole: &RawValue = serde_json::from_str(source.trim()).map_err(|e| Error::new(format!("This isn't valid JSON: {e}.")))?;
    // A single object becomes a table with one row.
    let items: Vec<&RawValue> = if whole.get().starts_with('[') { read(whole)? } else { vec![whole] };
    if items.is_empty() {
        return Err(Error::new("This JSON list is empty, so there is nothing to put into a table."));
    }
    let mut names: Vec<String> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    for item in &items {
        let fields = match item.get().as_bytes()[0] {
            b'{' => read::<Fields>(item)?.0,
            b'[' => read::<Vec<&RawValue>>(item)?.into_iter().enumerate().map(|(i, value)| (format!("column {}", i + 1), value)).collect(),
            _ => vec![("value".into(), *item)],
        };
        let mut row = Vec::new();
        for (name, value) in fields {
            let column = *known.entry(name).or_insert_with_key(|name| {
                names.push(name.clone());
                names.len() - 1
            });
            if row.len() <= column {
                row.resize(column + 1, String::new());
            }
            row[column] = match value.get() {
                "null" => String::new(),
                text if text.starts_with('"') => read(value)?,
                other => other.into(),
            };
        }
        rows.push(row);
    }
    // Lists inside a list have no names. Their first row usually is the header already.
    let nameless = items.iter().all(|item| item.get().starts_with('['));
    let count = rows.len();
    let mut out = String::from(if ctx.values.on("excel") { "\u{feff}" } else { "" });
    for mut row in (!nameless).then(|| names.clone()).into_iter().chain(rows) {
        row.resize(names.len(), String::new());
        let cells: Vec<String> = row.iter().map(|cell| quoted(cell, separator, names.len() == 1)).collect();
        out.push_str(&cells.join(&separator.to_string()));
        out.push_str("\r\n");
    }
    Ok((out, count))
}

fn read<'a, T: serde::Deserialize<'a>>(value: &'a RawValue) -> Result<T> {
    serde_json::from_str(value.get()).or_fail("This JSON contains text that can't be read.")
}

/// Quotes a cell where needed. An empty row with one column would look like a blank line.
fn quoted(cell: &str, separator: char, alone: bool) -> String {
    let special = |c: char| c == separator || matches!(c, '"' | '\r' | '\n');
    if cell.contains(special) || cell.trim() != cell || (alone && cell.is_empty()) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.into()
    }
}

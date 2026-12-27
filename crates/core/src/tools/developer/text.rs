use std::collections::HashSet;

use windows::Win32::Foundation::LPARAM;
use windows::Win32::Globalization::{LCMAP_SORTKEY, LCMapStringEx, SORT_DIGITSASNUMBERS};
use windows::core::{HSTRING, PCWSTR};

use crate::Result;
use crate::ctx::Ctx;
use crate::tool::{Input, Outcome, Tool, choice, toggle};

pub const TOOL: Tool = super::tool(
    "text-tools",
    "Text tools",
    "Change upper and lower case, sort lines, remove duplicates or count words.",
    Input::Text { label: "Text" },
    &[
        choice(
            "mode",
            "Do",
            "upper",
            &[
                ("upper", "UPPER CASE"),
                ("lower", "lower case"),
                ("title", "Title Case"),
                ("sort", "Sort lines"),
                ("unique", "Remove duplicate lines"),
                ("trim", "Remove extra spaces"),
                ("count", "Count words and characters"),
            ],
        ),
        choice("language", "Language", "any", &[("any", "Any"), ("tr", "Turkish or Azerbaijani")])
            .when("mode", &["upper", "lower", "title", "sort"])
            .help("Turkish has its own pairs: i and İ, ı and I."),
        toggle("reverse", "Z to A", false).when("mode", &["sort"]),
    ],
    change,
);

fn change(ctx: &Ctx) -> Result<Outcome> {
    let text = ctx.text.as_str();
    let turkish = ctx.values.str("language") == "tr";
    let lines: Vec<&str> = text.lines().collect();
    let join = |lines: &[&str]| lines.join(if text.contains("\r\n") { "\r\n" } else { "\n" });
    Ok(match ctx.values.str("mode") {
        "upper" => Outcome::text(upper(text, turkish)),
        "lower" => Outcome::text(lower(text, turkish)),
        "title" => Outcome::text(title(text, turkish)),
        "sort" => {
            let mut lines = lines;
            lines.sort_by_cached_key(|line| sort_key(line, turkish));
            if ctx.values.on("reverse") {
                lines.reverse();
            }
            Outcome::text(join(&lines))
        }
        "unique" => {
            let mut seen = HashSet::new();
            let kept: Vec<&str> = lines.iter().copied().filter(|line| seen.insert(*line)).collect();
            Outcome::text(join(&kept)).with_note(format!("{} of {} lines were duplicates.", lines.len() - kept.len(), lines.len()))
        }
        "trim" => {
            let lines: Vec<String> = lines.iter().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            Outcome::text(join(&lines).trim())
        }
        _ => Outcome::text(count(text)),
    })
}

fn upper(text: &str, turkish: bool) -> String {
    if turkish { text.replace('i', "İ").to_uppercase() } else { text.to_uppercase() }
}

fn lower(text: &str, turkish: bool) -> String {
    if turkish { text.replace("I\u{307}", "i").replace('I', "ı").replace('İ', "i").to_lowercase() } else { text.to_lowercase() }
}

/// A capital at the start of every word. Apostrophes and accents belong to the word: Don't, not Don'T.
fn title(text: &str, turkish: bool) -> String {
    let inside = |c: char| c.is_alphanumeric() || matches!(c, '\'' | '’' | '\u{300}'..='\u{36f}');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let end = rest.find(|c| !inside(c)).unwrap_or(rest.len());
        if end == 0 {
            out.push(first);
            rest = &rest[first.len_utf8()..];
            continue;
        }
        let word = &rest[..end];
        // A quote at the start isn't the letter to change.
        let start = word.find(char::is_alphanumeric).unwrap_or(0);
        let capital = word[start..].chars().next().map_or(start, |c| start + c.len_utf8());
        out.push_str(&word[..start]);
        out.push_str(&upper(&word[start..capital], turkish));
        out.push_str(&lower(&word[capital..], turkish));
        rest = &rest[end..];
    }
    out
}

/// Follows the rules of the language for I and ı. Without it, Windows sorts Turkish like English.
const NORM_LINGUISTIC_CASING: u32 = 0x0800_0000;

/// Sorts like the Explorer: by the alphabet of the language, and "file 2" before "file 10".
fn sort_key(line: &str, turkish: bool) -> Vec<u8> {
    let line: Vec<u16> = line.encode_utf16().collect();
    let turkish_name = HSTRING::from("tr-TR");
    // Without a name, Windows takes the language of the user.
    let language = if turkish { PCWSTR(turkish_name.as_ptr()) } else { PCWSTR::null() };
    let map = |key: Option<&mut [u16]>| unsafe {
        LCMapStringEx(language, LCMAP_SORTKEY | SORT_DIGITSASNUMBERS.0 | NORM_LINGUISTIC_CASING, &line, key, None, None, LPARAM(0)) as usize
    };
    // The key is made of bytes, although the function takes a buffer of wide characters.
    let mut key = vec![0u16; map(None)];
    let size = map(Some(&mut key));
    key.into_iter().flat_map(u16::to_le_bytes).take(size).collect()
}

fn count(text: &str) -> String {
    let characters = text.chars().filter(|c| !matches!(c, '\r' | '\n')).count();
    let without_spaces = text.chars().filter(|c| !c.is_whitespace()).count();
    let paragraphs = text.lines().map(str::trim).collect::<Vec<_>>().split(|line| line.is_empty()).filter(|part| !part.is_empty()).count();
    format!(
        "Words: {}\nCharacters: {characters}\nCharacters without spaces: {without_spaces}\nLines: {}\nParagraphs: {paragraphs}",
        text.split_whitespace().filter(|word| word.contains(char::is_alphanumeric)).count(),
        text.lines().count(),
    )
}

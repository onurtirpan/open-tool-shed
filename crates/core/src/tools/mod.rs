//! All tools. To add one, write its [`Tool`] in the right file and put it in that file's `TOOLS`.

use crate::tool::Tool;

mod audio;
mod developer;
mod download;
mod image;
mod pdf;
pub(crate) mod smart;
pub(crate) mod speech;
pub(crate) mod video;

pub fn all() -> impl Iterator<Item = &'static Tool> {
    [video::TOOLS, audio::TOOLS, speech::TOOLS, image::TOOLS, smart::TOOLS, pdf::TOOLS, download::TOOLS, developer::TOOLS].into_iter().flatten()
}

pub fn find(id: &str) -> Option<&'static Tool> {
    all().find(|tool| tool.id == id)
}

/// The extension of a path in lower case, without the dot.
fn extension(path: &std::path::Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

/// How many threads AI models get. More than the real cores only slows them down.
fn threads() -> usize {
    let all = std::thread::available_parallelism().map_or(4, |n| n.get());
    (all / 2).clamp(all.min(4), 8)
}

/// "4.2 MB"
fn size_text(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["bytes", "KB", "MB"] {
        if size < 1000.0 {
            return if unit == "bytes" { format!("{bytes} bytes") } else { format!("{size:.1} {unit}") };
        }
        size /= 1000.0;
    }
    format!("{size:.2} GB")
}

/// Saves a compressed file, or keeps only the original when compressing didn't help.
fn commit_if_smaller(pending: crate::output::Pending, original: &std::path::Path) -> crate::Result<crate::tool::Outcome> {
    use crate::tool::Outcome;
    let (before, after) = (std::fs::metadata(original)?.len(), pending.size());
    if after >= before {
        return Ok(Outcome::note("This file is already as small as this setting can make it. Nothing was saved."));
    }
    let saved = 100 - after * 100 / before;
    let note = format!("{} to {}, {saved}% smaller", size_text(before), size_text(after));
    Ok(Outcome::file(pending.commit()?).with_note(note))
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use crate::tool::{Field, FieldKind, Values};

    #[test]
    fn definitions_are_consistent() {
        let mut ids = HashSet::new();
        for tool in super::all() {
            assert!(ids.insert(tool.id), "{} is used twice", tool.id);
            for (i, field) in tool.fields.iter().enumerate() {
                if let Some((key, _)) = field.when {
                    assert!(tool.fields[..i].iter().any(|f| f.key == key), "{}: {} depends on a later field", tool.id, field.key);
                }
            }
            let kind = |key: &str| tool.fields.iter().find(|f| f.key == key).map(|f| f.kind);
            // Fields that belong to another choice than the usual one don't count.
            let is_shown = |field: &Field| {
                field.when.is_none_or(|(key, values)| match kind(key) {
                    Some(FieldKind::Choice { default, .. }) => values.contains(&default),
                    Some(FieldKind::Toggle { default }) => values.contains(&if default { "true" } else { "false" }),
                    _ => false,
                })
            };
            let needs_typing = tool.fields.iter().filter(|f| is_shown(f)).any(|f| f.kind.must_be_given());
            assert_eq!(Values::check(tool.fields, &HashMap::new()).is_ok(), !needs_typing, "{}: defaults", tool.id);
        }
    }
}

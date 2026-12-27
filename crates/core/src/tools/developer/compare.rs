use std::time::{Duration, Instant};

use similar::{Algorithm, DiffOp, DiffTag, capture_diff_slices_deadline, group_diff_ops};

use super::read_file;
use crate::ctx::Ctx;
use crate::tool::{Input, Outcome, Tool, toggle};
use crate::{Error, Result};

const FILES: &[&str] = &[
    "txt",
    "md",
    "log",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "xml",
    "yml",
    "yaml",
    "toml",
    "ini",
    "cfg",
    "conf",
    "properties",
    "reg",
    "srt",
    "vtt",
    "html",
    "htm",
    "css",
    "svg",
    "js",
    "jsx",
    "ts",
    "tsx",
    "vue",
    "py",
    "rs",
    "go",
    "java",
    "kt",
    "swift",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "php",
    "rb",
    "lua",
    "sql",
    "sh",
    "bat",
    "cmd",
    "ps1",
    "tex",
    "diff",
    "patch",
];

pub const TOOL: Tool = super::tool(
    "compare-text",
    "Compare text files",
    "See which lines were added, removed or changed between two files.",
    Input::AllFiles { extensions: FILES, min: 2 },
    &[toggle("spaces", "Ignore spaces", false).help("Also ignores tabs and indentation."), toggle("case", "Ignore upper and lower case", false)],
    compare,
);

fn compare(ctx: &Ctx) -> Result<Outcome> {
    let [old_path, new_path] = ctx.inputs.as_slice() else {
        return Err(Error::new("Choose exactly two files: first the old one, then the new one."));
    };
    let (old_text, new_text) = (read_file(ctx, old_path)?, read_file(ctx, new_path)?);
    let (old, new): (Vec<&str>, Vec<&str>) = (old_text.lines().collect(), new_text.lines().collect());
    let (spaces, case) = (ctx.values.on("spaces"), ctx.values.on("case"));
    let keys = |lines: &[&str]| -> Vec<String> {
        let key = |line: &&str| {
            let line = if spaces { line.split_whitespace().collect() } else { line.to_string() };
            if case { line.to_lowercase() } else { line }
        };
        lines.iter().map(key).collect()
    };
    // Huge files with nothing in common would take minutes. After a while, a rougher result has to do.
    let deadline = Instant::now() + Duration::from_secs(20);
    let changes = capture_diff_slices_deadline(Algorithm::Myers, &keys(&old), &keys(&new), Some(deadline));
    if changes.iter().all(|change| change.tag() == DiffTag::Equal) {
        return Ok(Outcome::note(if old == new {
            if old_text == new_text { "Both files have the same text." } else { "Both files have the same lines. Only the line endings differ." }
        } else {
            "The files only differ in what you chose to ignore."
        }));
    }
    let count = |side: fn(&DiffOp) -> usize| changes.iter().filter(|c| c.tag() != DiffTag::Equal).map(side).sum::<usize>();
    let (added, removed) = (count(|c| c.new_range().len()), count(|c| c.old_range().len()));

    let name = |path: &std::path::Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut text = format!("--- {}\n+++ {}\n", name(old_path), name(new_path));
    for group in group_diff_ops(changes, 3) {
        let (Some(first), Some(last)) = (group.first(), group.last()) else { continue };
        let place = |start: usize, end: usize| if start == end { format!("{start},0") } else { format!("{},{}", start + 1, end - start) };
        let from = place(first.old_range().start, last.old_range().end);
        let to = place(first.new_range().start, last.new_range().end);
        text += &format!("@@ -{from} +{to} @@\n");
        for change in group {
            let mut add = |mark: char, lines: &[&str]| lines.iter().for_each(|line| text.extend([mark.to_string().as_str(), line, "\n"]));
            if change.tag() == DiffTag::Equal {
                add(' ', &new[change.new_range()]);
            } else {
                add('-', &old[change.old_range()]);
                add('+', &new[change.new_range()]);
            }
        }
    }
    let out = ctx.output(new_path, "changes", "diff")?;
    std::fs::write(&out.path, &text)?;
    let note = format!("{added} added and {removed} removed lines. Removed lines start with -, added ones with +.");
    Ok(Outcome { files: vec![out.commit()?], ..Outcome::text(text).with_note(note) })
}

use std::io::Read;
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use qrcode::{EcLevel, QrCode};
use sha2::Digest;
use windows::Win32::Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::output::Pending;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, number, text, toggle};
use crate::{Error, Result};

mod compare;
mod csv;
mod jwt;
mod password;
mod text;
mod time;

const fn tool(
    id: &'static str,
    name: &'static str,
    about: &'static str,
    input: Input,
    fields: &'static [Field],
    run: fn(&Ctx) -> Result<Outcome>,
) -> Tool {
    Tool { id, name, about, category: Category::Developer, input, fields, run }
}

pub const TOOLS: &[Tool] = &[
    tool(
        "qr-code",
        "QR code",
        "Make a QR code from a link or text.",
        Input::Text { label: "Link or text" },
        &[
            choice("format", "Save as", "png", &[("png", "PNG picture"), ("svg", "SVG, for print")]),
            choice("level", "Damage protection", "m", &[("l", "Low"), ("m", "Normal"), ("h", "High, for logos or outdoor use")]),
        ],
        qr_code,
    ),
    tool(
        "json-formatter",
        "JSON formatter",
        "Check JSON and make it readable or compact.",
        Input::Text { label: "JSON" },
        &[choice("style", "Style", "2", &[("2", "Readable, 2 spaces"), ("4", "Readable, 4 spaces"), ("0", "Compact")])],
        format_json,
    ),
    tool(
        "base64",
        "Base64",
        "Encode text as Base64 or decode it.",
        Input::Text { label: "Text or Base64" },
        &[
            choice("mode", "Do", "encode", &[("encode", "Encode"), ("decode", "Decode")]),
            toggle("url", "Safe for links", false).help("Uses - and _ and leaves out the = signs.").when("mode", &["encode"]),
        ],
        base64_text,
    ),
    tool(
        "hash-files",
        "Hash files",
        "Get the checksum of a file, or compare it with a published one.",
        Input::EachFile { extensions: &[] },
        &[text("expected", "Published checksum", "", "Paste it here to compare").help("Optional.")],
        hash_file,
    ),
    tool(
        "uuid",
        "UUIDs",
        "Make unique IDs.",
        Input::None,
        &[
            number("count", "How many", 5.0, [1.0, 1000.0, 1.0], ""),
            choice("version", "Version", "4", &[("4", "Version 4, random"), ("7", "Version 7, sorted by time")]),
        ],
        uuids,
    ),
    tool(
        "url-encode",
        "URL encode and decode",
        "Make text safe for a link, or read an encoded link.",
        Input::Text { label: "Text or link" },
        &[choice("mode", "Do", "encode", &[("encode", "Encode"), ("decode", "Decode")])],
        url_text,
    ),
    password::TOOL,
    csv::TOOL,
    compare::TOOL,
    text::TOOL,
    time::TOOL,
    jwt::TOOL,
];

/// Reads a text file. Most are UTF-8, but older Windows apps write UTF-16, and Excel saves CSV in the
/// code page of the PC.
fn read_file(ctx: &Ctx, path: &Path) -> Result<String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let bytes = std::fs::read(path)?;
    let wide = |bytes: &[u8], join: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.as_chunks().0.iter().map(|b| join(*b)).collect::<Vec<_>>());
    let text = match bytes.as_slice() {
        [0xff, 0xfe, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xef, 0xbb, 0xbf, rest @ ..] | rest => String::from_utf8(rest.to_vec()).unwrap_or_else(|_| {
            ctx.warn(format!("{name} isn't saved as UTF-8, so it was read the way older Windows apps save text. Check letters like é or ş."));
            from_code_page(rest)
        }),
    };
    if text.contains('\0') {
        return Err(Error::new(format!("{name} isn't a text file.")));
    }
    Ok(text)
}

fn from_code_page(bytes: &[u8]) -> String {
    // Every byte becomes at most one unit.
    let mut wide = vec![0; bytes.len()];
    let size = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..size as usize])
}

fn qr_code(ctx: &Ctx) -> Result<Outcome> {
    const QUIET_ZONE: usize = 4;
    const PIXELS: usize = 16;
    let level = match ctx.values.str("level") {
        "l" => EcLevel::L,
        "h" => EcLevel::H,
        _ => EcLevel::M,
    };
    let code = QrCode::with_error_correction_level(ctx.text.trim(), level)
        .or_fail("This text is too long for a QR code. Shorten it or lower the damage protection.")?;
    let svg = code.render::<qrcode::render::svg::Color>().min_dimensions(256, 256).build();
    let format = ctx.values.str("format");
    let out = Pending::file(ctx.out_dir.as_deref().unwrap_or(&ctx.fallback_dir), "QR code", format)?;
    if format == "svg" {
        std::fs::write(&out.path, &svg)?;
    } else {
        let width = code.width();
        let size = ((width + 2 * QUIET_ZONE) * PIXELS) as u32;
        let picture = image::GrayImage::from_fn(size, size, |x, y| {
            let module = |v: u32| (v as usize / PIXELS).checked_sub(QUIET_ZONE).filter(|v| *v < width);
            let dark = matches!((module(x), module(y)), (Some(x), Some(y)) if code[(x, y)] == qrcode::Color::Dark);
            image::Luma([if dark { 0 } else { 255 }])
        });
        picture.save(&out.path).or_fail("The picture could not be saved.")?;
    }
    Ok(Outcome { files: vec![out.commit()?], preview: Some(svg), ..Outcome::default() })
}

fn format_json(ctx: &Ctx) -> Result<Outcome> {
    let indent = ctx.values.str("style").parse().unwrap_or(2);
    Ok(Outcome::text(spaced_json(&ctx.text, indent)?).with_note("Valid JSON"))
}

/// Only changes the spacing. Parsing and writing again would alter long numbers and repeated keys.
fn spaced_json(source: &str, indent: usize) -> Result<String> {
    let source = source.trim_start_matches('\u{feff}').trim();
    serde_json::from_str::<serde::de::IgnoredAny>(source).map_err(|e| Error::new(format!("This isn't valid JSON: {e}.")))?;
    let mut out = String::with_capacity(source.len() * 2);
    let mut depth = 0;
    let mut chars = source.chars().peekable();
    let new_line = |out: &mut String, depth: usize| {
        if indent > 0 {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', indent * depth));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '{' | '[' => {
                out.push(c);
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                if let Some(close) = chars.next_if(|c| matches!(c, '}' | ']')) {
                    out.push(close);
                } else {
                    depth += 1;
                    new_line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth -= 1;
                new_line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                new_line(&mut out, depth);
            }
            ':' => out.push_str(if indent > 0 { ": " } else { ":" }),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    Ok(out)
}

fn base64_text(ctx: &Ctx) -> Result<Outcome> {
    if ctx.values.str("mode") == "encode" {
        let engine = if ctx.values.on("url") { &URL_SAFE_NO_PAD } else { &STANDARD };
        return Ok(Outcome::text(engine.encode(&ctx.text)));
    }
    let clean: String = ctx
        .text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            c => c,
        })
        .collect();
    let bytes = STANDARD_NO_PAD.decode(clean).or_fail("This isn't valid Base64.")?;
    let count = bytes.len();
    String::from_utf8(bytes).map(Outcome::text).map_err(|_| Error::new(format!("This decodes to {count} bytes of binary data, not to text.")))
}

fn hash_file(ctx: &Ctx) -> Result<Outcome> {
    let mut file = std::fs::File::open(ctx.input())?;
    let total = file.metadata()?.len().max(1);
    let (mut md5, mut sha1, mut sha256, mut sha512) = (md5::Md5::new(), sha1::Sha1::new(), sha2::Sha256::new(), sha2::Sha512::new());
    let mut buffer = vec![0; 1 << 20];
    let mut read = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        md5.update(&buffer[..n]);
        sha1.update(&buffer[..n]);
        sha256.update(&buffer[..n]);
        sha512.update(&buffer[..n]);
        read += n as u64;
        ctx.progress(read as f64 / total as f64);
    }
    let hashes =
        [("MD5", hex(&md5.finalize())), ("SHA-1", hex(&sha1.finalize())), ("SHA-256", hex(&sha256.finalize())), ("SHA-512", hex(&sha512.finalize()))];
    let outcome = Outcome::text(hashes.iter().map(|(name, hash)| format!("{name}: {hash}")).collect::<Vec<_>>().join("\n"));
    // People paste "SHA256: ab12...", "ab12... *setup.exe" or "ab 12 ...".
    let expected = ctx.values.str("expected").to_lowercase();
    let joined: String = expected.split_whitespace().collect();
    let mut candidates = expected.split(|c: char| !c.is_ascii_alphanumeric()).chain([joined.as_str()]);
    let found = candidates.find_map(|c| hashes.iter().find(|(_, hash)| hash == c));
    match found {
        _ if expected.is_empty() => Ok(outcome),
        Some((name, _)) => Ok(outcome.with_note(format!("The {name} checksum matches."))),
        None => {
            Err(Error::new("The checksum does NOT match. The file is different from the published one.").detail(outcome.text.unwrap_or_default()))
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn uuids(ctx: &Ctx) -> Result<Outcome> {
    let make = if ctx.values.str("version") == "7" { uuid::Uuid::now_v7 } else { uuid::Uuid::new_v4 };
    Ok(Outcome::text((0..ctx.values.int("count")).map(|_| make().to_string()).collect::<Vec<_>>().join("\n")))
}

fn url_text(ctx: &Ctx) -> Result<Outcome> {
    const KEEP: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
    if ctx.values.str("mode") == "encode" {
        return Ok(Outcome::text(utf8_percent_encode(&ctx.text, KEEP).to_string()));
    }
    let text = percent_decode_str(&ctx.text).decode_utf8().or_fail("This doesn't decode to readable text.")?;
    Ok(Outcome::text(text))
}

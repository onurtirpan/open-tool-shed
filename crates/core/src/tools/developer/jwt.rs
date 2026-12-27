use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::Value;

use super::spaced_json;
use super::time::Date;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::{Input, Outcome, Tool};
use crate::{Error, Result};

pub const TOOL: Tool = super::tool(
    "jwt-decoder",
    "JWT decoder",
    "Read what is inside a JSON Web Token and see when it expires. The token never leaves this PC.",
    Input::Text { label: "Token" },
    &[],
    decode,
);

fn decode(ctx: &Ctx) -> Result<Outcome> {
    let text: String = ctx.text.split_whitespace().collect();
    // People paste the whole header of a request.
    let mut token = text.trim_matches(['"', '\'']);
    for word in ["authorization:", "bearer"] {
        if token.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word)) {
            token = &token[word.len()..];
        }
    }
    let (header, payload) = match token.split('.').collect::<Vec<_>>().as_slice() {
        [header, payload, _] => (part(header)?, part(payload)?),
        [_, _, _, _, _] => return Err(Error::new("This token is encrypted. Only the server with the key can read it.")),
        _ => return Err(Error::new("This isn't a JSON Web Token. It should have three parts with dots between them.")),
    };
    let mut lines = vec![format!("Header\n{header}\n\nPayload\n{payload}\n")];
    let claims: Value = serde_json::from_str(&payload).unwrap_or_default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);
    lines.push(moment(&claims["exp"], now, "Expired", "Expires").unwrap_or("Expires: never, the token has no end date".into()));
    lines.extend(moment(&claims["nbf"], now, "Valid since", "NOT valid before"));
    lines.extend(moment(&claims["iat"], now, "Issued", "Issued in the future"));
    let algorithm = serde_json::from_str::<Value>(&header).ok().and_then(|header| header["alg"].as_str().map(str::to_lowercase));
    ctx.warn(if algorithm.as_deref() == Some("none") {
        "This token has NO signature. Anyone can make one with any content."
    } else {
        "The signature was NOT checked. Anyone can make a token that looks like this, so don't trust its content because of this result."
    });
    Ok(Outcome::text(lines.join("\n")))
}

fn part(text: &str) -> Result<String> {
    const FAILED: &str = "This token is damaged or incomplete. Copy it again.";
    let bytes = URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).or_fail(FAILED)?;
    let json = String::from_utf8(bytes).or_fail(FAILED)?;
    spaced_json(&json, 2).map_err(|e| Error::new(FAILED).detail(e.message))
}

/// "Expired: 2026-01-31 14:30:00 UTC, 3 days ago"
fn moment(claim: &Value, now: i64, past: &str, future: &str) -> Option<String> {
    let seconds = match claim {
        Value::Null => return None,
        claim => claim.as_f64().filter(|seconds| seconds.abs() < 1e12),
    };
    let Some((seconds, date)) = seconds.and_then(|s| Some((s as i64, Date::utc(s as i64 * 1000)?))) else {
        return Some(format!("{future}: {claim} isn't a valid time in seconds"));
    };
    let distance = distance(now.abs_diff(seconds));
    Some(if seconds <= now {
        format!("{past}: {} UTC, {distance} ago", date.text())
    } else {
        format!("{future}: {} UTC, in {distance}", date.text())
    })
}

fn distance(seconds: u64) -> String {
    let (size, unit) = match seconds {
        0..60 => (1, "second"),
        60..3600 => (60, "minute"),
        3600..86_400 => (3600, "hour"),
        86_400..63_072_000 => (86_400, "day"),
        _ => (31_536_000, "year"),
    };
    let count = seconds / size;
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

use windows::Win32::Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom};

use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::{Input, Outcome, Tool, choice, number, toggle};
use crate::{Error, Result};

pub const TOOL: Tool = super::tool(
    "password-generator",
    "Password generator",
    "Make strong random passwords. They are made on this PC and stored nowhere.",
    Input::None,
    &[
        choice("kind", "Kind", "characters", &[("characters", "Random characters"), ("words", "Words, easy to remember and type")]),
        number("length", "Length", 20.0, [4.0, 128.0, 1.0], "characters").when("kind", &["characters"]),
        toggle("letters", "Letters", true).when("kind", &["characters"]),
        toggle("digits", "Digits", true).when("kind", &["characters"]),
        toggle("symbols", "Symbols", true).when("kind", &["characters"]),
        toggle("clear", "Easy to read", false)
            .when("kind", &["characters"])
            .help("Leaves out characters that look alike, such as 0 and O or 1 and l."),
        number("words", "Words", 6.0, [3.0, 20.0, 1.0], "").when("kind", &["words"]),
        number("count", "How many", 5.0, [1.0, 100.0, 1.0], ""),
    ],
    generate,
);

/// 2048 common English words of 3 to 8 letters, after a few lines with their license.
const WORDS: &str = include_str!("words.txt");

fn generate(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    let make: Box<dyn Fn() -> Result<String>> = if v.str("kind") == "words" {
        let words: Vec<&str> = WORDS.lines().filter(|line| !line.starts_with('#')).collect();
        let count = v.int("words");
        ctx.note(strength(count, words.len()));
        Box::new(move || Ok((0..count).map(|_| Ok(words[below(words.len())?])).collect::<Result<Vec<_>>>()?.join("-")))
    } else {
        let sets = character_sets(ctx);
        if sets.is_empty() {
            return Err(Error::new("Turn on letters, digits or symbols."));
        }
        let all: Vec<char> = sets.concat();
        let length = v.int("length");
        ctx.note(strength(length, all.len()));
        // Many websites want one of each kind. Drawing again until that is so keeps every such
        // password equally likely.
        Box::new(move || {
            loop {
                let password: Vec<char> = (0..length).map(|_| Ok(all[below(all.len())?])).collect::<Result<_>>()?;
                if sets.iter().all(|set| set.iter().any(|c| password.contains(c))) {
                    return Ok(password.into_iter().collect());
                }
            }
        })
    };
    let passwords: Vec<String> = (0..v.int("count")).map(|_| make()).collect::<Result<_>>()?;
    Ok(Outcome::text(passwords.join("\n")))
}

fn character_sets(ctx: &Ctx) -> Vec<Vec<char>> {
    const LOOK_ALIKE: &str = "0Oo1lI|";
    const SETS: &[(&str, &str)] = &[
        ("letters", "abcdefghijklmnopqrstuvwxyz"),
        ("letters", "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        ("digits", "0123456789"),
        ("symbols", "!#$%&*+-./:;=?@_|~()[]{}"),
    ];
    let clear = ctx.values.on("clear");
    SETS.iter().filter(|(key, _)| ctx.values.on(key)).map(|(_, set)| set.chars().filter(|c| !clear || !LOOK_ALIKE.contains(*c)).collect()).collect()
}

fn strength(parts: u32, choices: usize) -> String {
    let bits = f64::from(parts) * (choices as f64).log2();
    let verdict = match bits {
        ..50.0 => "Weak. Make it longer",
        50.0..75.0 => "Good for most accounts",
        _ => "Very strong",
    };
    format!("{verdict} (about {bits:.0} bits).")
}

/// A random number from 0 to `limit` - 1 from the random source of Windows.
fn below(limit: usize) -> Result<usize> {
    let limit = limit as u32;
    // The highest numbers would make the first choices a little more likely, so they are drawn again.
    let fair = u32::MAX - u32::MAX % limit;
    loop {
        let mut bytes = [0; 4];
        unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().or_fail("Windows could not make random numbers.")?;
        let number = u32::from_le_bytes(bytes);
        if number < fair {
            return Ok((number % limit) as usize);
        }
    }
}

use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx, TzSpecificLocalTimeToSystemTimeEx,
};

use crate::ctx::Ctx;
use crate::tool::{Input, Outcome, Tool, choice};
use crate::{Error, Result};

pub const TOOL: Tool = super::tool(
    "timestamp",
    "Timestamp",
    "Turn a Unix time into a date, or a date into a Unix time.",
    Input::Text { label: "Unix time or date, like 1767225600 or 2026-01-01 12:00" },
    &[
        choice("unit", "Numbers are", "auto", &[("auto", "Recognized by their length"), ("s", "Seconds"), ("ms", "Milliseconds")]),
        choice("zone", "Dates are", "local", &[("local", "In the time zone of this PC"), ("utc", "In UTC")])
            .help("Not needed for dates that end in Z or an offset like +03:00."),
    ],
    convert,
);

fn convert(ctx: &Ctx) -> Result<Outcome> {
    let text = ctx.text.trim();
    let millis = match text.parse::<f64>() {
        Ok(number) if text.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'.')) => {
            (number * scale(number, ctx.values.str("unit"))).round() as i64
        }
        _ => parse_date(text, ctx.values.str("zone") == "utc")?,
    };
    let (Some(utc), Some(local)) = (Date::utc(millis), Date::local(millis)) else {
        return Err(Error::new(
            "Windows can only show dates from the year 1601 to 30827. Check the number, or whether it is in seconds or milliseconds.",
        ));
    };
    let lines = [
        format!("UTC: {}, {}", utc.weekday(), utc.text()),
        format!("This PC: {}, {} (UTC{})", local.weekday(), local.text(), local.offset(millis)),
        format!("ISO 8601: {}Z", utc.text().replace(' ', "T")),
        format!("Unix seconds: {}", millis.div_euclid(1000)),
        format!("Unix milliseconds: {millis}"),
    ];
    Ok(Outcome::text(lines.join("\n")))
}

/// Today's Unix time has 10 digits in seconds, 13 in milliseconds, 16 in microseconds and 19 in nanoseconds.
fn scale(number: f64, unit: &str) -> f64 {
    match unit {
        "s" => 1000.0,
        "ms" => 1.0,
        _ => match number.abs() {
            ..1e11 => 1000.0,
            1e11..1e14 => 1.0,
            1e14..1e17 => 1e-3,
            _ => 1e-6,
        },
    }
}

/// "2026-01-01", "2026-01-01 12:00:30.5" or "2026-01-01T12:00+03:00" to Unix milliseconds.
fn parse_date(text: &str, utc: bool) -> Result<i64> {
    let unknown = || Error::new("This isn't a Unix time or a date like 2026-01-31 or 2026-01-31 14:30:00.");
    let upper = text.to_ascii_uppercase();
    let plain = upper.trim_end_matches("UTC").trim_end_matches("GMT").trim_end_matches('Z').trim_end();
    let (day, clock) = plain.split_once(['T', ' ']).unwrap_or((plain, ""));
    let clock: String = clock.split_whitespace().collect();
    let (clock, offset) = clock.find(['+', '-']).map_or((clock.as_str(), None), |at| (&clock[..at], Some(&clock[at..])));

    let day: Vec<u16> = numbers(day, ['-', '/', '.']).ok_or_else(unknown)?;
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let clock: Vec<u16> = if clock.is_empty() { Vec::new() } else { numbers(clock, [':'; 3]).ok_or_else(unknown)? };
    let ([year, month, date], true) = (day.as_slice(), clock.len() != 1 && clock.len() <= 3) else { return Err(unknown()) };
    let fraction: f64 = format!("0.{fraction}").parse().map_err(|_| unknown())?;
    let part = |i: usize| clock.get(i).copied().unwrap_or(0);
    let date = Date(SYSTEMTIME {
        wYear: *year,
        wMonth: *month,
        wDay: *date,
        wHour: part(0),
        wMinute: part(1),
        wSecond: part(2),
        wMilliseconds: (fraction * 1000.0) as u16,
        ..Default::default()
    });
    let millis = date.millis().ok_or_else(|| Error::new("Windows doesn't know this date. Check the day, month and time."))?;
    match offset {
        Some(offset) => Ok(millis - offset_minutes(offset).ok_or_else(unknown)? * 60_000),
        None if utc || plain.len() < text.len() => Ok(millis),
        None => date.taken_as_local().and_then(|date| date.millis()).ok_or_else(unknown),
    }
}

fn numbers(text: &str, separators: [char; 3]) -> Option<Vec<u16>> {
    text.split(separators).map(|part| part.parse().ok()).collect()
}

/// "+03:00", "+0300" or "+03" to minutes.
fn offset_minutes(text: &str) -> Option<i64> {
    let digits = text[1..].replace(':', "");
    let number: i64 = digits.parse().ok().filter(|_| digits.bytes().all(|b| b.is_ascii_digit()))?;
    let minutes = match digits.len() {
        1 | 2 => number * 60,
        4 => number / 100 * 60 + number % 100,
        _ => return None,
    };
    // No place on Earth is further away.
    if minutes > 14 * 60 || number % 100 > 59 && digits.len() == 4 {
        return None;
    }
    Some(if text.starts_with('-') { -minutes } else { minutes })
}

/// A moment on the calendar. Windows does the calculation, and it knows when each time zone changed its rules.
pub struct Date(SYSTEMTIME);

/// Windows counts in steps of 100 nanoseconds from the year 1601.
const STEPS: i64 = 10_000;
const FROM_1601_TO_1970: i64 = 116_444_736_000_000_000;

impl Date {
    pub fn utc(millis: i64) -> Option<Self> {
        let steps = millis.checked_mul(STEPS)?.checked_add(FROM_1601_TO_1970).filter(|steps| *steps >= 0)?;
        let time = FILETIME { dwLowDateTime: steps as u32, dwHighDateTime: (steps >> 32) as u32 };
        let mut date = SYSTEMTIME::default();
        unsafe { FileTimeToSystemTime(&time, &mut date) }.ok()?;
        Some(Self(date))
    }

    fn local(millis: i64) -> Option<Self> {
        let mut local = SYSTEMTIME::default();
        unsafe { SystemTimeToTzSpecificLocalTimeEx(None, &Self::utc(millis)?.0, &mut local) }.ok()?;
        Some(Self(local))
    }

    fn taken_as_local(&self) -> Option<Self> {
        let mut utc = SYSTEMTIME::default();
        unsafe { TzSpecificLocalTimeToSystemTimeEx(None, &self.0, &mut utc) }.ok()?;
        Some(Self(utc))
    }

    /// Unix milliseconds, if this date exists and is meant in UTC.
    fn millis(&self) -> Option<i64> {
        let mut time = FILETIME::default();
        unsafe { SystemTimeToFileTime(&self.0, &mut time) }.ok()?;
        let steps = i64::from(time.dwHighDateTime) << 32 | i64::from(time.dwLowDateTime);
        Some((steps - FROM_1601_TO_1970).div_euclid(STEPS))
    }

    /// "2026-01-31 14:30:00", with milliseconds if there are any.
    pub fn text(&self) -> String {
        let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, wSecond, wMilliseconds, .. } = self.0;
        let fraction = if wMilliseconds == 0 { String::new() } else { format!(".{wMilliseconds:03}") };
        format!("{wYear:04}-{wMonth:02}-{wDay:02} {wHour:02}:{wMinute:02}:{wSecond:02}{fraction}")
    }

    fn weekday(&self) -> &'static str {
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][usize::from(self.0.wDayOfWeek)]
    }

    /// How far this local time is ahead of UTC, like "+03:00".
    fn offset(&self, millis: i64) -> String {
        let minutes = (self.millis().unwrap_or(millis) - millis) / 60_000;
        format!("{}{:02}:{:02}", if minutes < 0 { '-' } else { '+' }, minutes.abs() / 60, minutes.abs() % 60)
    }
}

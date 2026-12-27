//! What a tool is: its name, the files it takes, its options and the function that runs it.
//! The UI builds its forms from these definitions, so a new tool needs no UI code.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ctx::Ctx;
use crate::{Error, Result};

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Video,
    Audio,
    Images,
    Pdf,
    Download,
    Developer,
}

#[derive(Serialize, Clone, Copy)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Input {
    /// One job per file.
    EachFile { extensions: &'static [&'static str] },
    /// One job for all files together, in the order given.
    AllFiles { extensions: &'static [&'static str], min: usize },
    /// Text typed into the app.
    Text { label: &'static str },
    /// Nothing but options.
    None,
}

/// What a finished job hands back.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub files: Vec<PathBuf>,
    pub text: Option<String>,
    /// SVG markup shown in the app.
    pub preview: Option<String>,
    pub note: Option<String>,
    /// Something the user has to know before trusting the result.
    #[serde(default)]
    pub warning: Option<String>,
}

impl Outcome {
    pub fn file(path: PathBuf) -> Self {
        Self { files: vec![path], ..Self::default() }
    }

    pub fn text(text: impl Into<String>) -> Self {
        Self { text: Some(text.into()), ..Self::default() }
    }

    pub fn note(note: impl Into<String>) -> Self {
        Self::default().with_note(note)
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

#[derive(Serialize, Clone, Copy)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub category: Category,
    pub input: Input,
    pub fields: &'static [Field],
    #[serde(skip)]
    pub run: fn(&Ctx) -> Result<Outcome>,
}

#[derive(Serialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub key: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// Only shown (and only used) while another field has one of these values.
    pub when: Option<(&'static str, &'static [&'static str])>,
    #[serde(flatten)]
    pub kind: FieldKind,
}

#[derive(Serialize, Clone, Copy)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FieldKind {
    Choice {
        options: &'static [(&'static str, &'static str)],
        default: &'static str,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
        default: f64,
    },
    Toggle {
        default: bool,
    },
    Text {
        placeholder: &'static str,
        default: &'static str,
        required: bool,
    },
    /// A second file next to the main one, like subtitles for a video.
    File {
        extensions: &'static [&'static str],
        required: bool,
    },
    /// Seconds, or h:mm:ss. Empty means "not set".
    Time {
        placeholder: &'static str,
    },
    Password,
}

impl FieldKind {
    /// Whether the tool can't run before somebody fills this in.
    pub fn must_be_given(&self) -> bool {
        matches!(self, Self::Password | Self::File { required: true, .. } | Self::Text { required: true, default: "", .. })
    }
}

pub const fn choice(key: &'static str, label: &'static str, default: &'static str, options: &'static [(&'static str, &'static str)]) -> Field {
    field(key, label, FieldKind::Choice { options, default })
}

pub const fn number(key: &'static str, label: &'static str, default: f64, range: [f64; 3], unit: &'static str) -> Field {
    field(key, label, FieldKind::Number { min: range[0], max: range[1], step: range[2], unit, default })
}

pub const fn toggle(key: &'static str, label: &'static str, default: bool) -> Field {
    field(key, label, FieldKind::Toggle { default })
}

pub const fn text(key: &'static str, label: &'static str, default: &'static str, placeholder: &'static str) -> Field {
    field(key, label, FieldKind::Text { placeholder, default, required: false })
}

pub const fn time(key: &'static str, label: &'static str, placeholder: &'static str) -> Field {
    field(key, label, FieldKind::Time { placeholder })
}

pub const fn file(key: &'static str, label: &'static str, extensions: &'static [&'static str]) -> Field {
    field(key, label, FieldKind::File { extensions, required: false })
}

pub const fn password(key: &'static str, label: &'static str) -> Field {
    field(key, label, FieldKind::Password)
}

const fn field(key: &'static str, label: &'static str, kind: FieldKind) -> Field {
    Field { key, label, help: "", when: None, kind }
}

impl Field {
    pub const fn help(mut self, help: &'static str) -> Self {
        self.help = help;
        self
    }

    pub const fn when(mut self, key: &'static str, values: &'static [&'static str]) -> Self {
        self.when = Some((key, values));
        self
    }

    pub const fn required(mut self) -> Self {
        if let FieldKind::Text { placeholder, default, .. } = self.kind {
            self.kind = FieldKind::Text { placeholder, default, required: true };
        } else if let FieldKind::File { extensions, .. } = self.kind {
            self.kind = FieldKind::File { extensions, required: true };
        }
        self
    }

    fn default_value(&self) -> Value {
        match self.kind {
            FieldKind::Choice { default, .. } | FieldKind::Text { default, .. } => default.into(),
            FieldKind::Number { default, .. } => default.into(),
            FieldKind::Toggle { default } => default.into(),
            FieldKind::Time { .. } | FieldKind::File { .. } | FieldKind::Password => "".into(),
        }
    }

    fn check(&self, value: &Value) -> Result<()> {
        let ok = match self.kind {
            FieldKind::Choice { options, .. } => value.as_str().is_some_and(|v| options.iter().any(|(key, _)| *key == v)),
            FieldKind::Number { min, max, .. } => {
                return match value.as_f64() {
                    Some(n) if (min..=max).contains(&n) => Ok(()),
                    _ => Err(Error::new(format!("{}: enter a number from {min} to {max}.", self.label))),
                };
            }
            FieldKind::Toggle { .. } => value.is_boolean(),
            FieldKind::Text { required, .. } => {
                if required && value.as_str().is_some_and(|v| v.trim().is_empty()) {
                    return Err(Error::new(format!("{}: this can't be empty.", self.label)));
                }
                value.is_string()
            }
            FieldKind::File { extensions, required } => {
                let text = value.as_str().unwrap_or_default();
                let path = Path::new(text);
                let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
                let problem = if text.is_empty() {
                    if !required {
                        return Ok(());
                    }
                    "choose a file.".into()
                } else if !path.is_absolute() || !path.is_file() {
                    "this file could not be found.".into()
                } else if !extensions.contains(&extension.as_str()) {
                    format!("this has to be one of these: {}.", extensions.join(", "))
                } else {
                    return Ok(());
                };
                return Err(Error::new(format!("{}: {problem}", self.label)));
            }
            FieldKind::Password => match value.as_str() {
                Some("") => return Err(Error::new(format!("{}: this can't be empty.", self.label))),
                Some(v) if v.contains(['\r', '\n', '\0']) => false,
                other => other.is_some(),
            },
            FieldKind::Time { .. } => {
                let text = value.as_str().unwrap_or("-");
                if !text.trim().is_empty() && parse_time(text).is_none() {
                    return Err(Error::new(format!("{}: write a time like 90, 1:30 or 1:02:03.", self.label)));
                }
                true
            }
        };
        if ok { Ok(()) } else { Err(Error::new(format!("{}: this value isn't valid.", self.label))) }
    }
}

/// Option values, checked against the tool's fields. Tools can rely on them being present and in range.
#[derive(Debug, Clone, Default)]
pub struct Values(HashMap<&'static str, Value>);

impl Values {
    pub fn check(fields: &[Field], given: &HashMap<String, Value>) -> Result<Self> {
        if let Some(unknown) = given.keys().find(|k| !fields.iter().any(|f| f.key == k.as_str())) {
            return Err(Error::new("The tool got an option it doesn't know.").detail(unknown));
        }
        let mut values = Self::default();
        for field in fields {
            // A hidden field keeps its default, whatever was typed into it before.
            let hidden = field.when.is_some_and(|(key, allowed)| !allowed.contains(&values.choice_or_bool(key)));
            match given.get(field.key) {
                Some(value) if !hidden => {
                    field.check(value)?;
                    values.0.insert(field.key, value.clone());
                }
                _ => {
                    let value = field.default_value();
                    if !hidden {
                        field.check(&value)?;
                    }
                    values.0.insert(field.key, value);
                }
            }
        }
        Ok(values)
    }

    fn choice_or_bool(&self, key: &str) -> &str {
        match self.0.get(key) {
            Some(Value::Bool(true)) => "true",
            Some(Value::Bool(false)) => "false",
            Some(Value::String(s)) => s,
            _ => "",
        }
    }

    fn get(&self, key: &str) -> &Value {
        self.0.get(key).unwrap_or_else(|| panic!("tool reads undeclared option {key}"))
    }

    pub fn str(&self, key: &str) -> &str {
        self.get(key).as_str().unwrap_or_default().trim()
    }

    /// Exactly as typed, spaces included.
    pub fn raw(&self, key: &str) -> &str {
        self.get(key).as_str().unwrap_or_default()
    }

    pub fn num(&self, key: &str) -> f64 {
        self.get(key).as_f64().unwrap_or_default()
    }

    pub fn int(&self, key: &str) -> u32 {
        self.num(key).round() as u32
    }

    pub fn on(&self, key: &str) -> bool {
        self.get(key).as_bool().unwrap_or_default()
    }

    pub fn path(&self, key: &str) -> Option<PathBuf> {
        Some(self.str(key)).filter(|path| !path.is_empty()).map(Into::into)
    }

    pub fn seconds(&self, key: &str) -> Option<f64> {
        parse_time(self.str(key))
    }
}

/// "90", "1:30", "1:02:03.5" to seconds.
pub fn parse_time(text: &str) -> Option<f64> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, part) in parts.iter().enumerate() {
        let digits_only = part.chars().all(|c| c.is_ascii_digit() || (c == '.' && i == parts.len() - 1));
        let value: f64 = part.parse().ok()?;
        if !digits_only || (i > 0 && value >= 60.0) {
            return None;
        }
        total = total * 60.0 + value;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIELDS: &[Field] = &[
        choice("mode", "Mode", "a", &[("a", "A"), ("b", "B")]),
        number("size", "Size", 5.0, [1.0, 10.0, 1.0], "MB").when("mode", &["b"]),
        time("start", "Start", ""),
    ];

    fn check(json: Value) -> Result<Values> {
        Values::check(FIELDS, &serde_json::from_value(json).unwrap())
    }

    #[test]
    fn fills_in_defaults() {
        let v = check(json!({})).unwrap();
        assert_eq!((v.str("mode"), v.num("size"), v.seconds("start")), ("a", 5.0, None));
    }

    #[test]
    fn rejects_bad_values() {
        assert!(check(json!({"mode": "c"})).is_err());
        assert!(check(json!({"mode": 1})).is_err());
        assert!(check(json!({"mode": "b", "size": 11})).is_err());
        assert!(check(json!({"start": "1:75"})).is_err());
        assert!(check(json!({"nope": 1})).is_err());
    }

    #[test]
    fn hidden_fields_are_ignored() {
        assert_eq!(check(json!({"mode": "a", "size": 99})).unwrap().num("size"), 5.0);
    }

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("90"), Some(90.0));
        assert_eq!(parse_time(" 1:02:03.5 "), Some(3723.5));
        for bad in ["", "-1", "1:60", "1e3", "a", "1:2:3:4", "1.5:10", "inf", "nan"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }
}

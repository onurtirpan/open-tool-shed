//! The text recognition built into Windows.

use image::DynamicImage;
use image::imageops::FilterType;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::{OcrEngine, OcrLine};
use windows::Storage::Streams::DataWriter;

use crate::error::OrFail;
use crate::tool::{Field, text};
use crate::{Error, Result};

pub const LANGUAGE: Field = text("language", "Language", "", "Automatic")
    .help("A code like en, tr or de. Windows needs that language installed. Empty uses your Windows languages.");

/// What was read in a picture. All positions are in pixels of a picture that is `width` by `height`.
pub struct Reading {
    pub lines: Vec<Line>,
    /// Windows straightens a crooked picture before it reads. The positions belong to the straight one,
    /// which was turned around its center by this many degrees, clockwise.
    pub angle: f32,
    pub width: f32,
    pub height: f32,
}

pub struct Line {
    pub text: String,
    pub words: Vec<Word>,
}

pub struct Word {
    pub text: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Reading {
    pub fn text(&self) -> String {
        self.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n")
    }
}

/// Reads a picture without transparent parts. An empty language means the languages of the Windows user.
pub fn recognize(image: &DynamicImage, language: &str) -> Result<Reading> {
    let engine = engine(language)?;
    let limit = OcrEngine::MaxImageDimension().unwrap_or(2600);
    let gray = if image.width().max(image.height()) > limit { image.resize(limit, limit, FilterType::Triangle) } else { image.clone() }.into_luma8();
    let read = || -> windows::core::Result<Reading> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(gray.as_raw())?;
        let bitmap =
            SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Gray8, gray.width() as i32, gray.height() as i32)?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        Ok(Reading {
            lines: result.Lines()?.into_iter().map(|line| read_line(&line)).collect::<windows::core::Result<_>>()?,
            // Missing when Windows couldn't tell.
            angle: result.TextAngle().and_then(|angle| angle.Value()).unwrap_or(0.0) as f32,
            width: gray.width() as f32,
            height: gray.height() as f32,
        })
    };
    read().or_fail("The text recognition of Windows could not read this picture.")
}

fn read_line(line: &OcrLine) -> windows::core::Result<Line> {
    let words = line.Words()?.into_iter().map(|word| {
        let place = word.BoundingRect()?;
        Ok(Word { text: word.Text()?.to_string(), x: place.X, y: place.Y, width: place.Width, height: place.Height })
    });
    Ok(Line { text: line.Text()?.to_string(), words: words.collect::<windows::core::Result<_>>()? })
}

fn engine(language: &str) -> Result<OcrEngine> {
    let engine = if language.is_empty() {
        OcrEngine::TryCreateFromUserProfileLanguages()
    } else {
        Language::CreateLanguage(&language.into()).and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
    };
    engine.map_err(|e| {
        let installed: Vec<String> = OcrEngine::AvailableRecognizerLanguages()
            .map(|list| list.into_iter().filter_map(|l| Some(l.LanguageTag().ok()?.to_string())).collect())
            .unwrap_or_default();
        let hint = if installed.is_empty() { "none".into() } else { installed.join(", ") };
        Error::new(format!("Windows can't read this language yet. Add it in Windows Settings under Time & language. Installed now: {hint}."))
            .detail(e)
    })
}

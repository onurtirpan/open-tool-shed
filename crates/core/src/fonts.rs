//! Fonts that come with Windows, chosen by the letters a text needs.

use std::path::{Path, PathBuf};

use skrifa::instance::{LocationRef, Size};
use skrifa::{FontRef, MetadataProvider};

use crate::Result;
use crate::error::OrFail;

// Latin, Greek, Cyrillic, Arabic and Hebrew first, then Chinese, Japanese, Korean, Indic, Thai and symbols.
pub const NORMAL: &[&str] = &[
    "segoeui.ttf",
    "arial.ttf",
    "msyh.ttc",
    "YuGothM.ttc",
    "msgothic.ttc",
    "malgun.ttf",
    "Nirmala.ttc",
    "Nirmala.ttf",
    "LeelawUI.ttf",
    "seguisym.ttf",
];
pub const BOLD: &[&str] = &[
    "segoeuib.ttf",
    "arialbd.ttf",
    "msyhbd.ttc",
    "YuGothB.ttc",
    "msgothic.ttc",
    "malgunbd.ttf",
    "Nirmala.ttc",
    "NirmalaB.ttf",
    "LeelaUIb.ttf",
    "LeelawUI.ttf",
    "seguisym.ttf",
];

pub struct WindowsFont {
    pub path: PathBuf,
    pub data: Vec<u8>,
}

impl WindowsFont {
    /// The first font of the list that has every letter of the text.
    pub fn for_text(fonts: &[&str], text: &str) -> Result<Self> {
        Self::among(fonts, text).or_fail("No font on this PC has all of these letters. Try simpler text.")
    }

    pub fn among(fonts: &[&str], text: &str) -> Option<Self> {
        let folder = Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
        fonts
            .iter()
            .map(|name| folder.join(name))
            .filter_map(|path| Some(Self { data: std::fs::read(&path).ok()?, path }))
            .find(|font| font.covers(text))
    }

    pub fn covers(&self, text: &str) -> bool {
        self.outlines().is_some_and(|font| text.chars().all(|c| c.is_whitespace() || font.charmap().map(c).is_some()))
    }

    pub fn width(&self, text: &str, size: f32) -> f32 {
        let Some(font) = self.outlines() else { return 0.0 };
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
        text.chars().filter_map(|c| metrics.advance_width(font.charmap().map(c)?)).sum()
    }

    /// How far the ink of a text reaches below and above its base line, at a size of 1.
    pub fn ink(&self, text: &str) -> (f32, f32) {
        let Some(font) = self.outlines() else { return (0.0, 0.0) };
        let metrics = font.glyph_metrics(Size::new(1.0), LocationRef::default());
        let bounds = text.chars().filter_map(|c| metrics.bounds(font.charmap().map(c)?));
        bounds.fold((0.0, 0.0), |(low, high), b| (b.y_min.min(low), b.y_max.max(high)))
    }

    fn outlines(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, 0).ok()
    }
}

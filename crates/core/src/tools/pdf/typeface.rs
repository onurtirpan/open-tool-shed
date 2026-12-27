use std::path::Path;
use std::sync::Arc;

use krilla::color::rgb;
use krilla::geom::Point;
use krilla::num::NormalizedF32;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};
use skrifa::instance::LocationRef;
use skrifa::{FontRef, MetadataProvider};

use crate::Result;
use crate::error::OrFail;

/// A font installed with Windows that has every letter of the text.
pub struct Typeface {
    font: Font,
    data: Arc<Vec<u8>>,
    index: u32,
}

impl Typeface {
    pub fn for_text(text: &str) -> Result<Self> {
        // Latin, Greek, Cyrillic, Arabic and Hebrew first, then Chinese, Japanese, Korean, Indic, Thai and symbols.
        const FONTS: &[&str] = &[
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
        Self::among(FONTS, text).or_fail("No font on this PC has all of these letters. Try simpler text.")
    }

    /// The first of these font files that has every letter.
    pub fn among(files: &[&str], text: &str) -> Option<Self> {
        let folder = Path::new(&std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join("Fonts");
        for name in files {
            let Ok(data) = std::fs::read(folder.join(name)) else { continue };
            let data = Arc::new(data);
            let face = Font::new(data.clone().into(), 0).map(|font| Self { font, data, index: 0 });
            if let Some(face) = face.filter(|face| face.covers(text)) {
                return Some(face);
            }
        }
        None
    }

    pub fn covers(&self, text: &str) -> bool {
        self.outlines().is_some_and(|font| text.chars().all(|c| c.is_whitespace() || font.charmap().map(c).is_some()))
    }

    fn outlines(&self) -> Option<FontRef<'_>> {
        FontRef::from_index(&self.data, self.index).ok()
    }

    /// How far the ink of a text reaches below and above its base line, at a size of 1.
    pub fn ink(&self, text: &str) -> (f32, f32) {
        let Some(font) = self.outlines() else { return (0.0, 0.0) };
        let metrics = font.glyph_metrics(skrifa::instance::Size::new(1.0), LocationRef::default());
        let bounds = text.chars().filter_map(|c| metrics.bounds(font.charmap().map(c)?));
        bounds.fold((0.0, 0.0), |(low, high), b| (b.y_min.min(low), b.y_max.max(high)))
    }

    pub fn width(&self, text: &str, points: f32) -> f32 {
        let Some(font) = self.outlines() else { return 0.0 };
        let metrics = font.glyph_metrics(skrifa::instance::Size::new(points), LocationRef::default());
        text.chars().filter_map(|c| metrics.advance_width(font.charmap().map(c)?)).sum()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, surface: &mut Surface, text: &str, x: f32, y: f32, points: f32, color: rgb::Color, opacity: f32) {
        surface.set_fill(Some(Fill {
            paint: color.into(),
            opacity: NormalizedF32::new(opacity).unwrap_or(NormalizedF32::ONE),
            rule: Default::default(),
        }));
        surface.draw_text(Point::from_xy(x, y), self.font.clone(), points, text, false, TextDirection::Auto);
    }
}

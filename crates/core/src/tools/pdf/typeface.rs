use std::ops::Deref;

use krilla::color::rgb;
use krilla::geom::Point;
use krilla::num::NormalizedF32;
use krilla::paint::Fill;
use krilla::surface::Surface;
use krilla::text::{Font, TextDirection};

use crate::Result;
use crate::error::OrFail;
use crate::fonts::{self, WindowsFont};

/// A font that PDFs can be written with.
pub struct Typeface {
    file: WindowsFont,
    font: Font,
}

impl Typeface {
    pub fn for_text(text: &str) -> Result<Self> {
        Self::new(WindowsFont::for_text(fonts::NORMAL, text)?).or_fail("Windows has a font for this text, but it can't be used in a PDF.")
    }

    /// The first of these font files that has every letter.
    pub fn among(files: &[&str], text: &str) -> Option<Self> {
        Self::new(WindowsFont::among(files, text)?)
    }

    fn new(file: WindowsFont) -> Option<Self> {
        Some(Self { font: Font::new(file.data.clone().into(), 0)?, file })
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

impl Deref for Typeface {
    type Target = WindowsFont;

    fn deref(&self) -> &WindowsFont {
        &self.file
    }
}

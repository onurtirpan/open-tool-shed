use image::imageops::{self, FilterType};
use image::{GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use krilla::color::rgb;
use krilla::geom::{Size, Transform};
use krilla::image::Image;
use windows::Globalization::Calendar;

use super::super::image as pictures;
use super::marks::overlay;
use super::page_count;
use super::typeface::Typeface;
use super::view::finish;
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::tool::Outcome;
use crate::{Error, Result};

const DATE_POINTS: f32 = 10.0;

enum Signature {
    Picture(Image),
    Name(Typeface, String),
}

pub fn sign(ctx: &Ctx) -> Result<Outcome> {
    let signature = if ctx.values.str("kind") == "picture" { Signature::Picture(picture(ctx)?) } else { name(ctx)? };
    let color = if ctx.values.str("ink") == "blue" { rgb::Color::new(20, 50, 140) } else { rgb::Color::new(20, 20, 20) };
    let count = page_count(ctx)?;
    let chosen = match ctx.values.str("page") {
        "all" => None,
        "first" => Some(1),
        "last" => Some(count),
        _ => Some(ctx.values.int("number") as usize),
    };
    if chosen.is_some_and(|page| page > count) {
        return Err(Error::new(format!("Page number: this PDF has {count} pages.")));
    }
    let date = today(ctx.values.str("date"))?;
    let date_face = Typeface::for_text(&date)?;
    let place = ctx.values.str("place");
    let points = |key: &str| ctx.values.num(key) as f32 * 72.0 / 25.4;
    overlay(ctx, "signed", finish, |surface, index, _, page| {
        if chosen.is_some_and(|page| page != index + 1) {
            return;
        }
        let edge = points("edge").min(page.width().min(page.height()) / 4.0);
        let free = (page.width() - 2.0 * edge, page.height() - 2.0 * edge);
        let date_height = if date.is_empty() { 0.0 } else { DATE_POINTS * 1.6 };
        // Never larger than the page.
        let (w, h) = signature.size(points("width"));
        let shrink = (free.0 / w).min((free.1 - date_height) / h).min(1.0);
        let (w, h) = (w * shrink, h * shrink);
        let side = match place.split_once('-') {
            Some((_, "left")) => 0.0,
            Some((_, "right")) => 1.0,
            _ => 0.5,
        };
        let x = edge + (free.0 - w) * side;
        let y = if place.starts_with("top") { edge } else { page.height() - edge - h - date_height };
        surface.push_transform(&Transform::from_translate(x, y));
        match &signature {
            Signature::Picture(image) => {
                if let Some(size) = Size::from_wh(w, h) {
                    surface.draw_image(image.clone(), size);
                }
            }
            Signature::Name(face, name) => {
                let points = w / face.width(name, 1.0);
                face.draw(surface, name, 0.0, face.ink(name).1 * points, points, color, 1.0);
            }
        }
        if !date.is_empty() {
            let x = (w - date_face.width(&date, DATE_POINTS)) / 2.0;
            date_face.draw(surface, &date, x, h + DATE_POINTS * 1.4, DATE_POINTS, color, 1.0);
        }
        surface.pop();
    })
}

impl Signature {
    /// Width and height when it is about `width` wide.
    fn size(&self, width: f32) -> (f32, f32) {
        match self {
            Self::Picture(image) => (width, width * image.size().1 as f32 / image.size().0 as f32),
            Self::Name(face, name) => {
                let (below, above) = face.ink(name);
                // Short names would get giant letters.
                let points = (width / face.width(name, 1.0)).min(width / 3.0);
                (face.width(name, points), (above - below) * points)
            }
        }
    }
}

fn name(ctx: &Ctx) -> Result<Signature> {
    let name = ctx.values.str("name");
    if name.is_empty() {
        return Err(Error::new("Write your name, or choose a picture of your signature."));
    }
    let face = match Typeface::among(&[ctx.values.str("font"), "segoesc.ttf"], name) {
        Some(face) => face,
        None => {
            ctx.warn("The handwriting fonts don't have all letters of this name, so a normal font was used.");
            Typeface::for_text(name)?
        }
    };
    Ok(Signature::Name(face, name.into()))
}

fn picture(ctx: &Ctx) -> Result<Image> {
    let path = ctx.values.path("picture").or_fail("Choose a picture of your signature, or type your name.")?;
    let picture = pictures::open(ctx, &path)?.image;
    // Sharp enough for any size on paper.
    let picture = if picture.width().max(picture.height()) > 2000 { picture.thumbnail(2000, 2000) } else { picture };
    let pixels = if ctx.values.on("clear") { without_paper(&pictures::on_white(&picture).into_rgb8())? } else { picture.into_rgba8() };
    let (w, h) = pixels.dimensions();
    Ok(Image::from_rgba8(pixels.into_raw(), w, h))
}

/// Keeps only the ink, and cuts off the empty paper around it.
fn without_paper(photo: &RgbImage) -> Result<RgbaImage> {
    let paper = paper_tones(photo);
    let mut ink = RgbaImage::new(photo.width(), photo.height());
    let mut edges: Option<[u32; 4]> = None;
    for (x, y, pixel) in photo.enumerate_pixels() {
        // Paper is grainy, so a bit darker still counts as paper.
        let paper = f32::from(paper.get_pixel(x, y).0[0]).max(1.0) * 0.85;
        let darkness = 1.0 - f32::from(tone(pixel)) / paper;
        // Twice as strong, so that ink in the middle of a line is solid.
        let strength = (darkness * 2.0).clamp(0.0, 1.0);
        if strength < 0.05 {
            continue;
        }
        // The edge of a line is ink mixed with paper. Take the paper out of the color.
        let color = pixel.0.map(|c| ((f32::from(c) / paper - (1.0 - strength)) / strength * 255.0).clamp(0.0, 255.0) as u8);
        ink.put_pixel(x, y, Rgba([color[0], color[1], color[2], (strength * 255.0) as u8]));
        if strength > 0.5 {
            let [left, top, right, bottom] = edges.unwrap_or([x, y, x, y]);
            edges = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
        }
    }
    let [left, top, right, bottom] = edges.or_fail("No signature was found in this picture. It should be dark ink on light paper.")?;
    Ok(imageops::crop_imm(&ink, left, top, right - left + 1, bottom - top + 1).to_image())
}

fn tone(pixel: &Rgb<u8>) -> u8 {
    pixel.0.into_iter().min().unwrap_or(0)
}

/// How bright the paper is at every point. Photos have shadows, so each part is judged by itself.
/// Most of a part is paper, also where the signature crosses it.
fn paper_tones(photo: &RgbImage) -> GrayImage {
    const PARTS: u32 = 10;
    let (w, h) = photo.dimensions();
    let parts = GrayImage::from_fn(PARTS.min(w), PARTS.min(h), |x, y| {
        let part = imageops::crop_imm(photo, x * w / PARTS, y * h / PARTS, w.div_ceil(PARTS), h.div_ceil(PARTS)).to_image();
        let mut tones: Vec<u8> = part.pixels().map(tone).collect();
        let bright = tones.len() * 3 / 4;
        Luma([*tones.select_nth_unstable(bright).1])
    });
    imageops::resize(&parts, w, h, FilterType::Triangle)
}

/// The date on this PC, or nothing.
fn today(style: &str) -> Result<String> {
    let read = || -> windows::core::Result<(i32, i32, i32)> {
        let calendar = Calendar::new()?;
        // Some countries use another calendar by default.
        calendar.ChangeCalendarSystem(windows::core::h!("GregorianCalendar"))?;
        Ok((calendar.Year()?, calendar.Month()?, calendar.Day()?))
    };
    let (year, month, day) = read().or_fail("Windows didn't say which day it is.")?;
    Ok(match style {
        "dmy" => format!("{day:02}.{month:02}.{year}"),
        "mdy" => format!("{month:02}/{day:02}/{year}"),
        "ymd" => format!("{year}-{month:02}-{day:02}"),
        _ => String::new(),
    })
}

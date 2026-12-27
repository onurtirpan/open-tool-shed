//! `cargo test --test smart -- --ignored` downloads an AI model, so it doesn't run by default.
mod common;
use common::*;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GrayImage, Rgb, RgbImage, Rgba, RgbaImage};
use img_parts::ImageEXIF;
use serde_json::json;
use std::path::PathBuf;

/// "The Syndics" by Rembrandt, 1662. Public domain:
/// https://commons.wikimedia.org/wiki/File:Rembrandt_-_De_Staalmeesters-_het_college_van_staalmeesters_(waardijns)_van_het_Amsterdamse_lakenbereidersgilde_-_Google_Art_Project.jpg
const PAINTING: &[u8] = include_bytes!("fixtures/syndics.jpg");
/// Where its six faces are.
const FACES: [(i32, i32); 6] = [(60, 184), (203, 156), (271, 204), (338, 156), (370, 208), (512, 190)];

fn painting() -> RgbImage {
    image::load_from_memory(PAINTING).unwrap().to_rgb8()
}

fn save(b: &Bench, name: &str, image: impl Into<DynamicImage>) -> PathBuf {
    let path = b.dir.join(name);
    image.into().save(&path).unwrap();
    path
}

fn difference(a: &RgbImage, b: &RgbImage) -> f64 {
    assert_eq!(a.dimensions(), b.dimensions());
    a.as_raw().iter().zip(b.as_raw()).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.as_raw().len() as f64
}

/// How strongly neighboring pixels differ.
fn sharpness(image: &RgbImage) -> f64 {
    let gray = DynamicImage::ImageRgb8(image.clone()).to_luma8();
    let steps = gray.enumerate_pixels().filter(|(x, _, _)| *x > 0).map(|(x, y, p)| f64::from(p.0[0].abs_diff(gray.get_pixel(x - 1, y).0[0])));
    steps.map(|step| step * step).sum::<f64>() / f64::from(gray.width() * gray.height())
}

/// How much of the fine detail of a picture is still there in another one, from 0 to 1.
fn detail_left(before: &RgbImage, after: &RgbImage) -> f64 {
    let detail = |image: &RgbImage| -> Vec<f64> {
        let blurred = imageops::blur(image, 3.0);
        image.as_raw().iter().zip(blurred.as_raw()).map(|(a, b)| f64::from(*a) - f64::from(*b)).collect()
    };
    let (before, after) = (detail(before), detail(after));
    let product = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    product(&before, &after) / product(&before, &before)
}

#[test]
fn hides_every_face_and_nothing_else() {
    let b = Bench::new();
    let before = painting();
    let input = save(&b, "painting.png", before.clone());
    for style in ["blur", "pixelate", "black"] {
        let outcome = b.run("blur-faces", &[&input], json!({"style": style}));
        assert!(outcome.warning.unwrap().starts_with("6 faces"), "{style}");
        let after = image::open(&outcome.files[0]).unwrap().to_rgb8();
        for (x, y) in FACES {
            let area = |image: &RgbImage| imageops::crop_imm(image, x as u32 - 12, y as u32 - 14, 24, 28).to_image();
            assert!(difference(&area(&before), &area(&after)) > 8.0, "{style}: face at {x}, {y}");
            let left = detail_left(&area(&before), &area(&after));
            assert!(left < 0.3, "{style}: {left} of the face at {x}, {y} is left");
        }
        for (x, y, pixel) in after.enumerate_pixels() {
            let near_a_face = FACES.iter().any(|(fx, fy)| (x as i32 - fx).abs() < 45 && (y as i32 - fy).abs() < 50);
            assert!(near_a_face || pixel == before.get_pixel(x, y), "{style}: changed {x}, {y}");
        }
    }
}

#[test]
fn finds_faces_in_rotated_phone_photos() {
    let b = Bench::new();
    let path = save(&b, "phone.jpg", imageops::rotate270(&painting()));
    let mut jpeg = img_parts::jpeg::Jpeg::from_bytes(std::fs::read(&path).unwrap().into()).unwrap();
    jpeg.set_exif(Some(b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec().into()));
    std::fs::write(&path, jpeg.encoder().bytes()).unwrap();
    let outcome = b.run("blur-faces", &[&path], json!({}));
    assert!(outcome.warning.unwrap().starts_with("6 faces"));
    assert_eq!(image::open(&outcome.files[0]).unwrap().to_rgb8().dimensions(), (640, 433));
}

#[test]
fn says_so_when_there_is_no_face() {
    let b = Bench::new();
    for (name, width, height) in [("tiny.png", 1, 1), ("line.png", 700, 1)] {
        let input = save(&b, name, RgbImage::new(width, height));
        assert!(b.try_run("blur-faces", &[&input], json!({})).unwrap_err().message.contains("No face"), "{name}");
    }
    assert!(b.try_run("blur-faces", &[&b.picture("png")], json!({})).unwrap_err().message.contains("No face"));
}

#[test]
fn enlarging_is_sharper_than_resizing() {
    let b = Bench::new();
    let small = imageops::resize(&painting(), 320, 216, FilterType::Lanczos3);
    let input = save(&b, "small.png", small.clone());
    for factor in [2, 4] {
        let after = image::open(b.one("enlarge-images", &input, json!({"factor": factor.to_string()}))).unwrap().to_rgb8();
        let plain = imageops::resize(&small, 320 * factor, 216 * factor, FilterType::Lanczos3);
        // The same picture, not just a sharp one.
        assert!(difference(&after, &plain) < 6.0, "{factor}: {}", difference(&after, &plain));
        assert!(sharpness(&after) > sharpness(&plain) * 1.1, "{factor}: {} and {}", sharpness(&after), sharpness(&plain));
    }
}

#[test]
fn enlarged_tiles_have_no_seams() {
    let b = Bench::new();
    let whole = painting();
    // Tiles meet at 256. In this part of the picture they don't.
    let part = imageops::crop_imm(&whole, 176, 176, 160, 160).to_image();
    let [whole, part] = [save(&b, "whole.png", whole), save(&b, "part.png", part)]
        .map(|input| image::open(b.one("enlarge-images", &input, json!({}))).unwrap().to_rgb8());
    let middle = |image: &RgbImage, at: u32| imageops::crop_imm(image, at, at, 160, 160).to_image();
    let (whole, part) = (middle(&whole, 432), middle(&part, 80));
    let worst = whole.as_raw().iter().zip(part.as_raw()).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 4, "{worst}");
}

#[test]
fn enlarging_keeps_transparency_and_gray() {
    let b = Bench::new();
    // A red disc. The invisible pixels around it are black.
    let disc = RgbaImage::from_fn(60, 40, |x, y| {
        let inside = (x as i32 - 30).pow(2) + (y as i32 - 20).pow(2) < 225;
        Rgba(if inside { [220, 30, 30, 255] } else { [0; 4] })
    });
    let after = image::open(b.one("enlarge-images", &save(&b, "disc.png", disc), json!({"factor": "4"}))).unwrap().to_rgba8();
    assert_eq!(after.dimensions(), (240, 160));
    assert_eq!((after.get_pixel(3, 3).0[3], after.get_pixel(120, 80).0[3]), (0, 255));
    let rim = after.pixels().filter(|p| p.0[3] > 100).map(|p| p.0[0]).min().unwrap();
    assert!(rim > 170, "dark rim: {rim}");

    let gray = save(&b, "gray.png", GrayImage::from_fn(50, 50, |x, _| image::Luma([x as u8 * 5])));
    assert_eq!(image::open(b.one("enlarge-images", &gray, json!({}))).unwrap().color(), image::ColorType::L8);
    let dot = save(&b, "dot.png", RgbImage::from_pixel(1, 1, Rgb([200, 100, 50])));
    assert_eq!(image::open(b.one("enlarge-images", &dot, json!({"factor": "4"}))).unwrap().to_rgb8().dimensions(), (4, 4));
}

#[test]
fn refuses_results_that_are_too_large() {
    let b = Bench::new();
    let input = save(&b, "large.png", GrayImage::new(8000, 2000));
    assert!(b.try_run("enlarge-images", &[&input], json!({"factor": "4"})).unwrap_err().message.contains("200 megapixels"));
    let input = b.path("webp");
    image::RgbImage::new(5000, 10).save(&input).unwrap();
    assert!(b.try_run("enlarge-images", &[&input], json!({"factor": "4"})).unwrap_err().message.contains("WebP"));
}

#[test]
fn checks_the_color_before_downloading() {
    let b = Bench::new();
    let result = b.try_run("remove-background", &[&b.picture("png")], json!({"background": "color", "color": "blue"}));
    assert!(result.unwrap_err().message.contains("#ff8800"));
}

#[test]
#[ignore = "needs the internet"]
fn removes_the_background() {
    let b = Bench::new();
    // A shaded red ball in front of a gray wall.
    let ball = RgbImage::from_fn(600, 400, |x, y| {
        let (dx, dy) = (x as f32 - 300.0, y as f32 - 200.0);
        let light = 1.0 - ((dx + 45.0).powi(2) + (dy + 45.0).powi(2)).sqrt() / 260.0;
        if dx * dx + dy * dy < 14_400.0 { Rgb([(90.0 + 165.0 * light) as u8, (60.0 * light) as u8, 20]) } else { Rgb([180 - (y / 8) as u8; 3]) }
    });
    let input = save(&b, "ball.png", ball.clone());
    let cut = image::open(b.one("remove-background", &input, json!({}))).unwrap().to_rgba8();
    assert_eq!(cut.dimensions(), (600, 400));
    for (x, y) in [(5, 5), (594, 5), (300, 40), (130, 200), (594, 394)] {
        assert_eq!(cut.get_pixel(x, y).0, [0; 4], "nothing of the background is left at {x}, {y}");
    }
    for (x, y) in [(300, 200), (220, 150), (380, 250)] {
        let [r, g, blue, alpha] = cut.get_pixel(x, y).0;
        assert!(alpha > 250 && [r, g, blue] == ball.get_pixel(x, y).0, "the ball stays at {x}, {y}");
    }

    let photo = save(&b, "ball.jpg", ball);
    for (values, expected) in [(json!({"background": "white"}), [255; 3]), (json!({"background": "color", "color": "#08f"}), [0, 136, 255])] {
        let out = b.one("remove-background", &photo, values);
        assert_eq!(out.extension().unwrap(), "jpg");
        let out = image::open(out).unwrap().to_rgb8();
        assert!(out.get_pixel(5, 5).0.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 6), "{:?}", out.get_pixel(5, 5));
        assert!(out.get_pixel(300, 200).0[0] > 150);
    }

    let empty = save(&b, "empty.png", RgbImage::from_pixel(300, 300, Rgb([200; 3])));
    assert!(b.try_run("remove-background", &[&empty], json!({})).unwrap_err().message.contains("No clear subject"));
}

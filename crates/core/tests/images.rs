mod common;
use common::*;
use image::ImageDecoder;
use image::metadata::Orientation;
use img_parts::ImageEXIF;
use serde_json::json;
use std::path::Path;

/// EXIF with a GPS-like secret and a rotation of a quarter turn.
fn exif(orientation: u8) -> Vec<u8> {
    let mut exif = b"MM\0\x2a\0\0\0\x08\0\x02\x01\x0e\0\x02\0\0\0\x0a\0\0\0\x26\x01\x12\0\x03\0\0\0\x01\0".to_vec();
    exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
    exif.extend(b"SECRETGPS\0");
    exif
}

fn phone_photo(b: &Bench) -> std::path::PathBuf {
    let path = b.picture("jpg");
    let mut jpeg = img_parts::jpeg::Jpeg::from_bytes(std::fs::read(&path).unwrap().into()).unwrap();
    jpeg.set_exif(Some(exif(6).into()));
    std::fs::write(&path, jpeg.encoder().bytes()).unwrap();
    path
}

fn orientation(path: &Path) -> Orientation {
    image::ImageReader::open(path).unwrap().with_guessed_format().unwrap().into_decoder().unwrap().orientation().unwrap()
}

fn has_secret(path: &Path) -> bool {
    std::fs::read(path).unwrap().windows(9).any(|w| w == b"SECRETGPS")
}

#[test]
fn convert_to_and_from_every_format() {
    let b = Bench::new();
    let png = b.picture("png");
    for format in ["jpg", "png", "webp", "tiff", "bmp"] {
        let out = b.one("convert-images", &png, json!({"format": format}));
        let back = b.one("convert-images", &out, json!({"format": "png"}));
        let picture = image::open(&back).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (200, 100), "{format}");
        assert_eq!([color(&picture, 0.2, 0.5), color(&picture, 0.8, 0.5)], ["red", "blue"], "{format}");
    }
}

#[test]
fn opens_avif_and_misnamed_files() {
    let b = Bench::new();
    let avif = b.make("avif", "-f lavfi -i color=red:s=64x64 -frames:v 1 -c:v libaom-av1 -cpu-used 8");
    assert_eq!(color(&image::open(b.one("convert-images", &avif, json!({}))).unwrap().to_rgb8(), 0.5, 0.5), "red");
    let misnamed = b.dir.join("really a png.jpg");
    std::fs::copy(b.picture("png"), &misnamed).unwrap();
    b.one("resize-images", &misnamed, json!({}));
}

#[test]
fn photos_come_out_the_right_way_up() {
    let b = Bench::new();
    let photo = phone_photo(&b);
    let out = b.one("resize-images", &photo, json!({"side": 100}));
    let picture = image::open(&out).unwrap().to_rgb8();
    assert_eq!(picture.dimensions(), (50, 100));
    assert_eq!([color(&picture, 0.5, 0.1), color(&picture, 0.5, 0.9)], ["red", "blue"]);
    // The camera details stay, but must not turn the picture a second time.
    assert!(has_secret(&out));
    assert_eq!(orientation(&out), Orientation::NoTransforms);
}

#[test]
fn metadata_goes_and_pixels_stay() {
    let b = Bench::new();
    let photo = phone_photo(&b);
    // Phones append a second picture or a video after the end. That can hold a location too.
    let mut bytes = std::fs::read(&photo).unwrap();
    bytes.extend(b"trailer SECRETGPS");
    std::fs::write(&photo, bytes).unwrap();
    let out = b.one("remove-metadata", &photo, json!({}));
    assert!(!has_secret(&out));
    assert_eq!(orientation(&out), Orientation::Rotate90);
    assert_eq!(image::open(&out).unwrap(), image::open(&photo).unwrap());

    for format in ["png", "webp"] {
        let path = b.one("convert-images", &b.picture("bmp"), json!({"format": format}));
        let bytes = std::fs::read(&path).unwrap();
        let secret = Some(exif(3).into());
        let bytes = if format == "png" {
            let mut png = img_parts::png::Png::from_bytes(bytes.into()).unwrap();
            png.set_exif(secret);
            png.encoder().bytes()
        } else {
            let mut webp = img_parts::webp::WebP::from_bytes(bytes.into()).unwrap();
            webp.set_exif(secret);
            webp.encoder().bytes()
        };
        std::fs::write(&path, bytes).unwrap();
        assert!(has_secret(&path));
        let out = b.one("remove-metadata", &path, json!({}));
        assert!(!has_secret(&out), "{format}");
        assert_eq!(orientation(&out), Orientation::Rotate180, "{format}");
        assert_eq!(image::open(&out).unwrap(), image::open(&path).unwrap(), "{format}");
    }
}

#[test]
fn compress_makes_smaller_pictures() {
    let b = Bench::new();
    let photo = image::RgbaImage::from_fn(600, 400, |x, y| {
        let wave = |f: u32| ((f64::from(x * f + y * 3) / 40.0).sin() * 100.0 + 128.0) as u8;
        image::Rgba([wave(1), wave(2), wave(5), if x < 300 { 255 } else { (y / 2) as u8 }])
    });
    let png = b.path("png");
    photo.save(&png).unwrap();
    let out = b.one("compress-images", &png, json!({}));
    let small = image::open(&out).unwrap().to_rgba8();
    assert!(std::fs::metadata(&out).unwrap().len() * 2 < std::fs::metadata(&png).unwrap().len());
    let error: u64 = photo.as_raw().iter().zip(small.as_raw()).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    assert!(error / (photo.as_raw().len() as u64) < 12, "colors or transparency changed too much");

    let jpg = b.dir.join("photo.jpg");
    image::DynamicImage::ImageRgba8(photo).to_rgb8().save_with_format(&jpg, image::ImageFormat::Jpeg).unwrap();
    for quality in ["75", "55"] {
        b.one("compress-images", &jpg, json!({"quality": quality}));
    }
    let tiny = b.one("compress-images", &jpg, json!({"quality": "55"}));
    assert!(b.run("compress-images", &[&tiny], json!({"quality": "88"})).files.is_empty());
}

#[test]
fn few_colors_stay_exact() {
    let b = Bench::new();
    let png = b.path("png");
    std::fs::rename(
        b.make_named("raw.png", "-f lavfi -i color=red:s=300x300 -frames:v 1 -vf drawbox=50:50:80:80:lime:fill -compression_level 0"),
        &png,
    )
    .unwrap();
    let out = b.one("compress-images", &png, json!({"quality": "55"}));
    assert_eq!(image::open(&out).unwrap().to_rgb8(), image::open(&png).unwrap().to_rgb8());
}

#[test]
fn resize_crop_and_rotate() {
    let b = Bench::new();
    let input = b.picture("png");
    let size = |path: &Path| image::image_dimensions(path).unwrap();
    assert_eq!(size(&b.one("resize-images", &input, json!({"by": "percent", "percent": 25}))), (50, 25));
    assert_eq!(size(&b.one("resize-images", &input, json!({"by": "exact", "width": 30, "height": 40}))), (30, 40));
    assert_eq!(size(&b.one("crop-images", &input, json!({}))), (100, 100));
    let area = json!({"shape": "custom", "x": 120, "y": 10, "w": 20, "h": 30});
    let cropped = b.one("crop-images", &input, area);
    assert_eq!(size(&cropped), (20, 30));
    assert_eq!(color(&image::open(&cropped).unwrap().to_rgb8(), 0.5, 0.5), "blue");
    assert!(b.try_run("crop-images", &[&input], json!({"shape": "custom", "x": 190, "w": 20, "h": 30})).is_err());
    let turned = image::open(b.one("rotate-images", &input, json!({}))).unwrap().to_rgb8();
    assert_eq!([color(&turned, 0.5, 0.1), color(&turned, 0.5, 0.9)], ["red", "blue"]);
}

#[test]
fn gif_from_pictures() {
    let b = Bench::new();
    let first = b.picture("png");
    let second = b.make_named("white.jpg", "-f lavfi -i color=white:s=50x50 -frames:v 1");
    let outcome = b.run("images-to-gif", &[&first, &second], json!({"seconds": 0.5}));
    assert_eq!(streams(&outcome.files[0]), ["gif 200x100"]);
    assert_seconds(&outcome.files[0], 1.0);
    assert_eq!(color(&frame(&outcome.files[0], 0.45), 0.5, 0.5), "white");
}

#[test]
fn reads_text() {
    let b = Bench::new();
    let input =
        b.make("png", "-f lavfi -i color=white:s=900x200 -frames:v 1 -vf drawtext=text=TOOLSHED:fontsize=90:x=60:y=50:fontcolor=black:font=Arial");
    let outcome = b.run("text-from-images", &[&input], json!({}));
    assert!(outcome.text.unwrap().to_uppercase().contains("TOOLSHED"));
    let error = b.try_run("text-from-images", &[&input], json!({"language": "xx"})).unwrap_err();
    assert!(error.message.contains("Installed now"), "{}", error.message);
}

#[test]
fn animated_and_damaged_pictures() {
    let b = Bench::new();
    let gif = b.make("gif", "-f lavfi -i testsrc2=s=64x64:r=10:d=1");
    assert!(b.run("convert-images", &[&gif], json!({})).note.unwrap().contains("first frame"));
    let broken = b.path("png");
    std::fs::write(&broken, "nope").unwrap();
    for tool in ["convert-images", "compress-images", "remove-metadata"] {
        assert!(b.try_run(tool, &[&broken], json!({})).unwrap_err().message.contains("damaged"), "{tool}");
    }
}

#[test]
fn cropping_removes_the_hidden_thumbnail() {
    let b = Bench::new();
    let path = b.picture("jpg");
    // First directory: rotation. Second directory: a thumbnail of 12 bytes at offset 56.
    let mut exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x01\0\0\0\0\0\x1a\0\x02".to_vec();
    exif.extend(b"\x02\x01\0\x04\0\0\0\x01\0\0\0\x38\x02\x02\0\x04\0\0\0\x01\0\0\0\x0c\0\0\0\0");
    assert_eq!(exif.len(), 56);
    exif.extend(b"OLDTHUMBNAIL");
    let mut jpeg = img_parts::jpeg::Jpeg::from_bytes(std::fs::read(&path).unwrap().into()).unwrap();
    jpeg.set_exif(Some(exif.into()));
    std::fs::write(&path, jpeg.encoder().bytes()).unwrap();
    let has_thumbnail = |path: &Path| std::fs::read(path).unwrap().windows(12).any(|w| w == b"OLDTHUMBNAIL");
    assert!(has_thumbnail(&path));
    assert!(!has_thumbnail(&b.one("crop-images", &path, json!({}))));
}

#[test]
fn color_profiles_survive() {
    let b = Bench::new();
    let mut profile = vec![0; 200];
    profile[16..20].copy_from_slice(b"RGB ");
    let png = b.path("png");
    let noise = image::RgbImage::from_fn(200, 200, |x, y| image::Rgb([(x * 7 % 256) as u8, (y * 13 % 256) as u8, (x * y % 256) as u8]));
    let mut bytes = Vec::new();
    let mut encoder =
        image::codecs::png::PngEncoder::new_with_quality(&mut bytes, image::codecs::png::CompressionType::Uncompressed, Default::default());
    image::ImageEncoder::set_icc_profile(&mut encoder, profile.clone()).unwrap();
    noise.write_with_encoder(encoder).unwrap();
    std::fs::write(&png, bytes).unwrap();
    let profile_of = |path: &Path| image::ImageReader::open(path).unwrap().into_decoder().unwrap().icc_profile().unwrap();
    for (tool, values) in [
        ("compress-images", json!({})),
        ("convert-images", json!({"format": "tiff"})),
        ("convert-images", json!({"format": "jpg"})),
        ("convert-images", json!({"format": "webp"})),
        ("resize-images", json!({})),
    ] {
        assert_eq!(profile_of(&b.one(tool, &png, values.clone())).as_ref(), Some(&profile), "{tool} {values}");
    }
}

#[test]
fn transparent_edges_stay_clean() {
    let b = Bench::new();
    let png = b.path("png");
    // A white square on invisible black.
    image::RgbaImage::from_fn(300, 300, |x, y| image::Rgba(if (100..200).contains(&x) && (100..200).contains(&y) { [255; 4] } else { [0; 4] }))
        .save(&png)
        .unwrap();
    let small = image::open(b.one("resize-images", &png, json!({"side": 77}))).unwrap().to_rgba8();
    assert!(small.pixels().filter(|p| p.0[3] > 8).all(|p| p.0[0] > 250), "dark edges");
}

#[test]
fn incomplete_photos_get_a_warning() {
    let b = Bench::new();
    let path = b.dir.join("half.jpg");
    let noise = image::RgbImage::from_fn(400, 400, |x, y| image::Rgb([(x * y % 251) as u8, (x * 7 % 256) as u8, (y * 5 % 256) as u8]));
    noise.save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    for tool in ["convert-images", "remove-metadata"] {
        assert!(b.run(tool, &[&path], json!({})).warning.unwrap().contains("incomplete"), "{tool}");
    }
}

#[test]
fn gray_with_transparency_to_tiff() {
    let b = Bench::new();
    let png = b.path("png");
    image::GrayAlphaImage::from_pixel(20, 20, image::LumaA([90, 128])).save(&png).unwrap();
    b.one("convert-images", &png, json!({"format": "tiff"}));
}

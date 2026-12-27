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
    let avif = b.make("avif", "-f lavfi -i color=red:s=64x64 -frames:v 1 -c:v libsvtav1");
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

/// The profile of iPhone photos. Its red is stronger than the red of ordinary pictures.
fn wide_colors(b: &Bench, name: &str, pixel: [u8; 3]) -> std::path::PathBuf {
    let mut bytes = Vec::new();
    let mut encoder = image::codecs::png::PngEncoder::new(&mut bytes);
    image::ImageEncoder::set_icc_profile(&mut encoder, moxcms::ColorProfile::new_display_p3().encode().unwrap()).unwrap();
    image::RgbImage::from_pixel(100, 100, image::Rgb(pixel)).write_with_encoder(encoder).unwrap();
    let path = b.dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn solid(b: &Bench, name: &str, size: (u32, u32), pixel: [u8; 4]) -> std::path::PathBuf {
    let path = b.dir.join(name);
    image::RgbaImage::from_pixel(size.0, size.1, image::Rgba(pixel)).save(&path).unwrap();
    path
}

/// The left, top, right and bottom edge of everything that differs from the original.
fn changed_area(before: &image::RgbaImage, after: &image::RgbaImage) -> [u32; 4] {
    let changed = before.enumerate_pixels().filter(|(x, y, p)| after.get_pixel(*x, *y) != *p);
    changed.fold([u32::MAX, u32::MAX, 0, 0], |[l, t, r, b], (x, y, _)| [l.min(x), t.min(y), r.max(x), b.max(y)])
}

#[test]
fn text_watermark_goes_where_it_should() {
    let b = Bench::new();
    let input = solid(&b, "gray.png", (800, 600), [120, 120, 120, 255]);
    let before = image::open(&input).unwrap().to_rgba8();
    let area = |values: serde_json::Value| {
        let after = image::open(b.one("watermark-images", &input, values)).unwrap();
        assert!(!after.color().has_alpha());
        changed_area(&before, &after.to_rgba8())
    };
    // The awkward characters would break a careless filter: quotes, colons, percent signs, backslashes.
    let label = r"© Ünal's: 100%{n} \şğ, [x];";
    let [left, top, right, bottom] = area(json!({"label": label, "opacity": 100}));
    assert!((780..800).contains(&right) && (570..600).contains(&bottom), "{right} {bottom}");
    assert!((180..=230).contains(&(right - left)) && bottom - top < 40, "{left}-{right}, {top}-{bottom}");
    let [left, top, ..] = area(json!({"label": label, "place": "top-left"}));
    assert!(left < 30 && top < 30);
    let [left, top, right, bottom] = area(json!({"label": label, "place": "center", "size": 50}));
    assert!((left + right).abs_diff(800) < 8 && (top + bottom).abs_diff(600) < 8);
    let [left, top, right, bottom] = area(json!({"label": label, "place": "tiled"}));
    assert!(left < 30 && top < 60 && right > 770 && bottom > 490, "{left}-{right}, {top}-{bottom}");

    let after = image::open(b.one("watermark-images", &input, json!({"label": "■", "size": 100, "opacity": 100, "place": "center"}))).unwrap();
    assert_eq!(after.to_rgb8().get_pixel(400, 300).0, [255; 3]);
    for label in ["مرحبا", "日本語", "🎉"] {
        b.one("watermark-images", &input, json!({"label": label}));
    }
    assert!(b.try_run("watermark-images", &[&input], json!({"label": "  "})).unwrap_err().message.contains("can't be empty"));
}

#[test]
fn logo_watermark_keeps_its_colors_and_transparency() {
    let b = Bench::new();
    let input = solid(&b, "blue.png", (400, 200), [0, 0, 255, 255]);
    // Half of the logo is invisible, with a color that must not show up.
    let logo = b.dir.join("logo.png");
    image::RgbaImage::from_fn(100, 100, |x, _| image::Rgba(if x < 50 { [255, 0, 0, 255] } else { [0, 255, 0, 0] })).save(&logo).unwrap();
    let values = json!({"kind": "logo", "logo": logo, "place": "center", "size": 50, "opacity": 100});
    let after = image::open(b.one("watermark-images", &input, values)).unwrap().to_rgb8();
    assert_eq!([after.get_pixel(160, 100).0, after.get_pixel(240, 100).0], [[255, 0, 0], [0, 0, 255]]);
    let values = json!({"kind": "logo", "logo": logo, "place": "center", "size": 50, "opacity": 50});
    let after = image::open(b.one("watermark-images", &input, values)).unwrap().to_rgb8();
    assert!(after.get_pixel(160, 100).0.iter().zip([128, 0, 127]).all(|(a, b)| a.abs_diff(b) < 3));

    // In an iPhone photo, the same red needs other numbers.
    let photo = wide_colors(&b, "photo.png", [0, 0, 0]);
    let after = image::open(b.one("watermark-images", &photo, json!({"kind": "logo", "logo": logo, "place": "center", "size": 100, "opacity": 100})));
    let [r, g, _] = after.unwrap().to_rgb8().get_pixel(20, 50).0;
    assert!((225..245).contains(&r) && (40..65).contains(&g), "{r} {g}");
    // Invisible parts of the picture stay invisible.
    let clear = solid(&b, "clear.png", (100, 100), [9, 9, 9, 0]);
    let after = image::open(b.one("watermark-images", &clear, json!({"label": "A"}))).unwrap().to_rgba8();
    assert_eq!(after.get_pixel(0, 0).0[3], 0);
    assert!(b.try_run("watermark-images", &[&input], json!({"kind": "logo"})).is_err());
}

#[test]
fn combine_in_every_layout() {
    let b = Bench::new();
    let red = solid(&b, "red.png", (100, 50), [255, 0, 0, 255]);
    let blue = solid(&b, "blue.png", (100, 100), [0, 0, 255, 255]);
    let white = solid(&b, "white.png", (50, 50), [255; 4]);
    let run = |inputs: &[&Path], mut values: serde_json::Value| {
        values["format"] = "png".into();
        image::open(&b.run("combine-images", inputs, values).files[0]).unwrap()
    };
    let side = run(&[&red, &blue], json!({"background": "black", "spacing": 10})).to_rgb8();
    assert_eq!(side.dimensions(), (310, 100));
    assert_eq!([(199, 99), (205, 50), (210, 0)].map(|(x, y)| side.get_pixel(x, y).0), [[255, 0, 0], [0, 0, 0], [0, 0, 255]]);

    let stacked = run(&[&red, &blue, &white], json!({"layout": "stacked", "fit": "small", "spacing": 0})).to_rgb8();
    assert_eq!(stacked.dimensions(), (50, 25 + 50 + 50));
    assert_eq!([24, 25, 75].map(|y| stacked.get_pixel(25, y).0), [[255, 0, 0], [0, 0, 255], [255, 255, 255]]);

    let grid = run(&[&red, &blue, &white], json!({"layout": "grid", "fit": "keep", "spacing": 10, "background": "transparent"})).to_rgba8();
    assert_eq!(grid.dimensions(), (210, 160));
    // The red one is lower than its row, so it sits in the middle of it.
    assert_eq!([(50, 24), (50, 25), (160, 50), (50, 135), (160, 135)].map(|(x, y)| grid.get_pixel(x, y).0[3]), [0, 255, 255, 255, 0]);
    let own = run(&[&red, &blue], json!({"background": "custom", "color": "#1e90ff", "spacing": 10}));
    assert_eq!(own.to_rgb8().get_pixel(205, 50).0, [0x1e, 0x90, 0xff]);
    for color in ["", "#12", "red", "#+12345", "ğğğ"] {
        assert!(b.try_run("combine-images", &[&red, &blue], json!({"background": "custom", "color": color})).is_err(), "{color}");
    }

    let clear = solid(&b, "clear.png", (50, 50), [0; 4]);
    let outcome = b.run("combine-images", &[&red, &clear], json!({"background": "transparent"}));
    assert!(outcome.files[0].extension().unwrap() == "png" && outcome.note.unwrap().contains("can't be transparent"));
    assert!(b.try_run("combine-images", &[&red], json!({})).is_err());
}

#[test]
fn combine_matches_colors_and_turns_photos() {
    let b = Bench::new();
    // This is how an iPhone writes ordinary red.
    let wide = wide_colors(&b, "wide.png", [234, 51, 35]);
    let photo = phone_photo(&b);
    let outcome = b.run("combine-images", &[&wide, &photo], json!({"format": "png", "fit": "keep", "spacing": 0}));
    let picture = image::open(&outcome.files[0]).unwrap().to_rgb8();
    assert_eq!(picture.dimensions(), (100 + 100, 200));
    let [r, g, blue] = picture.get_pixel(50, 100).0;
    assert!(r > 250 && g < 8 && blue < 8, "{r} {g} {blue}");
    assert_eq!([color(&picture, 0.75, 0.1), color(&picture, 0.75, 0.9)], ["red", "blue"]);
}

#[test]
fn icon_has_every_size() {
    let b = Bench::new();
    let icon = b.one("make-icon", &b.picture("png"), json!({}));
    let sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
    let expected: Vec<String> = sizes.iter().map(|s| format!("{} {s}x{s}", if *s == 256 { "png" } else { "bmp" })).collect();
    assert_eq!(streams(&icon), expected);
    // Read the 32 px bitmap by hand: a wide picture, so its top and bottom are transparent.
    let bytes = std::fs::read(&icon).unwrap();
    let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let start = number(6 + 3 * 16 + 12);
    assert_eq!([number(start), number(start + 4), number(start + 8)], [40, 32, 64]);
    let pixel = |x: usize, y: usize| &bytes[start + 40 + ((31 - y) * 32 + x) * 4..][..4];
    assert_eq!([pixel(5, 16), pixel(25, 16)], [[0, 0, 255, 255], [255, 0, 0, 255]]);
    assert_eq!(pixel(5, 2)[3], 0);
    let mask = |y: usize| bytes[start + 40 + 32 * 32 * 4 + (31 - y) * 4];
    assert_eq!([mask(2), mask(16)], [0xff, 0]);
    assert_eq!(number(6 + 3 * 16 + 8), 40 + 32 * 32 * 4 + 32 * 4);

    let outcome = b.run("make-icon", &[&b.picture("png")], json!({"kind": "web", "shape": "cut"}));
    assert!(outcome.text.unwrap().contains("apple-touch-icon") && outcome.note.unwrap().contains("smaller than 512"));
    let file = |name: &str| outcome.files[0].join(name);
    assert_eq!(streams(&file("favicon.ico")), ["bmp 16x16", "bmp 32x32", "bmp 48x48"]);
    for (name, size) in [("favicon-16.png", 16), ("favicon-32.png", 32), ("icon-192.png", 192), ("icon-512.png", 512), ("apple-touch-icon.png", 180)]
    {
        let picture = image::open(file(name)).unwrap().to_rgb8();
        assert_eq!(picture.dimensions(), (size, size), "{name}");
        assert_eq!([color(&picture, 0.1, 0.05), color(&picture, 0.9, 0.95)], ["red", "blue"], "{name}");
    }
}

#[test]
fn main_colors_are_exact() {
    let b = Bench::new();
    let path = b.path("png");
    image::RgbaImage::from_fn(100, 100, |x, y| {
        image::Rgba(match (x, y) {
            (_, 90..) => [1, 2, 3, 0],
            (0..60, _) => [0x1e, 0x90, 0xff, 255],
            (60..90, _) => [255, 255, 255, 255],
            _ => [200, 0, (y % 4) as u8, 255],
        })
    })
    .save(&path)
    .unwrap();
    let outcome = b.run("picture-colors", &[&path], json!({}));
    assert_eq!(outcome.text.unwrap(), "#1E90FF  rgb(30, 144, 255)  60%\n#FFFFFF  rgb(255, 255, 255)  30%\n#C80001  rgb(200, 0, 1)  10%");
    let svg = outcome.preview.unwrap();
    assert!(svg.starts_with("<svg") && svg.matches("<rect").count() == 3 && svg.contains("#1E90FF"));
    assert_eq!(b.run("picture-colors", &[&path], json!({"count": 1})).text.unwrap().lines().count(), 1);
    let red = b.run("picture-colors", &[&wide_colors(&b, "wide.png", [234, 51, 35])], json!({})).text.unwrap();
    assert!(red.starts_with("#FF") || red.starts_with("#FE"), "{red}");
    let clear = solid(&b, "clear.png", (5, 5), [0; 4]);
    assert!(b.run("picture-colors", &[&clear], json!({})).note.unwrap().contains("transparent"));
}

#[test]
fn framed_screenshot_is_untouched_inside() {
    let b = Bench::new();
    let input = solid(&b, "shot.png", (400, 200), [255, 0, 0, 255]);
    let framed = image::open(b.one("frame-screenshot", &input, json!({"padding": 10, "corners": "large"}))).unwrap().to_rgb8();
    assert_eq!(framed.dimensions(), (480, 280));
    assert_eq!([(240, 40), (40, 140), (439, 140), (240, 239)].map(|(x, y)| framed.get_pixel(x, y).0), [[255, 0, 0]; 4]);
    assert_ne!(framed.get_pixel(40, 40).0, [255, 0, 0], "the corner is round");
    let brightness = |x, y| framed.get_pixel(x, y).0.iter().map(|v| u32::from(*v)).sum::<u32>();
    assert!(brightness(240, 243) + 100 < brightness(240, 278), "a shadow below");
    let plain = json!({"background": "white", "shadow": false, "corners": "none", "padding": 10});
    let framed = image::open(b.one("frame-screenshot", &input, plain)).unwrap().to_rgb8();
    let red = framed.enumerate_pixels().filter(|(_, _, p)| p.0 == [255, 0, 0]).count();
    let white = framed.pixels().filter(|p| p.0 == [255; 3]).count();
    assert_eq!((red, white), (400 * 200, 480 * 280 - 400 * 200));
    // One pixel is the smallest screenshot there is.
    b.one("frame-screenshot", &solid(&b, "dot.png", (1, 1), [0, 0, 0, 255]), json!({}));
}

/// Camera details as phones write them: maker, model, date, serial number and a latitude.
fn camera_details() -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0".to_vec();
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        [tag.to_le_bytes().as_slice(), &kind.to_le_bytes(), &count.to_le_bytes(), &value.to_le_bytes()].concat()
    };
    exif.extend([4, 0]);
    let main = 8 + 2 + 4 * 12 + 4;
    let (photo, gps) = (main, main + 2 + 2 * 12 + 4);
    let texts = gps + 2 + 12 + 4;
    exif.extend(entry(0x010f, 2, 4, u32::from_le_bytes(*b"Fon\0")));
    exif.extend(entry(0x0110, 2, 8, texts));
    exif.extend(entry(0x8769, 4, 1, photo));
    exif.extend(entry(0x8825, 4, 1, gps));
    exif.extend([0; 4]);
    exif.extend([2, 0]);
    exif.extend(entry(0x9003, 2, 20, texts + 8));
    exif.extend(entry(0xa431, 2, 6, texts + 28));
    exif.extend([0; 4]);
    exif.extend([1, 0]);
    exif.extend(entry(0x0002, 5, 3, texts + 34));
    exif.extend([0; 4]);
    assert_eq!(exif.len(), texts as usize);
    exif.extend(b"Phone 7\x002026:05:03 14:22:10\0AB123\0");
    exif.extend([1; 24]);
    exif
}

#[test]
fn picture_info_tells_what_a_photo_gives_away() {
    let b = Bench::new();
    let path = b.picture("jpg");
    let lines = |path: &Path| b.run("pictures-info", &[path], json!({})).text.unwrap();
    let plain = lines(&path);
    for line in
        ["Format: JPG\n", "Size: 200 × 100 px, 0.0 megapixels\n", "Camera: not stored\n", "GPS): none found\n", "metadata: nothing to take out"]
    {
        assert!(plain.contains(line), "{line}: {plain}");
    }

    let mut jpeg = img_parts::jpeg::Jpeg::from_bytes(std::fs::read(&path).unwrap().into()).unwrap();
    jpeg.set_exif(Some(camera_details().into()));
    std::fs::write(&path, [&jpeg.clone().encoder().bytes()[..], &[7; 1500]].concat()).unwrap();
    let photo = lines(&path);
    for line in ["Camera: Fon Phone 7\n", "Taken: 2026-05-03 14:22:10\n", "Camera serial number: AB123\n", "GPS): YES", "After the picture: 1.5 KB"] {
        assert!(photo.contains(line), "{line}: {photo}");
    }
    assert!(photo.contains("would take out 1.7 KB"), "{photo}");
    let cleaned = lines(&b.one("remove-metadata", &path, json!({})));
    assert!(cleaned.contains("GPS): none found") && cleaned.contains("nothing to take out") && !cleaned.contains("Phone"), "{cleaned}");

    // Turned photos show their size the right way up. A wrong name is worth a line, and so is a profile.
    assert!(lines(&phone_photo(&b)).contains("Size: 100 × 200 px"));
    let misnamed = b.dir.join("photo.jpg");
    std::fs::copy(wide_colors(&b, "wide.png", [0; 3]), &misnamed).unwrap();
    let info = lines(&misnamed);
    assert!(info.contains("PNG, although the name ends in .jpg") && info.contains("Color profile: Display P3"), "{info}");
    let avif = b.make("avif", "-f lavfi -i color=red:s=64x64 -frames:v 1 -c:v libsvtav1");
    std::fs::write(&avif, [std::fs::read(&avif).unwrap(), camera_details()].concat()).unwrap();
    let info = lines(&avif);
    assert!(info.contains("Format: AVIF\nSize: 64 × 64 px") && info.contains("GPS): YES") && info.contains("convert this picture first"), "{info}");
    // Cut off in the middle of the details.
    for size in [9, 20, 60, 100, 150] {
        jpeg.set_exif(Some(camera_details()[..size].to_vec().into()));
        std::fs::write(&path, jpeg.clone().encoder().bytes()).unwrap();
        lines(&path);
    }
}

#[test]
fn finds_locations_wherever_they_are_stored() {
    let b = Bench::new();
    // Little-endian camera details with nothing but a GPS latitude.
    let mut gps = b"II*\0\x08\0\0\0\x01\0\x25\x88\x04\0\x01\0\0\0\x1a\0\0\0\0\0\0\0".to_vec();
    gps.extend(b"\x01\0\x02\0\x05\0\x03\0\0\0\x2c\0\0\0\0\0\0\0");
    gps.extend([1; 24]);
    let location = |path: &Path| {
        let text = b.run("pictures-info", &[path], json!({})).text.unwrap();
        text.lines().find(|line| line.starts_with("Location")).unwrap().to_string()
    };
    let png = b.picture("png");
    assert!(location(&png).contains("none found"));
    let original = img_parts::png::Png::from_bytes(std::fs::read(&png).unwrap().into()).unwrap();
    let with = |kind: [u8; 4], data: Vec<u8>| {
        let mut file = original.clone();
        // Behind the picture, where decoders don't look.
        let end = file.chunks().len() - 1;
        file.chunks_mut().insert(end, img_parts::png::PngChunk::new(kind, data.into()));
        let path = b.dir.join("located.png");
        std::fs::write(&path, file.encoder().bytes()).unwrap();
        path
    };
    assert!(location(&with(*b"eXIf", gps.clone())).contains("YES"));
    assert!(location(&with(*b"iTXt", b"XML:com.adobe.xmp\0\x01\0\0\0packed".to_vec())).contains("not known"));

    let webp = b.one("convert-images", &png, json!({"format": "webp"}));
    let mut file = img_parts::webp::WebP::from_bytes(std::fs::read(&webp).unwrap().into()).unwrap();
    file.set_exif(Some([b"Exif\0\0".as_slice(), &gps].concat().into()));
    std::fs::write(&webp, file.encoder().bytes()).unwrap();
    assert!(location(&webp).contains("YES"));
}

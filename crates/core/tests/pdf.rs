mod common;
use common::*;
use serde_json::json;
use std::path::{Path, PathBuf};

fn pdf(b: &Bench, pages: usize) -> PathBuf {
    let path = b.path("pdf");
    write_pdf(&path, pages, false);
    path
}

fn text(b: &Bench, path: &Path) -> String {
    b.run("pdf-to-text", &[path], json!({})).text.unwrap_or_default()
}

/// The pages of a PDF as (width, height, contains ink).
fn pages(b: &Bench, path: &Path) -> Vec<image::RgbImage> {
    let folder = b.one("pdf-to-images", path, json!({"format": "png", "dpi": "96"}));
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    files.iter().map(|f| image::open(f).unwrap().to_rgb8()).collect()
}

fn ink(image: &image::RgbImage, from: (f32, f32), to: (f32, f32)) -> usize {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let inside = |x: u32, y: u32| (from.0 * w..to.0 * w).contains(&(x as f32)) && (from.1 * h..to.1 * h).contains(&(y as f32));
    image.enumerate_pixels().filter(|(x, y, p)| inside(*x, *y) && p.0.iter().any(|c| *c < 200)).count()
}

#[test]
fn merge_split_and_remove() {
    let b = Bench::new();
    let input = pdf(&b, 5);
    let merged = b.run("merge-pdfs", &[&input, &input], json!({})).files[0].clone();
    assert_eq!(text(&b, &merged).matches("Hello page 1").count(), 2);

    let folder = b.one("split-pdf", &input, json!({"every": 2}));
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 3);
    let folder = b.one("split-pdf", &input, json!({"mode": "ranges", "ranges": "1-3, 5-"}));
    let mut parts: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    parts.sort();
    assert_eq!(parts.len(), 2);
    assert!(text(&b, &parts[0]).contains("page 3") && !text(&b, &parts[0]).contains("page 5"));
    assert!(text(&b, &parts[1]).contains("page 5"));

    let left = text(&b, &b.one("remove-pdf-pages", &input, json!({"pages": "2, 4-"})));
    assert_eq!(left, "Hello page 1\n\nHello page 3");
    assert!(b.try_run("remove-pdf-pages", &[&input], json!({"pages": "1-"})).is_err());
    assert!(b.try_run("remove-pdf-pages", &[&input], json!({"pages": "9"})).unwrap_err().message.contains("has 5 pages"));
}

#[test]
fn rotate() {
    let b = Bench::new();
    let input = pdf(&b, 2);
    let turned = pages(&b, &b.one("rotate-pdf", &input, json!({"pages": "2"})));
    assert!(turned[0].width() < turned[0].height() && turned[1].width() > turned[1].height());
}

#[test]
fn password_round_trip() {
    let b = Bench::new();
    let input = pdf(&b, 1);
    // Spaces and letters outside ASCII have to survive the trip to qpdf.
    let password = " şifre \"1\" ";
    let locked = b.one("protect-pdf", &input, json!({"password": password}));
    for tool in ["pdf-to-text", "rotate-pdf", "compress-pdf", "watermark-pdf"] {
        let error = b.try_run(tool, &[&locked], json!({})).unwrap_err();
        assert!(error.message.contains("locked with a password"), "{tool}: {}", error.message);
    }
    let wrong = b.try_run("unlock-pdf", &[&locked], json!({"password": "nope"})).unwrap_err();
    assert!(wrong.message.contains("not right"), "{}", wrong.message);
    let open = b.one("unlock-pdf", &locked, json!({"password": password}));
    assert_eq!(text(&b, &open), "Hello page 1");
}

#[test]
fn watermark_and_numbers() {
    let b = Bench::new();
    for rotated in [false, true] {
        let input = b.dir.join(format!("{rotated}.pdf"));
        write_pdf(&input, 3, rotated);
        let before = pages(&b, &input);
        for (label, folder) in [("ĞÜŞİÖÇ taslak", "turkish"), ("机密文件", "chinese")] {
            let marked = b.one("watermark-pdf", &input, json!({"label": label, "opacity": 100}));
            let found = text(&b, &marked);
            assert!(found.contains(label), "{folder}: {found:?}");
            let after = pages(&b, &marked);
            assert_eq!(after[0].dimensions(), before[0].dimensions());
            let center = ((0.3, 0.3), (0.7, 0.7));
            assert!(ink(&after[0], center.0, center.1) > ink(&before[0], center.0, center.1) + 500, "{folder} {rotated}");
        }
        let numbered = b.one("number-pdf-pages", &input, json!({"style": "page-of", "start": 7, "skip": true}));
        let found = text(&b, &numbered);
        assert!(!found.contains("Page 7") && found.contains("Page 8 of 9") && found.contains("Page 9 of 9"), "{found}");
        let bottom = ink(&pages(&b, &numbered)[1], (0.3, 0.88), (0.7, 1.0));
        assert!(bottom > 50, "the number is not at the bottom center (rotated: {rotated})");
    }
}

#[test]
fn pictures_to_pdf_and_back() {
    let b = Bench::new();
    let (jpg, png) = (b.picture("jpg"), b.picture("png"));
    let fit = b.run("images-to-pdf", &[&jpg, &png], json!({})).files[0].clone();
    let back = pages(&b, &fit);
    assert_eq!(back.len(), 2);
    for page in &back {
        assert_eq!([color(page, 0.1, 0.1), color(page, 0.9, 0.9)], ["red", "blue"]);
    }
    let a4 = b.run("images-to-pdf", &[&jpg], json!({"page": "a4"})).files[0].clone();
    let page = &pages(&b, &a4)[0];
    assert!(page.width() > page.height(), "wide pictures get wide paper");
    assert_eq!([color(page, 0.01, 0.01), color(page, 0.3, 0.5)], ["white", "red"]);
}

#[test]
fn compress() {
    let b = Bench::new();
    let photo = b.make("png", "-f lavfi -i testsrc2=s=1600x1200 -frames:v 1 -vf noise=alls=30");
    let input = b.run("images-to-pdf", &[&photo], json!({})).files[0].clone();
    let size = |path: &Path| std::fs::metadata(path).unwrap().len();
    let half = b.one("compress-pdf", &input, json!({"level": "50"}));
    let scan = b.one("compress-pdf", &input, json!({"level": "scan"}));
    let sizes = [size(&input), size(&half), size(&scan)];
    assert!(sizes.is_sorted_by(|a, b| a >= b) && sizes[0] > sizes[1], "{sizes:?}");
    // A scan at 300 dpi, where turning pages into pictures pays off.
    let detailed = b.make_named("scan.png", "-f lavfi -i testsrc2=s=2480x3508 -frames:v 1 -vf noise=alls=30");
    let input = b.run("images-to-pdf", &[&detailed], json!({"page": "a4", "margin": 0})).files[0].clone();
    let (half, scan) = (b.one("compress-pdf", &input, json!({"level": "50"})), b.one("compress-pdf", &input, json!({"level": "scan"})));
    assert!(size(&scan) * 2 < size(&half), "{} {}", size(&scan), size(&half));
    assert_eq!(pages(&b, &scan)[0].dimensions(), pages(&b, &input)[0].dimensions());
}

#[test]
fn damaged_files() {
    let b = Bench::new();
    let input = pdf(&b, 3);
    let bytes = std::fs::read(&input).unwrap();
    // Cut off the end, where the list of objects is. qpdf can rebuild that.
    let cut = b.dir.join("cut.pdf");
    std::fs::write(&cut, &bytes[..bytes.len() - 200]).unwrap();
    let outcome = b.run("merge-pdfs", &[&input, &cut], json!({}));
    assert!(outcome.warning.unwrap().contains("repaired"));
    let broken = b.dir.join("broken.pdf");
    std::fs::write(&broken, "nope").unwrap();
    for tool in ["compress-pdf", "rotate-pdf", "pdf-to-images", "split-pdf"] {
        let error = b.try_run(tool, &[&broken], json!({})).unwrap_err();
        assert!(error.message.contains("damaged"), "{tool}: {}", error.message);
    }
}

#[test]
fn scans_have_no_text() {
    let b = Bench::new();
    let scan = b.run("images-to-pdf", &[&b.picture("jpg")], json!({})).files[0].clone();
    assert!(b.run("pdf-to-text", &[&scan], json!({})).note.unwrap().contains("scan"));
}

#[test]
fn marks_work_with_shared_and_indirect_page_details() {
    let b = Bench::new();
    let input = b.dir.join("shared.pdf");
    write_pdf(&input, 2, false);
    let plain = std::fs::read_to_string(&input).unwrap();
    let variants = [
        // The page size is only given once, for all pages.
        plain.replace("/MediaBox [0 0 300 400] ", "").replace("/Type /Pages", "/Type /Pages /MediaBox [0 0 300 400]"),
        // The size, a number in it and the rotation are separate objects.
        plain
            .replace("/MediaBox [0 0 300 400] ", "/MediaBox 90 0 R /Rotate 92 0 R ")
            .replace("xref\n", "90 0 obj\n[0 0 91 0 R 400]\nendobj\n91 0 obj\n300\nendobj\n92 0 obj\n0\nendobj\nxref\n"),
        plain.replace("/MediaBox [0 0 300 400]", "/MediaBox [0 0 300 400] /UserUnit 2"),
    ];
    for (i, text) in variants.iter().enumerate() {
        std::fs::write(&input, text).unwrap();
        let numbered = b.one("number-pdf-pages", &input, json!({}));
        let page = &pages(&b, &numbered)[1];
        assert!(page.width() < page.height(), "variant {i}");
        assert!(ink(page, (0.4, 0.88), (0.6, 1.0)) > 10, "variant {i}: the number is missing");
    }
}

/// Sets boxes on the pages made by `write_pdf`.
fn with_boxes(path: &Path, boxes: &str) {
    let text = std::fs::read_to_string(path).unwrap().replace("/MediaBox [0 0 300 400]", &format!("/MediaBox [0 0 300 400] {boxes}"));
    std::fs::write(path, text).unwrap();
}

#[test]
fn marks_do_not_move_cropped_pages() {
    let b = Bench::new();
    for rotated in [false, true] {
        let input = b.dir.join(format!("boxes {rotated}.pdf"));
        write_pdf(&input, 1, rotated);
        with_boxes(&input, "/CropBox [20 100 280 350] /TrimBox [60 120 250 330]");
        let before = &pages(&b, &input)[0];
        let numbered = b.one("number-pdf-pages", &input, json!({}));
        let after = &pages(&b, &numbered)[0];
        assert_eq!(before.dimensions(), after.dimensions());
        // Everything except the bottom strip with the number is the same picture as before.
        let limit = before.height() * 85 / 100;
        let moved = before.enumerate_pixels().filter(|(x, y, p)| *y < limit && after.get_pixel(*x, *y).0[0].abs_diff(p.0[0]) > 40).count();
        assert!(moved < 10, "{moved} pixels changed (rotated: {rotated})");
        assert!(ink(after, (0.4, 0.85), (0.6, 1.0)) > 10, "the number is missing (rotated: {rotated})");
        let bytes = String::from_utf8_lossy(&std::fs::read(&numbered).unwrap()).into_owned();
        assert!(bytes.contains("/TrimBox"), "the boxes are back");
    }
}

#[test]
fn scanned_tiff_keeps_all_pages() {
    let b = Bench::new();
    // Two one-page files joined by hand: the first page links to the second.
    let page = |shade: u8| {
        let mut file = std::io::Cursor::new(Vec::new());
        image::GrayImage::from_pixel(40, 30, image::Luma([shade])).write_to(&mut file, image::ImageFormat::Tiff).unwrap();
        file.into_inner()
    };
    let mut joined = Vec::new();
    let mut encoder = tiff_joiner(&page(255), &page(0));
    joined.append(&mut encoder);
    let input = b.path("tiff");
    std::fs::write(&input, joined).unwrap();
    let made = b.run("images-to-pdf", &[&input], json!({})).files[0].clone();
    let shown = pages(&b, &made);
    assert_eq!(shown.len(), 2);
    assert_eq!([color(&shown[0], 0.5, 0.5), color(&shown[1], 0.5, 0.5)], ["white", "black"]);
    assert!(b.run("convert-images", &[&input], json!({})).warning.unwrap().contains("several pages"));
}

/// Puts two little-endian TIFF files into one by moving the offsets of the second.
fn tiff_joiner(first: &[u8], second: &[u8]) -> Vec<u8> {
    let four = |b: &[u8], at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap()) as usize;
    let mut a = first.to_vec();
    a.resize(a.len().next_multiple_of(4), 0);
    let base = a.len();
    let mut c = second.to_vec();
    let directory = four(&c, 4);
    let count = usize::from(u16::from_le_bytes([c[directory], c[directory + 1]]));
    for i in 0..count {
        let entry = directory + 2 + i * 12;
        let tag = u16::from_le_bytes([c[entry], c[entry + 1]]);
        let kind = usize::from(u16::from_le_bytes([c[entry + 2], c[entry + 3]]));
        let size = [0, 1, 1, 2, 4, 8][kind.min(5)] * four(&c, entry + 4);
        // Values over 4 bytes are stored elsewhere. Tag 273 says where the picture itself is.
        if size > 4 || tag == 273 {
            let moved = (four(&c, entry + 8) + base) as u32;
            c[entry + 8..entry + 12].copy_from_slice(&moved.to_le_bytes());
        }
    }
    let first_directory = four(&a, 4);
    let link = first_directory + 2 + usize::from(u16::from_le_bytes([a[first_directory], a[first_directory + 1]])) * 12;
    a[link..link + 4].copy_from_slice(&((base + directory) as u32).to_le_bytes());
    a.extend(c);
    a
}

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
        let cropped = &pages(&b, &b.one("crop-pdf", &input, json!({"mode": "sides", "left": 0, "right": 0, "top": 0, "bottom": 40})))[1];
        assert!(cropped.width() == page.width() && cropped.height() < page.height(), "variant {i}");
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

#[test]
fn organize() {
    let b = Bench::new();
    let input = pdf(&b, 8);
    let outcome = b.run("organize-pdf", &[&input], json!({"order": "3, 1, 2, 5-6, 6-5"}));
    let found = text(&b, &outcome.files[0]);
    let order: Vec<&str> = found.lines().filter_map(|line| line.strip_prefix("Hello page ")).collect();
    assert_eq!(order, ["3", "1", "2", "5", "6", "6", "5"]);
    assert_eq!(outcome.note.unwrap(), "Pages left out: 4, 7-8.");
    let all = b.run("organize-pdf", &[&input], json!({"order": "8-1"}));
    assert!(all.note.is_none() && text(&b, &all.files[0]).starts_with("Hello page 8"));
    assert!(b.try_run("organize-pdf", &[&input], json!({"order": "1, 9"})).unwrap_err().message.contains("has 8 pages"));
}

/// Gives the pages made by `write_pdf` more objects, starting with number 90.
fn with_objects(path: &Path, page: &str, catalog: &str, objects: &[&str]) {
    let extra: String = objects.iter().enumerate().map(|(i, object)| format!("{} 0 obj\n{object}\nendobj\n", 90 + i)).collect();
    let text = std::fs::read_to_string(path).unwrap();
    let text = text.replace("/MediaBox", &format!("{page} /MediaBox")).replace("/Type /Catalog", &format!("/Type /Catalog {catalog}"));
    std::fs::write(path, text.replace("xref\n0", &format!("{extra}xref\n0"))).unwrap();
}

/// A form with a text field, a checked box, a link, a yellow square and a comment, all without a
/// saved look. That is how many programs fill in forms.
fn write_form(path: &Path, rotated: bool, name: &str, details: &str) {
    write_pdf(path, 1, rotated);
    let name = format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V {name} /DA (/F1 14 Tf 0 g) /Rect [40 240 200 262] /F 4 >>");
    with_objects(
        path,
        "/Annots [90 0 R 91 0 R 92 0 R 93 0 R 94 0 R]",
        &format!("/AcroForm << /Fields [90 0 R 91 0 R] {details} /DA (/F1 0 Tf 0 g) /DR << /Font << /F1 3 0 R >> >> >>"),
        &[
            &name,
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /V /Yes /AS /Yes /Rect [40 200 60 220] /F 4 /AP << /N << /Yes 95 0 R >> >> >>",
            "<< /Type /Annot /Subtype /Link /Rect [40 290 200 320] /A << /S /URI /URI (https://example.com/) >> /Border [0 0 0] >>",
            "<< /Type /Annot /Subtype /Square /C [1 1 0] /IC [1 1 0] /Rect [220 100 280 160] /F 4 >>",
            "<< /Type /Annot /Subtype /Text /Contents (a comment) /T (Bob) /Rect [220 300 240 320] /F 4 >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 36 >>\nstream\n0 0 1 rg 0 0 20 20 re f             \nendstream",
        ],
    );
}

fn bytes(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).into_owned()
}

/// Counts pixels of roughly this color.
fn count(image: &image::RgbImage, wanted: [u8; 3]) -> usize {
    image.pixels().filter(|p| p.0.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 30)).count()
}

#[test]
fn flatten() {
    let b = Bench::new();
    for (rotated, details) in [(false, ""), (true, ""), (false, "/NeedAppearances true"), (true, "/NeedAppearances true")] {
        let input = b.dir.join(format!("{rotated} {}.pdf", details.len()));
        write_form(&input, rotated, "(Ada Lovelace)", details);
        let outcome = b.run("flatten-pdf", &[&input], json!({}));
        assert!(outcome.warning.unwrap().contains("text inside them is gone"));
        let flat = &outcome.files[0];
        assert!(text(&b, flat).contains("Ada Lovelace"), "{rotated} {details}");
        let saved = bytes(flat);
        assert!(!saved.contains("/Widget") && !saved.contains("/AcroForm") && !saved.contains("/Square"), "{rotated} {details}");
        assert!(saved.contains("https://example.com/"), "the link still works");
        let (before, after) = (&pages(&b, &input)[0], &pages(&b, flat)[0]);
        assert_eq!(before.dimensions(), after.dimensions());
        assert!(count(after, [255, 255, 0]) > 4000, "the square is missing");
        // The same picture as before, apart from a few soft edges.
        let changed = before.pixels().zip(after.pixels()).filter(|(a, b)| a.0[0].abs_diff(b.0[0]) > 100).count();
        assert!(changed < 100, "{changed} pixels changed ({rotated} {details})");
    }
    let plain = b.dir.join("plain.pdf");
    write_pdf(&plain, 1, false);
    assert!(b.run("flatten-pdf", &[&plain], json!({})).files.is_empty());
    // PDFium can't write "Ğ" in a field that has no look yet. That must not go unnoticed.
    let turkish = b.dir.join("turkish.pdf");
    write_form(&turkish, false, "<FEFF015E0075006C00650020011E>", "/NeedAppearances true");
    let outcome = b.run("flatten-pdf", &[&turkish], json!({}));
    let shown = text(&b, &outcome.files[0]);
    assert!(shown.contains("Şule Ğ") || outcome.warning.unwrap().contains("Some letters"), "{shown}");
}

#[test]
fn crop() {
    let b = Bench::new();
    let size = |page: &image::RgbImage| (page.width() as f32 / 96.0 * 25.4, page.height() as f32 / 96.0 * 25.4);
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    for (rotated, boxes) in
        [(false, ""), (true, ""), (false, "/CropBox [20 100 280 350]"), (true, "/CropBox [20 100 280 350]"), (true, "/UserUnit 2")]
    {
        let input = b.dir.join(format!("{rotated} {}.pdf", boxes.len()));
        write_pdf(&input, 2, rotated);
        with_boxes(&input, boxes);
        let before = &pages(&b, &input)[0];
        // Whole pixels, so that the letters keep their soft edges: 12.7 mm are 48 pixels.
        let sides = json!({"mode": "sides", "left": 12.7, "top": 6.35, "right": 0, "bottom": 12.7});
        let after = &pages(&b, &b.one("crop-pdf", &input, sides))[0];
        let ((w, h), (new_w, new_h)) = (size(before), size(after));
        // PDFium ignores the scale of large sheets.
        let unit = if boxes.contains("UserUnit") { 0.5 } else { 1.0 };
        assert!(near(new_w, w - 12.7 * unit) && near(new_h, h - 19.05 * unit), "{rotated} {boxes}: {w}x{h} to {new_w}x{new_h}");
        let px = |mm: f32| (mm * unit * 96.0 / 25.4).round() as u32;
        let shifted = image::imageops::crop_imm(before, px(12.7), px(6.35), after.width(), after.height()).to_image();
        let moved = shifted.pixels().zip(after.pixels()).filter(|(a, b)| a.0[0].abs_diff(b.0[0]) > 160).count();
        assert!(moved < 60, "{moved} pixels moved ({rotated} {boxes})");

        let auto = &pages(&b, &b.one("crop-pdf", &input, json!({"space": 0, "same": false})))[0];
        let (w, h) = auto.dimensions();
        let rim = [(0, 0, w, 4), (0, h - 4, w, 4), (0, 0, 4, h), (w - 4, 0, 4, h)];
        for (x, y, w, h) in rim {
            let edge = image::imageops::crop_imm(auto, x, y, w, h).to_image();
            assert!(edge.pixels().any(|p| p.0[0] < 200), "side {x} {y} of {:?} is not tight ({rotated} {boxes})", auto.dimensions());
        }
        assert!(ink(auto, (0.0, 0.0), (1.0, 1.0)).abs_diff(ink(before, (0.0, 0.0), (1.0, 1.0))) < 80, "nothing is lost");
    }
    let input = pdf(&b, 1);
    let error = b.try_run("crop-pdf", &[&input], json!({"mode": "sides", "left": 90, "right": 90})).unwrap_err();
    assert!(error.message.contains("all of page 1"), "{}", error.message);
}

#[test]
fn clean() {
    let b = Bench::new();
    let input = b.path("pdf");
    write_form(&input, false, "(Ada)", "");
    let text_before = text(&b, &input);
    let source = std::fs::read_to_string(&input).unwrap();
    let extra = [
        "<< /Title (SECRET-title) /Author (SECRET-author) /CreationDate (D:20200101) >>".to_string(),
        "<< /Type /Metadata /Subtype /XML /Length 10 >>\nstream\nSECRET-xmp\nendstream".into(),
        "<< /Type /Filespec /F (SECRET-name.txt) /EF << /F 103 0 R >> >>".into(),
        "<< /Type /EmbeddedFile /Length 11 >>\nstream\nSECRET-file\nendstream".into(),
        "<< /S /JavaScript /JS (SECRET-script) >>".into(),
        "<< /Type /Annot /Subtype /FileAttachment /FS 102 0 R /Contents (SECRET-clip) /Rect [5 5 20 20] >>".into(),
        "<< /Type /Sig /ByteRange [0 1 2 3] /Name (SECRET-signer) /Contents <00> >>".into(),
    ];
    let extra: String = extra.iter().enumerate().map(|(i, object)| format!("{} 0 obj\n{object}\nendobj\n", 100 + i)).collect();
    let planted = source
        .replace("/Type /Catalog", "/Type /Catalog /Metadata 101 0 R /OpenAction 104 0 R /Names << /EmbeddedFiles << /Names [(SECRET-key) 102 0 R] >> /JavaScript << /Names [(a) 104 0 R] >> >>")
        .replace("/T (Bob)", "/T (SECRET-Bob) /M (D:SECRET-day)")
        .replace("94 0 R]", "94 0 R 105 0 R]")
        .replace("/T (name)", "/T (name) /AA << /K 104 0 R >>")
        .replace("/Type /Page /", "/Type /Page /PieceInfo << /App << /Private (SECRET-app) >> >> /B 106 0 R /")
        .replace("xref\n0", &format!("{extra}xref\n0"))
        .replace("/Root 1 0 R", "/Root 1 0 R /Info 100 0 R /ID [(SECRET-id-000000) (SECRET-id-000000)]");
    std::fs::write(&input, planted).unwrap();
    let look = pages(&b, &input);
    let outcome = b.run("clean-pdf", &[&input], json!({}));
    let cleaned = &outcome.files[0];
    // Unpacked, so nothing can hide in compressed parts.
    let open = b.dir.join("open.pdf");
    let status = std::process::Command::new(engines_dir().join("qpdf.exe"))
        .args(["--qdf", "--object-streams=disable", "--decode-level=specialized"])
        .args([cleaned, &open])
        .status();
    assert!(status.unwrap().success());
    for file in [cleaned, &open] {
        let bytes = bytes(file);
        let left = bytes.find("SECRET").map(|at| &bytes[at..at + 20]);
        assert_eq!(left, None);
        for word in ["/JavaScript", "/EmbeddedFile", "/Metadata", "/Info ", "/PieceInfo"] {
            assert!(!bytes.contains(word), "{word}");
        }
    }
    let note = outcome.note.unwrap();
    assert!(note.contains("Attached files removed: 1.") && note.contains("Scripts removed: 1."), "{note}");
    assert!(outcome.warning.unwrap().contains("signature"));
    // The form, the comment, the link and the look are still there.
    assert_eq!(text(&b, cleaned), text_before);
    let opened = bytes(&open);
    for word in ["(name)", "(a comment)", "https://example.com/"] {
        assert!(opened.contains(word), "{word} is missing");
    }
    // Only the paper clip in the corner is gone.
    let clean_look = pages(&b, cleaned);
    let limit = look[0].height() * 9 / 10;
    let changed = look[0].enumerate_pixels().filter(|(x, y, p)| *y < limit && clean_look[0].get_pixel(*x, *y) != *p).count();
    assert_eq!(changed, 0);
}

#[test]
fn sheets() {
    let b = Bench::new();
    // The colors of a page say which one it is and which way up it is.
    let page = |i: usize| format!("{} rg 0 0 300 400 re f 0 g 0 380 300 20 re f\n", ["1 0 0", "0 0 1", "1 1 1", "0 1 0", "1 0 0"][i]);
    let write = |path: &Path, rotated: bool, boxes: &str| {
        write_pdf(path, 5, rotated);
        let mut text = std::fs::read_to_string(path).unwrap();
        for i in 0..5 {
            let old = format!("BT /F1 24 Tf 40 300 Td (Hello page {}) Tj ET", i + 1);
            let new = format!("{}0 g {old}", page(i));
            text = text.replace(&format!("<< /Length {} >>\nstream\n{old}", old.len()), &format!("<< /Length {} >>\nstream\n{new}", new.len()));
        }
        std::fs::write(path, text).unwrap();
        with_boxes(path, boxes);
    };
    for boxes in ["", "/CropBox [30 40 270 360]"] {
        let input = b.dir.join(format!("upright {}.pdf", boxes.len()));
        write(&input, false, boxes);
        let outcome = b.run("pages-per-sheet", &[&input], json!({}));
        assert!(outcome.note.unwrap().contains("3 sheets"));
        let two = pages(&b, &outcome.files[0]);
        assert!(two[0].width() > two[0].height());
        assert_eq!(
            [color(&two[0], 0.25, 0.7), color(&two[0], 0.75, 0.7), color(&two[2], 0.25, 0.7), color(&two[2], 0.75, 0.7)],
            ["red", "blue", "red", "white"]
        );
        assert_eq!(text(&b, &outcome.files[0]).matches("Hello page").count(), 5, "text stays text");
        let four = pages(&b, &b.one("pages-per-sheet", &input, json!({"count": "4", "paper": "letter"})));
        assert!(four.len() == 2 && four[0].width() < four[0].height());
        assert_eq!([color(&four[0], 0.25, 0.35), color(&four[0], 0.75, 0.35), color(&four[0], 0.25, 0.85)], ["red", "blue", "white"]);
    }
    // Turned pages are wide, so they go on top of each other.
    let input = b.dir.join("turned.pdf");
    write(&input, true, "");
    let two = &pages(&b, &b.one("pages-per-sheet", &input, json!({})))[0];
    assert!(two.width() < two.height());
    assert_eq!([color(two, 0.3, 0.25), color(two, 0.3, 0.75)], ["red", "blue"]);
    assert!(count(two, [0, 0, 0]) > 1000);

    // Form entries are on the sheets too.
    let form = b.dir.join("form.pdf");
    write_form(&form, false, "(Ada Lovelace)", "/NeedAppearances true");
    assert!(text(&b, &b.one("pages-per-sheet", &form, json!({}))).contains("Ada Lovelace"));
}

/// Turns a PDF into a scan: one picture per page and no text.
fn scan(b: &Bench, path: &Path) -> PathBuf {
    let folder = b.one("pdf-to-images", path, json!({"dpi": "300"}));
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    b.run("images-to-pdf", &files, json!({})).files[0].clone()
}

/// Every word of the first page with its box as shares of the page as seen: left, top, right, bottom.
fn words(path: &Path) -> Vec<(String, [f32; 4])> {
    use pdfium_render::prelude::{PdfRenderConfig, Pdfium};
    // The tools have loaded the library already.
    let pdfium = Pdfium::default();
    let pdf = pdfium.load_pdf_from_file(path, None).unwrap();
    let page = pdf.pages().get(0).unwrap();
    let (w, h) = (page.width().value * 10.0, page.height().value * 10.0);
    let config = PdfRenderConfig::new().set_target_size(w as i32, h as i32);
    let seen = |x, y| {
        let (x, y) = page.points_to_pixels(x, y, &config).unwrap();
        (x as f32 / w, y as f32 / h)
    };
    let mut words: Vec<(String, [f32; 4])> = vec![(String::new(), [0.0; 4])];
    for c in page.text().unwrap().chars().iter() {
        let letter = c.unicode_char().unwrap_or(' ');
        if letter.is_whitespace() || letter.is_control() {
            words.push((String::new(), [0.0; 4]));
            continue;
        }
        let r = c.tight_bounds().unwrap();
        // A turned page swaps the corners.
        let (a, b) = (seen(r.left(), r.top()), seen(r.right(), r.bottom()));
        let place = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
        let (word, all) = words.last_mut().unwrap();
        *all = if word.is_empty() { place } else { [all[0].min(place[0]), all[1].min(place[1]), all[2].max(place[2]), all[3].max(place[3])] };
        word.push(letter);
    }
    words.retain(|(word, _)| !word.is_empty());
    words
}

/// Checks that every word was found, and lies where `original` has it.
#[track_caller]
fn assert_same_words(made: &Path, original: &Path) {
    let made = words(made);
    // A lone 1 looks just like an I.
    for (word, place) in words(original).into_iter().filter(|(word, _)| word != "1") {
        let (_, found) = made.iter().find(|(w, _)| *w == word).unwrap_or_else(|| panic!("{word} is missing: {made:?}"));
        let off = place.iter().zip(found).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(off < 0.015, "{word} should be at {place:?}, not {found:?}");
    }
}

#[test]
fn searchable() {
    let b = Bench::new();
    let page = b.dir.join("page.pdf");
    write_pdf(&page, 2, false);
    let page = b.one("watermark-pdf", &page, json!({"label": "Search this heading quickly", "place": "top", "opacity": 100, "color": "black"}));
    let input = scan(&b, &page);
    assert!(text(&b, &input).is_empty());
    let made = b.one("searchable-pdf", &input, json!({"language": "en"}));
    assert_same_words(&made, &page);
    assert!(text(&b, &made).contains("Search this heading quickly\nHello page"));
    // The scan itself is the same data, and the page looks the same.
    let photo = |path: &Path| {
        let all = std::fs::read(path).unwrap();
        let at = all.windows(3).position(|w| w == [0xff, 0xd8, 0xff]).unwrap();
        all[at..at + 50_000].to_vec()
    };
    assert!(photo(&input) == photo(&made), "the scan was changed");
    assert!(pages(&b, &input) == pages(&b, &made), "the text can be seen");
    // Now there is nothing left to do.
    let again = b.run("searchable-pdf", &[&made], json!({}));
    assert!(again.files.is_empty() && again.note.unwrap().contains("already has text"));

    // Only the pages without text are read.
    let mixed = b.run("merge-pdfs", &[&page, &input], json!({})).files[0].clone();
    let outcome = b.run("searchable-pdf", &[&mixed], json!({"language": "en"}));
    assert_eq!(text(&b, &outcome.files[0]).matches("Hello page").count(), 4);
    assert!(outcome.note.unwrap().contains("2 of 4 pages already had text"));

    // Nothing to read.
    let picture = b.run("images-to-pdf", &[&b.picture("png")], json!({})).files[0].clone();
    assert!(b.run("searchable-pdf", &[&picture], json!({})).note.unwrap().contains("No text was found"));
}

#[test]
fn searchable_turned_cropped_and_crooked() {
    let b = Bench::new();
    let label = |path: &Path, label: &str| b.one("watermark-pdf", path, json!({"label": label, "place": "top", "opacity": 100, "color": "black"}));
    let page = b.dir.join("page.pdf");
    write_pdf(&page, 1, false);
    let page = label(&page, "Quarterly report about bridges");
    // A scan that lies on its side, with a flag that shows it upright.
    let scanned = scan(&b, &page);
    let turned = b.one("rotate-pdf", &b.one("rotate-pdf", &scanned, json!({"turn": "+90"})), json!({"turn": "-90"}));
    let folder = b.one("pdf-to-images", &b.one("rotate-pdf", &page, json!({"turn": "-90"})), json!({"dpi": "300"}));
    let lying = b.run("images-to-pdf", &[&folder.join("page 001.jpg")], json!({})).files[0].clone();
    let upright = b.one("rotate-pdf", &lying, json!({"turn": "+90"}));
    for input in [turned, upright] {
        assert_same_words(&b.one("searchable-pdf", &input, json!({"language": "en"})), &page);
    }
    // Cropped by hand, with the same crop on the original.
    let sides = json!({"mode": "sides", "left": 2, "top": 1, "right": 1, "bottom": 40});
    let sides_in_scan = json!({"mode": "sides", "left": 2.0 * SCAN, "top": SCAN, "right": SCAN, "bottom": 40.0 * SCAN});
    let cropped = b.one("crop-pdf", &scanned, sides_in_scan);
    assert_same_words(&b.one("searchable-pdf", &cropped, json!({"language": "en"})), &b.one("crop-pdf", &page, sides));

    // Three degrees crooked. The text has to follow the lines.
    let straight = b.one("pdf-to-images", &page, json!({"dpi": "300"})).join("page 001.jpg");
    let straight = image::open(straight).unwrap().to_rgb8();
    let (sin, cos) = 3.0_f32.to_radians().sin_cos();
    let (w, h) = (straight.width() as f32 / 2.0, straight.height() as f32 / 2.0);
    let turned = image::RgbImage::from_fn(straight.width(), straight.height(), |x, y| {
        let (x, y) = (x as f32 - w, y as f32 - h);
        let (x, y) = (x * cos + y * sin + w, y * cos - x * sin + h);
        let inside = x >= 0.0 && y >= 0.0;
        straight.get_pixel_checked(x as u32, y as u32).filter(|_| inside).copied().unwrap_or(image::Rgb([255; 3]))
    });
    let crooked = b.dir.join("crooked.png");
    turned.save(&crooked).unwrap();
    let input = b.run("images-to-pdf", &[&crooked], json!({})).files[0].clone();
    let made = b.one("searchable-pdf", &input, json!({"language": "en"}));
    let found = words(&made);
    let at = |word: &str| found.iter().find(|(w, _)| w == word).unwrap_or_else(|| panic!("{word}: {found:?}")).1;
    let (first, last) = (at("Quarterly"), at("bridges"));
    let image = image::open(&crooked).unwrap().to_rgb8();
    for place in [first, last] {
        let inside = ink(&image, (place[0], place[1]), (place[2], place[3]));
        assert!(inside > 500, "no letters under the word at {place:?}");
    }
    assert!(last[1] - first[1] > 0.015, "the line goes down to the right: {first:?} {last:?}");
}

/// How much larger the pages of `scan` are than the original.
const SCAN: f64 = 0.5 * 300.0 / 72.0;

#[test]
fn searchable_turkish() {
    let b = Bench::new();
    let page = b.dir.join("page.pdf");
    write_pdf(&page, 1, false);
    let page = b.one("watermark-pdf", &page, json!({"label": "Çağrı Şişli İstanbul üzüm", "place": "top", "opacity": 100, "color": "black"}));
    match b.try_run("searchable-pdf", &[&scan(&b, &page)], json!({"language": "tr"})) {
        Ok(outcome) => {
            let found = text(&b, &outcome.files[0]);
            assert!(found.contains("Çağrı Şişli İstanbul üzüm"), "{found}");
        }
        // Not every PC can read Turkish.
        Err(error) => assert!(error.message.contains("Installed now"), "{}", error.message),
    }
}

#[test]
fn clean_photos() {
    let b = Bench::new();
    let photo = b.picture("jpg");
    let mut jpeg = std::fs::read(&photo).unwrap();
    // A comment inside the JPG, like a camera writes.
    jpeg.splice(2..2, b"\xff\xfe\x00\x0dSECRET-GPS!".iter().copied());
    std::fs::write(&photo, jpeg).unwrap();
    let input = b.run("images-to-pdf", &[&photo], json!({})).files[0].clone();
    assert!(bytes(&input).contains("SECRET-GPS"));
    let cleaned = b.one("clean-pdf", &input, json!({}));
    assert!(!bytes(&cleaned).contains("SECRET-GPS"));
    assert!(pages(&b, &input) == pages(&b, &cleaned));
}

/// Black ink on gray, uneven paper, like a photo of a signature: a thick line from corner to corner.
fn signature_photo(b: &Bench) -> PathBuf {
    let path = b.dir.join("signature.png");
    let photo = image::RgbImage::from_fn(600, 300, |x, y| {
        let on_line = (150..450).contains(&x) && (y as i32 - (75 + (x as i32 - 150) / 2)).abs() < 8;
        let paper = 200 + (x / 20) as u8;
        image::Rgb(if on_line { [10, 10, 60] } else { [paper, paper, paper] })
    });
    photo.save(&path).unwrap();
    path
}

#[test]
fn sign() {
    let b = Bench::new();
    let photo = signature_photo(&b);
    let signed = |input: &Path, values: serde_json::Value| b.one("sign-pdf", input, values);
    for (rotated, boxes) in [(false, ""), (true, ""), (true, "/CropBox [20 100 280 350]")] {
        let input = b.dir.join(format!("{rotated} {}.pdf", boxes.len()));
        write_pdf(&input, 3, rotated);
        with_boxes(&input, boxes);
        let before = pages(&b, &input);
        let made = signed(&input, json!({"picture": photo, "width": 25.4, "edge": 12.7}));
        let after = pages(&b, &made);
        assert!(before[0] == after[0] && before[1] == after[1], "only the last page is signed");
        // One inch wide and half as high, half an inch from the corner. Only the ink is there.
        let (page, old) = (&after[2], &before[2]);
        let changed: Vec<(u32, u32)> =
            page.enumerate_pixels().filter(|(x, y, p)| p.0[0].abs_diff(old.get_pixel(*x, *y).0[0]) > 60).map(|(x, y, _)| (x, y)).collect();
        let range = |values: Vec<u32>| (*values.iter().min().unwrap(), *values.iter().max().unwrap());
        let (left, right) = range(changed.iter().map(|p| p.0).collect());
        let (top, bottom) = range(changed.iter().map(|p| p.1).collect());
        let (w, h) = page.dimensions();
        let near = |a: u32, b: u32| a.abs_diff(b) <= 3;
        assert!(
            near(left, w - 144) && near(right, w - 48) && near(bottom, h - 48) && near(top, h - 48 - 53),
            "{left} {right} {top} {bottom} of {w} {h}"
        );
        assert_eq!([page.get_pixel(w - 60, h - 95).0, page.get_pixel(w - 130, h - 55).0], [[255; 3]; 2], "the paper can be seen");
    }
    let input = pdf(&b, 2);
    let paper = signed(&input, json!({"picture": photo, "clear": false, "place": "top-left", "page": "all"}));
    assert!(pages(&b, &paper).iter().all(|page| count(page, [205, 205, 205]) > 1000));

    let named = signed(&input, json!({"kind": "name", "name": "Şule Ağaoğlu", "page": "number", "number": 1, "date": "ymd"}));
    let found = text(&b, &named);
    let date = found.split_whitespace().find(|word| word.starts_with("20") && word.len() == 10);
    assert!(found.contains("Şule Ağaoğlu") && date.is_some(), "{found}");
    let chinese = b.run("sign-pdf", &[&input], json!({"kind": "name", "name": "王小明"}));
    assert!(chinese.warning.unwrap().contains("normal font"));

    for (values, message) in [
        (json!({}), "choose a file"),
        (json!({"kind": "name"}), "can't be empty"),
        (json!({"kind": "name", "name": "A", "page": "number", "number": 3}), "has 2 pages"),
    ] {
        let error = b.try_run("sign-pdf", &[&input], values).unwrap_err();
        assert!(error.message.contains(message), "{}", error.message);
    }
    let empty = b.dir.join("empty.png");
    image::RgbImage::from_pixel(50, 50, image::Rgb([255; 3])).save(&empty).unwrap();
    assert!(b.try_run("sign-pdf", &[&input], json!({"picture": empty})).unwrap_err().message.contains("No signature"));
}

#[test]
fn new_tools_keep_forms_and_refuse_locked_files() {
    let b = Bench::new();
    let input = b.path("pdf");
    write_form(&input, false, "(Ada)", "/NeedAppearances true");
    for (tool, values) in [
        ("organize-pdf", json!({"order": "1, 1"})),
        ("crop-pdf", json!({})),
        ("sign-pdf", json!({"kind": "name", "name": "Ada"})),
        ("clean-pdf", json!({})),
    ] {
        let made = bytes(&b.one(tool, &input, values));
        assert!(made.contains("/AcroForm") && made.contains("/Widget") && made.contains("https://example.com/"), "{tool}");
    }
    // Opens without a password, but nobody may change it.
    let restricted = b.dir.join("restricted.pdf");
    let status = std::process::Command::new(engines_dir().join("qpdf.exe"))
        .args(["--encrypt", "", "owner", "256", "--modify=none", "--"])
        .args([&input, &restricted])
        .status();
    // 3 means "with warnings", because the test file is written by hand.
    assert!(matches!(status.unwrap().code(), Some(0 | 3)));
    assert!(b.run("clean-pdf", &[&restricted], json!({})).warning.is_none());
    let locked = b.one("protect-pdf", &input, json!({"password": "secret"}));
    for (tool, values) in [
        ("organize-pdf", json!({"order": "1"})),
        ("crop-pdf", json!({})),
        ("sign-pdf", json!({"kind": "name", "name": "Ada"})),
        ("clean-pdf", json!({})),
        ("flatten-pdf", json!({})),
        ("pages-per-sheet", json!({})),
        ("searchable-pdf", json!({})),
    ] {
        let error = b.try_run(tool, &[&locked], values).unwrap_err();
        assert!(error.message.contains("locked with a password"), "{tool}: {}", error.message);
    }
}

#[test]
fn long_paths() {
    let b = Bench::new();
    let folder = b.dir.join("long ".repeat(20).trim()).join("path ".repeat(30).trim());
    let folder = PathBuf::from(format!(r"\\?\{}", folder.display()));
    std::fs::create_dir_all(&folder).unwrap();
    let input = folder.join("form.pdf");
    write_form(&input, false, "(Ada)", "/NeedAppearances true");
    for (tool, values) in [
        ("organize-pdf", json!({"order": "1, 1"})),
        ("crop-pdf", json!({})),
        ("sign-pdf", json!({"kind": "name", "name": "Ada"})),
        ("clean-pdf", json!({})),
        ("flatten-pdf", json!({})),
        ("pages-per-sheet", json!({})),
    ] {
        assert!(text(&b, &b.one(tool, &input, values)).contains("Hello page 1"), "{tool}");
    }
}

#[test]
fn scans_with_a_stamped_line_become_searchable() {
    let b = Bench::new();
    let page = pdf(&b, 1);
    let stamped = b.one("number-pdf-pages", &scan(&b, &page), json!({"style": "page-of"}));
    assert!(text(&b, &stamped).contains("Page 1 of 1"));
    let made = b.one("searchable-pdf", &stamped, json!({"language": "en"}));
    assert!(text(&b, &made).contains("Hello page"));
    // The added text counts, even if it is short.
    assert!(b.run("searchable-pdf", &[&made], json!({})).files.is_empty());
}

#[test]
fn flattening_leaves_no_hidden_comments_and_shows_nothing_new() {
    let b = Bench::new();
    let input = pdf(&b, 1);
    let plain = std::fs::read_to_string(&input).unwrap();
    let look = "/AP << /N 93 0 R >>";
    let text_with_notes = plain.replace("/Resources", "/Annots [90 0 R 91 0 R 92 0 R] /Resources").replace(
        "xref\n",
        &format!(
            "90 0 obj\n<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (SECRETNOTE) /Popup 91 0 R {look} >>\nendobj\n\
             91 0 obj\n<< /Type /Annot /Subtype /Popup /Rect [40 10 90 60] /Parent 90 0 R >>\nendobj\n\
             92 0 obj\n<< /Type /Annot /Subtype /Square /F 32 /Rect [150 50 290 200] {look} >>\nendobj\n\
             93 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 14 >>\nstream\n0 0 10 10 re f\nendstream\nendobj\nxref\n"
        ),
    );
    std::fs::write(&input, text_with_notes).unwrap();
    let outcome = b.run("flatten-pdf", &[&input], json!({}));
    assert!(outcome.warning.unwrap().contains("text inside them is gone"));
    let bytes = std::fs::read(&outcome.files[0]).unwrap();
    assert!(!bytes.windows(10).any(|w| w == b"SECRETNOTE"), "the comment is still in the file");
    let page = &pages(&b, &outcome.files[0])[0];
    assert_eq!(ink(page, (0.5, 0.5), (0.97, 0.88)), 0, "a field that is never shown was printed");
    assert!(ink(page, (0.03, 0.92), (0.1, 0.98)) > 50, "the note lost its icon");
}

#[test]
fn changing_a_signed_pdf_gives_a_warning() {
    let b = Bench::new();
    let input = pdf(&b, 2);
    assert!(b.run("rotate-pdf", &[&input], json!({})).warning.is_none());
    let signed = std::fs::read_to_string(&input).unwrap().replace("xref\n", "90 0 obj\n<< /Type /Sig /ByteRange [0 1 2 3] >>\nendobj\nxref\n");
    std::fs::write(&input, signed).unwrap();
    for (tool, values) in [("rotate-pdf", json!({})), ("number-pdf-pages", json!({})), ("organize-pdf", json!({"order": "2, 1"}))] {
        assert!(b.run(tool, &[&input], values).warning.unwrap_or_default().contains("digital signature"), "{tool}");
    }
}

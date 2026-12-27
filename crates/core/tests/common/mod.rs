//! Test bench: a folder with an awkward name, the real engines and small generated files.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

use ots_core::engine::Engines;
use ots_core::tool::Outcome;
use ots_core::worker::{self, Folders, Request};
use serde_json::Value;

/// Spaces, accents, quotes, "%d" and brackets all break careless tools.
pub const AWKWARD: &str = "Ünïcode ş 100%d & 'q' [x] (1)";

pub struct Bench {
    pub dir: PathBuf,
    _temp: tempfile::TempDir,
}

pub fn engines_dir() -> PathBuf {
    let dir = std::path::absolute(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/engines")).unwrap();
    assert!(dir.join("manifest.json").exists(), "run scripts/fetch-engines.ps1 first");
    dir
}

impl Bench {
    pub fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join(AWKWARD);
        std::fs::create_dir(&dir).unwrap();
        Self { dir, _temp: temp }
    }

    pub fn folders(&self) -> Folders {
        Folders {
            engines: Engines { dir: engines_dir(), data_dir: self._temp.path().join("data") },
            out_dir: None,
            fallback_dir: self._temp.path().join("fallback"),
        }
    }

    pub fn path(&self, extension: &str) -> PathBuf {
        self.dir.join(format!("{AWKWARD}.{extension}"))
    }

    /// Makes a file with FFmpeg. `args` ends where the output name would go.
    pub fn make(&self, extension: &str, args: &str) -> PathBuf {
        self.make_named(&format!("{AWKWARD}.{extension}"), args)
    }

    pub fn make_named(&self, name: &str, args: &str) -> PathBuf {
        let plain = self._temp.path().join(format!("plain.{}", name.rsplit('.').next().unwrap()));
        let status = Command::new(engines_dir().join("ffmpeg.exe"))
            .args(["-v", "error", "-nostdin", "-y"])
            .args(args.split_whitespace())
            .arg(&plain)
            .status()
            .unwrap();
        assert!(status.success(), "fixture {name}");
        let path = self.dir.join(name);
        std::fs::rename(plain, &path).unwrap();
        path
    }

    /// 2 seconds, 320 × 240: left half red, right half blue, with a tone.
    pub fn video(&self) -> PathBuf {
        self.make("mp4", &format!("{TWO_COLORS} -f lavfi -i sine=440:d=2 -c:v libx264 -preset ultrafast -pix_fmt yuv420p -c:a aac -shortest"))
    }

    pub fn audio(&self, extension: &str) -> PathBuf {
        self.make(extension, "-f lavfi -i sine=440:d=3")
    }

    /// 200 × 100: left half red, right half blue.
    pub fn picture(&self, extension: &str) -> PathBuf {
        let path = self.path(extension);
        two_color_image().save(&path).unwrap();
        path
    }

    pub fn try_run(&self, tool: &str, inputs: &[&Path], values: Value) -> ots_core::Result<Outcome> {
        let request = Request {
            tool: tool.into(),
            inputs: inputs.iter().map(|p| p.to_path_buf()).collect(),
            text: String::new(),
            values: serde_json::from_value(values).unwrap(),
        };
        let before: Vec<Vec<u8>> = inputs.iter().map(|p| std::fs::read(p).unwrap_or_default()).collect();
        std::fs::create_dir_all(self._temp.path().join("fallback")).unwrap();
        let result = worker::run(&request, &self.folders(), &|_| {});
        for (path, before) in inputs.iter().zip(before) {
            assert!(std::fs::read(path).unwrap_or_default() == before, "{tool} changed its input");
        }
        for entry in std::fs::read_dir(&self.dir).unwrap() {
            let name = entry.unwrap().file_name();
            assert!(!name.to_string_lossy().starts_with("~ots-"), "{tool} left {name:?} behind");
        }
        result
    }

    pub fn run(&self, tool: &str, inputs: &[&Path], values: Value) -> Outcome {
        self.try_run(tool, inputs, values).unwrap_or_else(|e| panic!("{tool}: {}\n{}", e.message, e.detail))
    }

    /// Runs a tool that makes exactly one file.
    pub fn one(&self, tool: &str, input: &Path, values: Value) -> PathBuf {
        let outcome = self.run(tool, &[input], values);
        assert_eq!(outcome.files.len(), 1, "{tool}: {outcome:?}");
        assert!(outcome.files[0].exists());
        outcome.files[0].clone()
    }

    pub fn text(&self, tool: &str, text: &str, values: Value) -> ots_core::Result<Outcome> {
        let request = Request { tool: tool.into(), text: text.into(), values: serde_json::from_value(values).unwrap(), ..Request::default() };
        std::fs::create_dir_all(self._temp.path().join("fallback")).unwrap();
        worker::run(&request, &self.folders(), &|_| {})
    }
}

const TWO_COLORS: &str = "-f lavfi -i color=red:s=160x240:r=30:d=2[r];color=blue:s=160x240:r=30:d=2[b];[r][b]hstack";

pub fn two_color_image() -> image::RgbImage {
    image::RgbImage::from_fn(200, 100, |x, _| image::Rgb(if x < 100 { [255, 0, 0] } else { [0, 0, 255] }))
}

pub fn probe(path: &Path) -> Value {
    let out = Command::new(engines_dir().join("ffprobe.exe"))
        .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams", "-i"])
        .arg(path)
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

/// "h264 320x240", "aac"
pub fn streams(path: &Path) -> Vec<String> {
    let info = probe(path);
    let list = info["streams"].as_array().unwrap();
    list.iter()
        .map(|s| {
            let codec = s["codec_name"].as_str().unwrap_or("?");
            if s["codec_type"] == "video" { format!("{codec} {}x{}", s["width"], s["height"]) } else { codec.to_string() }
        })
        .collect()
}

pub fn seconds(path: &Path) -> f64 {
    probe(path)["format"]["duration"].as_str().unwrap().parse().unwrap()
}

#[track_caller]
pub fn assert_seconds(path: &Path, expected: f64) {
    let actual = seconds(path);
    assert!((actual - expected).abs() < 0.15, "{actual} s instead of {expected} s");
}

/// One frame as a picture. `at` counts from the start.
pub fn frame(path: &Path, at: f64) -> image::RgbImage {
    let out = Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-v", "error", "-nostdin"])
        // Jumping is not exact in camera files, not even to the start.
        .args(if at > 0.0 { vec!["-ss".into(), at.to_string()] } else { Vec::new() })
        .arg("-i")
        .arg(path)
        .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"])
        .output()
        .unwrap();
    image::load_from_memory(&out.stdout).expect("a frame").to_rgb8()
}

/// Names the color at a relative position, from (0, 0) top left to (1, 1) bottom right.
pub fn color(image: &image::RgbImage, x: f32, y: f32) -> &'static str {
    let at = |v: f32, size: u32| ((v * size as f32) as u32).min(size - 1);
    match image.get_pixel(at(x, image.width()), at(y, image.height())).0 {
        [r, g, b] if r > 180 && g < 80 && b < 80 => "red",
        [r, g, b] if b > 180 && r < 80 && g < 80 => "blue",
        [r, g, b] if r > 200 && g > 200 && b > 200 => "white",
        [r, g, b] if r < 50 && g < 50 && b < 50 => "black",
        _ => "other",
    }
}

/// A PDF with one line of text per page. `rotated` pages carry a /Rotate 90 flag.
pub fn write_pdf(path: &Path, pages: usize, rotated: bool) {
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Count {pages} /Kids [{}] >>", (0..pages).map(|i| format!("{} 0 R", 4 + i * 2)).collect::<Vec<_>>().join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for i in 0..pages {
        let rotate = if rotated { "/Rotate 90" } else { "" };
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 400] {rotate} /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + i * 2
        ));
        let content = format!("BT /F1 24 Tf 40 300 Td (Hello page {}) Tj ET", i + 1);
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let mut pdf = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let xref = pdf.len();
    pdf += &format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for offset in offsets {
        pdf += &format!("{offset:010} 00000 n \n");
    }
    pdf += &format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1);
    std::fs::write(path, pdf).unwrap();
}

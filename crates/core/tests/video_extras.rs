//! Subtitles, music, watermarks, stabilizing, contact sheets, splitting and cutting silence.

mod common;
use std::path::{Path, PathBuf};

use common::*;
use image::RgbImage;
use serde_json::json;

/// Runs FFmpeg on a result and returns everything it prints.
fn ffmpeg_log(path: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-nostdin", "-hide_banner", "-i"])
        .arg(path)
        .args(args)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// How loud a part of the sound is. Silence is about -91 dB.
fn loudness(path: &Path, from: f64, to: f64) -> f64 {
    let log = ffmpeg_log(path, &["-map", "0:a:0", "-af", &format!("atrim={from}:{to},volumedetect")]);
    log.split("mean_volume: ").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap()
}

/// The share of pixels in an area, given from 0 to 1, that pass a test.
fn share(image: &RgbImage, [x0, y0, x1, y1]: [f32; 4], test: impl Fn([u8; 3]) -> bool) -> f32 {
    let (w, h) = (image.width() as f32, image.height() as f32);
    let (mut hits, mut all) = (0, 0);
    for y in (y0 * h) as u32..(y1 * h) as u32 {
        for x in (x0 * w) as u32..(x1 * w) as u32 {
            all += 1;
            hits += u32::from(test(image.get_pixel(x, y).0));
        }
    }
    hits as f32 / all as f32
}

const ALL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

fn bright(p: [u8; 3]) -> bool {
    p.iter().all(|c| *c > 200)
}

/// Set OTS_KEEP to a folder to look at the pictures.
fn keep(name: &str, picture: &RgbImage) {
    if let Some(dir) = std::env::var_os("OTS_KEEP") {
        picture.save(Path::new(&dir).join(format!("{name}.png"))).unwrap();
    }
}

fn subtitle_file(b: &Bench, extension: &str, bytes: &[u8]) -> PathBuf {
    // Every sign that means something in a filter.
    let path = b.dir.join(format!("it's, [a] 100%; ş 字幕.{extension}"));
    std::fs::write(&path, bytes).unwrap();
    path
}

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,000\nğüşiöç İĞ 你好世界\n";

fn gray(b: &Bench) -> PathBuf {
    b.make("mp4", "-f lavfi -i color=0x404040:s=640x360:d=3 -f lavfi -i sine=d=3 -shortest")
}

#[test]
fn subtitles_in_the_picture() {
    let b = Bench::new();
    let input = gray(&b);
    let file = subtitle_file(&b, "srt", SRT.as_bytes());
    let mut sizes = Vec::new();
    for size in ["small", "normal", "large"] {
        let out = b.one("add-subtitles", &input, json!({"subtitles": file, "size": size}));
        assert_eq!(streams(&out), ["h264 640x360", "aac"]);
        assert_seconds(&out, 3.0);
        assert_eq!(share(&frame(&out, 0.5), ALL, bright), 0.0, "too early");
        assert_eq!(share(&frame(&out, 2.5), ALL, bright), 0.0, "too late");
        let picture = frame(&out, 1.5);
        keep(&format!("subtitles-{size}"), &picture);
        assert_eq!(share(&picture, [0.0, 0.0, 1.0, 0.7], bright), 0.0, "not at the bottom");
        sizes.push(share(&picture, [0.0, 0.7, 1.0, 1.0], bright));
    }
    assert!(sizes[0] > 0.0 && sizes.is_sorted_by(|a, b| a < b), "{sizes:?}");
}

#[test]
fn subtitles_of_every_kind() {
    let b = Bench::new();
    let input = gray(&b);
    let picture = |extension: &str, bytes: &[u8], letters: &str| {
        let file = subtitle_file(&b, extension, bytes);
        frame(&b.one("add-subtitles", &input, json!({"subtitles": file, "letters": letters})), 1.5)
    };
    let text = "1\n00:00:01,000 --> 00:00:02,000\nAğır ışık şöyle\n";
    let right = picture("srt", text.as_bytes(), "auto");
    // The same words in the old Turkish encoding, in UTF-16 and as VTT all have to look the same.
    let old: Vec<u8> = text
        .chars()
        .map(|c| match c {
            'ğ' => 0xf0,
            'ı' => 0xfd,
            'ş' => 0xfe,
            'ö' => 0xf6,
            c => u8::try_from(c).unwrap(),
        })
        .collect();
    let utf16: Vec<u8> = [0xfeff].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nAğır ışık şöyle\n";
    for (name, bytes, letters) in
        [("old", old.as_slice(), "auto"), ("chosen", &old, "CP1254"), ("utf-16", &utf16, "auto"), ("vtt", vtt.as_bytes(), "auto")]
    {
        assert!(picture("srt", bytes, letters) == right, "{name}");
    }
    assert!(picture("srt", &old, "CP1252") != right);

    let ass = "[Script Info]\nPlayResX: 640\nPlayResY: 360\n\n[V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, Alignment\nStyle: Big,Arial,80,&H000000FF,8\n\n[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Big,TOP\n";
    let styled = picture("ass", ass.as_bytes(), "auto");
    assert!(share(&styled, [0.2, 0.0, 0.8, 0.4], |[r, g, b]| r > 180 && g < 80 && b < 80) > 0.02, "lost its style");
}

#[test]
fn subtitles_fit_upright_videos() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=0x404040:s=360x640:d=2");
    let file = subtitle_file(&b, "srt", SRT.as_bytes());
    let picture = frame(&b.one("add-subtitles", &input, json!({"subtitles": file})), 1.5);
    keep("subtitles-upright", &picture);
    // One line, not the two or three that a size for wide videos would need.
    assert!(share(&picture, [0.0, 0.9, 1.0, 1.0], bright) > 0.0);
    assert_eq!(share(&picture, [0.0, 0.0, 1.0, 0.9], bright), 0.0);
}

#[test]
fn subtitles_as_a_track() {
    let b = Bench::new();
    let file = subtitle_file(&b, "srt", SRT.as_bytes());
    let values = json!({"subtitles": file, "mode": "track"});
    let mp4 = b.one("add-subtitles", &gray(&b), values.clone());
    assert_eq!(streams(&mp4), ["h264 640x360", "aac", "mov_text"]);
    assert_seconds(&mp4, 3.0);
    let webm = b.make("webm", "-f lavfi -i color=red:s=320x240:d=3 -c:v libsvtav1");
    let mkv = b.one("add-subtitles", &webm, values.clone());
    assert_eq!(streams(&mkv), ["av1 320x240", "subrip"]);
    // A second one keeps the first and is the one that shows.
    let both = b.one("add-subtitles", &mkv, values.clone());
    assert_eq!(streams(&both), ["av1 320x240", "subrip", "subrip"]);
    let shows = |n: usize| probe(&both)["streams"][n]["disposition"]["default"].clone();
    assert_eq!([shows(1), shows(2)], [json!(0), json!(1)]);
    let text = b.dir.join("text.srt");
    let status = std::process::Command::new(engines_dir().join("ffmpeg.exe")).args(["-v", "error", "-nostdin", "-i"]).arg(&mp4).arg(&text).status();
    assert!(status.unwrap().success());
    assert!(std::fs::read_to_string(&text).unwrap().contains("ğüşiöç İĞ 你好世界"));
    // Its pictures carry no times, so it can't be copied as it is.
    let avi = b.make("avi", "-f lavfi -i testsrc2=s=320x240:d=3 -c:v libx264 -bf 3");
    assert_seconds(&b.one("add-subtitles", &avi, values), 3.0);
}

#[test]
fn subtitle_files_that_do_not_work() {
    let b = Bench::new();
    let input = gray(&b);
    let secret = b.make_named("secret.mp4", "-f lavfi -i color=white:s=64x64:d=1");
    let list = format!("ffconcat version 1.0\nfile 'file:{}'\n", secret.to_string_lossy().replace('\\', "/").replace('\'', r"'\''"));
    let cyrillic = b"1\n00:00:01,000 --> 00:00:02,000\n\xcf\xf0\xe8\xe2\xe5\xf2 \xec\xe8\xf0\n";
    for (bytes, expected) in
        [(list.as_bytes(), "no subtitles"), (b"", "no subtitles"), (b"just some text", "no subtitles"), (cyrillic, "Choose it under Alphabet")]
    {
        let file = subtitle_file(&b, "srt", bytes);
        for mode in ["burn", "track"] {
            let error = b.try_run("add-subtitles", &[&input], json!({"subtitles": file, "mode": mode})).unwrap_err();
            assert!(error.message.contains(expected), "{} {}", error.message, error.detail);
        }
    }
    let file = subtitle_file(&b, "srt", cyrillic);
    b.one("add-subtitles", &input, json!({"subtitles": file, "letters": "CP1251"}));
    assert!(b.try_run("add-subtitles", &[&input], json!({})).unwrap_err().message.contains("choose a file"));
}

#[test]
fn music_under_and_instead_of_the_sound() {
    let b = Bench::new();
    // Sound only in the first half. The music is a third as long as the video.
    let input = b.make("mp4", "-f lavfi -i testsrc2=s=320x240:r=30:d=6 -f lavfi -i sine=440:d=3 -c:a aac");
    let music = b.make_named("it's [music] ş.mp3", "-f lavfi -i sine=880:d=2");
    let tone = |path: &Path, hz: u32| {
        let log = ffmpeg_log(path, &["-map", "0:a:0", "-af", &format!("atrim=1:2,bandpass=f={hz}:w=50,volumedetect")]);
        log.split("mean_volume: ").nth(1).unwrap().split_whitespace().next().unwrap().parse::<f64>().unwrap()
    };
    let mixed = b.one("add-music", &input, json!({"music": music, "volume": 100}));
    assert_eq!(streams(&mixed), ["h264 320x240", "aac"]);
    assert_seconds(&mixed, 6.0);
    assert!(tone(&mixed, 440) > -30.0 && tone(&mixed, 880) > -30.0);
    // Repeats, then fades out.
    assert!(loudness(&mixed, 3.2, 3.8) > -30.0);
    assert!(loudness(&mixed, 5.8, 6.0) < loudness(&mixed, 3.2, 3.8) - 15.0);

    let replaced = b.one("add-music", &input, json!({"music": music, "mode": "replace", "loop": false, "fade": false}));
    assert_seconds(&replaced, 6.0);
    assert!(tone(&replaced, 440) < tone(&replaced, 880) - 20.0);
    assert!(loudness(&replaced, 3.0, 6.0) < -70.0, "plays once");

    let quiet = b.one("add-music", &input, json!({"music": music, "volume": 10, "fade": false}));
    let change = loudness(&quiet, 4.0, 5.0) - loudness(&mixed, 3.2, 3.8);
    assert!((-22.0..-18.0).contains(&change), "{change}");
}

#[test]
fn music_for_silent_and_unusual_videos() {
    let b = Bench::new();
    let long = b.make_named("long.wav", "-f lavfi -i sine=d=20");
    let silent = b.make_named("silent.mp4", "-f lavfi -i testsrc2=s=320x240:d=4");
    let late = b.make_named("late.mkv", "-f lavfi -i testsrc2=s=320x240:d=4 -f lavfi -i sine=d=2 -output_ts_offset 50");
    let old = b.make_named("old.webm", "-f lavfi -i testsrc2=s=320x240:d=4 -c:v libsvtav1");
    for input in [&silent, &late, &old] {
        for mode in ["mix", "replace"] {
            let outcome = b.run("add-music", &[input], json!({"music": long, "mode": mode}));
            assert_eq!(outcome.warning, None);
            assert_eq!(streams(&outcome.files[0]), ["h264 320x240", "aac"]);
            assert_seconds(&outcome.files[0], 4.0);
            assert!(loudness(&outcome.files[0], 2.0, 3.0) > -45.0);
        }
    }
    let error = b.try_run("add-music", &[&silent], json!({"music": b.make_named("x.m4a", "-f lavfi -i color=red:s=64x64:d=1 -f mp4")}));
    assert!(error.unwrap_err().message.contains("no sound"));
}

#[test]
fn watermark_with_text() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=0x404040:s=640x360:d=1 -f lavfi -i sine=d=1");
    let corners = [
        ("bottom-right", [0.5, 0.5, 1.0, 1.0]),
        ("bottom-left", [0.0, 0.5, 0.5, 1.0]),
        ("top-right", [0.5, 0.0, 1.0, 0.5]),
        ("top-left", [0.0, 0.0, 0.5, 0.5]),
    ];
    for (place, area) in corners {
        let out = b.one("watermark-video", &input, json!({"label": "© Ada", "place": place, "opacity": 100}));
        assert_eq!(streams(&out), ["h264 640x360", "aac"]);
        let picture = frame(&out, 0.5);
        let inside = share(&picture, area, bright);
        assert!(inside > 0.001 && (share(&picture, ALL, bright) * 4.0 - inside).abs() < 1e-6, "{place}");
    }
    let lit = |values: serde_json::Value| {
        let picture = frame(&b.one("watermark-video", &input, values.clone()), 0.5);
        keep(&format!("watermark-{}-{}", values["name"].as_str().unwrap_or("text"), values["size"].as_str().unwrap_or("normal")), &picture);
        share(&picture, ALL, |p| p.iter().all(|c| *c > 100))
    };
    let sizes = ["small", "normal", "large"].map(|size| lit(json!({"label": r"it's 100% : {ş} \n 你好, [x];", "size": size, "place": "center"})));
    assert!(sizes[0] > 0.0 && sizes.is_sorted_by(|a, b| a < b), "{sizes:?}");
    // A long text shrinks instead of running out of the picture.
    let long = frame(&b.one("watermark-video", &input, json!({"label": "very long ".repeat(20), "place": "center", "opacity": 100})), 0.5);
    assert!(share(&long, ALL, |p| p[0] > 120) > 0.0);
    assert_eq!(share(&long, [0.0, 0.0, 0.04, 1.0], |p| p[0] > 90) + share(&long, [0.96, 0.0, 1.0, 1.0], |p| p[0] > 90), 0.0);
    assert!(b.try_run("watermark-video", &[&input], json!({"label": " "})).unwrap_err().message.contains("can't be empty"));
}

#[test]
fn watermark_with_a_logo() {
    let b = Bench::new();
    // Red with a transparent left half, whose invisible color is green.
    let logo = b.dir.join("logo's, [1];.png");
    image::RgbaImage::from_fn(200, 100, |x, _| image::Rgba(if x < 100 { [0, 255, 0, 0] } else { [255, 0, 0, 255] })).save(&logo).unwrap();
    let input = b.make("mp4", "-f lavfi -i color=black:s=1000x500:d=1");
    let out = b.one("watermark-video", &input, json!({"kind": "logo", "logo": logo, "opacity": 100, "place": "top-left"}));
    let picture = frame(&out, 0.5);
    keep("watermark-logo", &picture);
    // 20 % of 1000 × 500 px, 20 px from the corner.
    let at = |x: u32, y: u32| color(&picture, x as f32 / 1000.0, y as f32 / 500.0);
    assert_eq!([at(60, 70), at(170, 70), at(170, 30), at(170, 110), at(230, 70), at(170, 130)], ["black", "red", "red", "red", "black", "black"]);
    assert_eq!(share(&picture, ALL, |[_, g, _]| g > 60), 0.0, "invisible color shows");

    let half = frame(&b.one("watermark-video", &input, json!({"kind": "logo", "logo": logo, "opacity": 50, "place": "top-left"})), 0.5);
    let red = half.get_pixel(170, 70).0[0];
    assert!((110..145).contains(&red), "{red}");

    // Upright phone video, and a playlist that claims to be a picture.
    let phone = b.dir.join("phone.mp4");
    let status = std::process::Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-v", "error", "-display_rotation", "90", "-i"])
        .arg(&input)
        .args(["-c", "copy"])
        .arg(&phone)
        .status();
    assert!(status.unwrap().success());
    let upright = b.one("watermark-video", &phone, json!({"kind": "logo", "logo": logo, "opacity": 100, "place": "bottom-right"}));
    assert_eq!(streams(&upright), ["h264 500x1000"]);
    assert_eq!(color(&frame(&upright, 0.5), 0.94, 0.965), "red");
    let evil = b.dir.join("evil.png");
    std::fs::write(&evil, "ffconcat version 1.0\nfile phone.mp4\n").unwrap();
    assert!(b.try_run("watermark-video", &[&input], json!({"kind": "logo", "logo": evil})).is_err());
}

/// How much changes from one frame to the next, away from the edges.
fn movement(path: &Path) -> f64 {
    let log =
        ffmpeg_log(path, &["-vf", "crop=iw*0.6:ih*0.6,tblend=all_mode=difference,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-"]);
    let values: Vec<f64> = log.lines().filter_map(|l| l.strip_prefix("lavfi.signalstats.YAVG=")?.parse().ok()).collect();
    values.iter().sum::<f64>() / values.len() as f64
}

#[test]
fn stabilizing_calms_the_picture() {
    let b = Bench::new();
    // A still scene with much detail, filmed by a shaking hand.
    let shaky = b.make("mp4", "-f lavfi -i mandelbrot=s=960x540:r=30:start_scale=0.01:end_scale=0.01 -f lavfi -i sine=d=3 -t 3 -vf crop=640:360:x='160+10*sin(n*1.7)':y='90+8*cos(n*1.3)',format=yuv420p -crf 12 -preset fast");
    let before = movement(&shaky);
    for strength in ["light", "medium", "strong"] {
        let out = b.one("stabilize-video", &shaky, json!({"strength": strength}));
        assert_eq!(streams(&out), ["h264 640x360", "aac"]);
        assert_seconds(&out, 3.0);
        let after = movement(&out);
        assert!(after < before / 3.0, "{strength}: {before} to {after}");
    }
    // Nothing to hold on to, an odd size and a single frame.
    let plain = b.make_named("plain.mkv", "-f lavfi -i color=red:s=321x241:d=1 -pix_fmt yuv444p");
    assert_eq!(color(&frame(&b.one("stabilize-video", &plain, json!({})), 0.5), 0.5, 0.5), "red");
    let single = b.make_named("single.mp4", "-f lavfi -i testsrc2=s=320x240 -frames:v 1");
    b.one("stabilize-video", &single, json!({}));
}

#[test]
fn contact_sheet_shows_the_whole_video() {
    let b = Bench::new();
    // Red, then blue, then sound without a picture.
    let input = b.make(
        "mkv",
        "-f lavfi -i color=red:s=320x240:r=30:d=2[r];color=blue:s=320x240:r=30:d=2[b];[r][b]concat -f lavfi -i sine=d=8 -pix_fmt yuv420p",
    );
    for format in ["jpg", "png"] {
        let outcome = b.run("contact-sheet", &[&input], json!({"columns": 2, "rows": 2, "width": "1280", "format": format}));
        assert_eq!(outcome.warning, None);
        let sheet = image::open(&outcome.files[0]).unwrap().to_rgb8();
        keep(&format!("contact-sheet-{format}"), &sheet);
        // Two frames of 628 × 471 px in each direction, with gaps of 8 px.
        assert_eq!(sheet.dimensions(), (1280, 966));
        assert_eq!(
            [(0.25, 0.2), (0.75, 0.2), (0.25, 0.7), (0.75, 0.7), (0.5, 0.2)].map(|(x, y)| color(&sheet, x, y)),
            ["red", "red", "blue", "blue", "white"]
        );
        assert!(share(&sheet, [0.38, 0.4, 0.49, 0.49], bright) > 0.01, "no time");
    }
    let plain = b.one("contact-sheet", &input, json!({"columns": 2, "rows": 1, "times": false, "format": "png"}));
    assert!(share(&image::open(plain).unwrap().to_rgb8(), [0.02, 0.03, 0.48, 0.97], |[r, g, b]| r > 200 && g < 60 && b < 60) > 0.999);
    // More frames than the video has, and a camera file without an index.
    let single = b.make_named("single.mts", "-f lavfi -i color=red:s=320x240:r=25:d=0.2 -c:v libx264 -f mpegts");
    assert!(b.one("contact-sheet", &single, json!({"columns": 10, "rows": 2})).exists());
}

/// The parts of a split video, in order.
fn parts(folder: &Path) -> Vec<PathBuf> {
    let mut parts: Vec<_> = std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()).collect();
    parts.sort();
    parts
}

fn frames(path: &Path) -> usize {
    let log = ffmpeg_log(path, &["-map", "0:v:0", "-c", "copy"]);
    log.rsplit("frame=").next().unwrap().split_whitespace().next().unwrap().parse().unwrap()
}

#[test]
fn split_by_length() {
    let b = Bench::new();
    for (extension, codecs) in [
        ("mp4", "-c:v libx264 -preset ultrafast -c:a aac"),
        ("mkv", "-c:v libx264 -preset ultrafast -c:a aac"),
        ("webm", "-c:v libsvtav1 -preset 12 -c:a libopus"),
        ("avi", "-c:v mpeg4 -c:a libmp3lame"),
        ("mts", "-c:v libx264 -preset ultrafast -c:a ac3 -f mpegts"),
    ] {
        // Black in the first 30 seconds, then white.
        let input = b.make(extension, &format!("-f lavfi -i color=black:s=64x64:r=10:d=30[a];color=white:s=64x64:r=10:d=40[b];[a][b]concat -f lavfi -i sine=d=70 -pix_fmt yuv420p -g 20 -force_key_frames expr:gte(t,n_forced*2) {codecs}"));
        let outcome = b.run("split-video", &[&input], json!({"minutes": 0.5}));
        assert_eq!(outcome.note.as_deref(), Some("3 parts"), "{extension}");
        let parts = parts(&outcome.files[0]);
        assert_eq!(parts[0].file_name().unwrap().to_string_lossy(), format!("part 001.{extension}"));
        // There is a full picture every 2 seconds, and no part may get longer than half a minute.
        let lengths: Vec<f64> = parts.iter().map(|p| seconds(p)).collect();
        assert!(lengths[..2].iter().all(|length| (27.9..30.2).contains(length)), "{extension}: {lengths:?}");
        assert!((lengths.iter().sum::<f64>() - 70.0).abs() < 0.5, "{extension}: {lengths:?}");
        assert_eq!([&parts[0], &parts[2]].map(|p| color(&frame(p, 0.0), 0.5, 0.5)), ["black", "white"], "{extension}");
        assert!(parts.iter().all(|p| streams(p) == streams(&input)));
        assert_eq!(parts.iter().map(|p| frames(p)).sum::<usize>(), 700, "{extension} lost frames");
    }
}

#[test]
fn split_by_size() {
    let b = Bench::new();
    for extension in ["mp4", "ts"] {
        let input = b.make(extension, "-f lavfi -i testsrc2=s=640x360:r=30:d=20 -f lavfi -i sine=d=20 -vf noise=alls=30:allf=t -c:v libx264 -crf 20 -g 30 -preset ultrafast -c:a aac");
        let whole = std::fs::metadata(&input).unwrap().len();
        let parts = parts(&b.one("split-video", &input, json!({"mode": "size", "megabytes": 5})));
        let sizes: Vec<u64> = parts.iter().map(|p| std::fs::metadata(p).unwrap().len()).collect();
        assert!(sizes.iter().all(|size| *size <= 5_000_000), "{sizes:?}");
        // Parts are filled well, not cut into crumbs.
        assert!(sizes.len() as u64 <= whole / 5_000_000 * 3 / 2 + 1, "{sizes:?} of {whole}");
        assert_eq!(parts.iter().map(|p| frames(p)).sum::<usize>(), 600);
        assert!(b.run("split-video", &[&input], json!({"mode": "size", "megabytes": 1000})).files.is_empty());
    }
    let one_scene = b.make_named(
        "one.mp4",
        "-f lavfi -i testsrc2=s=640x360:r=30:d=8 -vf noise=alls=30:allf=t -crf 20 -g 999 -keyint_min 999 -sc_threshold 0 -preset ultrafast",
    );
    let error = b.try_run("split-video", &[&one_scene], json!({"mode": "size", "megabytes": 1})).unwrap_err();
    assert!(error.message.contains("compress it first"), "{}", error.message);
}

#[test]
fn cutting_silence_keeps_picture_and_sound_together() {
    let b = Bench::new();
    // Every 3 seconds there is one second of tone, and exactly then the picture is white.
    let input = b.make("mp4", "-f lavfi -i color=black:s=64x64:r=30:d=60,geq=lum='if(lt(mod(T,3),1),235,16)':cb=128:cr=128 -f lavfi -i aevalsrc='0.5*sin(2*PI*440*t)*lt(mod(t,3),1)':s=44100:d=60 -c:a aac");
    let out = b.one("cut-silence-video", &input, json!({}));
    // 2 of every 3 seconds are silent, and 0.32 to 0.36 of them stay.
    let length = seconds(&out);
    assert!((26.3..27.4).contains(&length), "{length}");
    // Compare when the tone starts with when the picture turns white, up to the very last time.
    let log = ffmpeg_log(&out, &["-vf", "signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=-", "-af", "silencedetect=noise=-40dB:d=0.2"]);
    let sounds: Vec<f64> = log.split("silence_end: ").skip(1).map(|s| s.split_whitespace().next().unwrap().parse().unwrap()).collect();
    let mut lights = Vec::new();
    let (mut time, mut was_white) = (0.0, true);
    for line in log.lines() {
        if let Some((_, t)) = line.split_once("pts_time:") {
            time = t.trim().parse().unwrap();
        } else if let Some(light) = line.strip_prefix("lavfi.signalstats.YAVG=") {
            let is_white = light.parse::<f64>().unwrap() > 128.0;
            if is_white && !was_white {
                lights.push(time);
            }
            was_white = is_white;
        }
    }
    assert_eq!(lights.len(), 19);
    for (light, sound) in lights.iter().zip(&sounds) {
        assert!((light - sound).abs() < 0.04, "picture {light}, sound {sound}");
    }
}

#[test]
fn cutting_silence_when_sound_and_picture_differ() {
    let b = Bench::new();
    // The sound is over after 4 seconds, and the picture goes on.
    let input = b.make_named(
        "short sound.mkv",
        "-f lavfi -i testsrc2=s=64x64:r=30:d=10 -f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*(lt(t\\,1)+gt(t\\,3)):s=48000:d=4 -output_ts_offset 50",
    );
    let outcome = b.run("cut-silence-video", &[&input], json!({}));
    assert_eq!(outcome.warning, None);
    assert_seconds(&outcome.files[0], 10.0 - 1.68);
    assert!(b.run("cut-silence-video", &[&b.video()], json!({})).files.is_empty());
    let mute = b.make_named("mute.mp4", "-f lavfi -i color=red:s=64x64:d=1");
    assert!(b.try_run("cut-silence-video", &[&mute], json!({})).unwrap_err().message.contains("no sound"));
}

#[test]
fn damaged_videos_get_a_warning() {
    let b = Bench::new();
    let whole = b.make("mp4", "-f lavfi -i testsrc2=s=640x360:r=30:d=40 -f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*lt(mod(t\\,4)\\,2):s=44100:d=40 -g 30 -crf 10 -preset ultrafast -c:a aac -movflags +faststart");
    let bytes = std::fs::read(&whole).unwrap();
    let half = b.dir.join("half.mp4");
    std::fs::write(&half, &bytes[..bytes.len() / 2]).unwrap();
    let music = b.make_named("music.mp3", "-f lavfi -i sine=d=2");
    let subtitles = subtitle_file(&b, "srt", SRT.as_bytes());
    for (tool, values) in [
        ("add-subtitles", json!({"subtitles": subtitles})),
        ("add-subtitles", json!({"subtitles": subtitles, "mode": "track"})),
        ("add-music", json!({"music": music})),
        ("watermark-video", json!({"label": "x"})),
        ("stabilize-video", json!({"strength": "light"})),
        ("contact-sheet", json!({})),
        ("split-video", json!({"minutes": 0.5})),
        ("split-video", json!({"mode": "size", "megabytes": 5})),
        ("cut-silence-video", json!({})),
    ] {
        let warning = b.run(tool, &[&half], values.clone()).warning.unwrap_or_default();
        assert!(warning.contains("damaged or incomplete"), "{tool} {values}: {warning}");
        assert_eq!(b.run(tool, &[&whole], values).warning, None, "{tool}");
    }
}

#[test]
fn unusual_pictures_are_handled() {
    let b = Bench::new();
    let dvd = b.make("vob", "-f lavfi -i testsrc2=s=720x576:r=25:d=2,setsar=64/45,setfield=tff -f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*lt(t\\,0.5):s=48000:d=2 -flags +ildct+ilme -c:v mpeg2video -b:v 4M -c:a ac3 -f vob");
    let hdr = b.make_named("hdr.mp4", "-f lavfi -i testsrc2=s=1024x576:d=2 -f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*lt(t\\,0.5):s=48000:d=2 -vf format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc:range=tv -c:v libx265 -x265-params log-level=error -tag:v hvc1");
    let subtitles = subtitle_file(&b, "srt", SRT.as_bytes());
    for input in [&dvd, &hdr] {
        for (tool, values) in [
            ("add-subtitles", json!({"subtitles": subtitles})),
            ("watermark-video", json!({"label": "x"})),
            ("stabilize-video", json!({})),
            ("cut-silence-video", json!({})),
        ] {
            let out = b.one(tool, input, values);
            assert_eq!(streams(&out)[0], "h264 1024x576", "{tool}");
            let picture = &probe(&out)["streams"][0];
            assert_eq!([&picture["pix_fmt"], &picture["field_order"]], ["yuv420p", "progressive"], "{tool}");
        }
        assert!(b.one("contact-sheet", input, json!({})).exists());
    }
}

#[test]
fn old_subtitles_lose_no_lines() {
    let b = Bench::new();
    let video = b.video();
    let subtitles = b.dir.join("old.srt");
    // Western European (CP1252), with a "Ž" that the first guess, Turkish, doesn't have.
    std::fs::write(&subtitles, b"1\n00:00:00,000 --> 00:00:01,000\n\x8eizek\n\n2\n00:00:01,000 --> 00:00:02,000\ncaf\xe9\n").unwrap();
    let out = b.one("add-subtitles", &video, json!({"subtitles": subtitles, "mode": "track"}));
    let text = b.dir.join("back.srt");
    let ffmpeg = std::process::Command::new(engines_dir().join("ffmpeg.exe")).args(["-v", "error", "-y", "-i"]).arg(&out).arg(&text).status();
    assert!(ffmpeg.unwrap().success());
    let text = std::fs::read_to_string(text).unwrap();
    assert!(text.contains("Žizek") && text.contains("café"), "{text}");
}

#[test]
fn subtitles_do_not_make_a_video_longer() {
    let b = Bench::new();
    let video = b.make("mkv", "-f lavfi -i color=red:s=64x64:d=2");
    let subtitles = b.dir.join("long.srt");
    std::fs::write(&subtitles, "1\n00:00:00,000 --> 00:00:01,000\nhi\n\n2\n02:00:00,000 --> 02:00:05,000\nbye\n").unwrap();
    assert_seconds(&b.one("add-subtitles", &video, json!({"subtitles": subtitles, "mode": "track"})), 2.0);
}

#[test]
fn music_without_sound_is_refused_and_long_music_noted() {
    let b = Bench::new();
    let video = b.video();
    let empty = b.dir.join("empty.wav");
    let mut wav = b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wav.extend(b"\x80\xbb\0\0\0\x77\x01\0\x02\0\x10\0data\0\0\0\0");
    std::fs::write(&empty, wav).unwrap();
    assert!(b.try_run("add-music", &[&video], json!({"music": empty})).is_err());
    let long = b.make_named("long.mp3", "-f lavfi -i sine=d=6");
    assert!(b.run("add-music", &[&video], json!({"music": long})).note.unwrap().contains("longer than the video"));
}

#[test]
fn slideshows_are_not_called_damaged() {
    let b = Bench::new();
    let slides = b.make("mp4", "-f lavfi -i testsrc2=s=320x240:r=1/5:d=20 -pix_fmt yuv420p");
    let single = b.make_named("one picture.mp4", "-f lavfi -i color=red:s=320x240:r=25 -frames:v 1 -pix_fmt yuv420p");
    for input in [&slides, &single] {
        assert_eq!(b.run("contact-sheet", &[input], json!({})).warning, None, "{input:?}");
    }
}

#[test]
fn chapters_go_when_the_times_change() {
    let b = Bench::new();
    let plain = b.make("m4a", "-f lavfi -i sine=d=4");
    let list = b.dir.join("chapters.txt");
    std::fs::write(&list, ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=2\ntitle=a\n[CHAPTER]\nTIMEBASE=1/1\nSTART=2\nEND=4\ntitle=b\n")
        .unwrap();
    let book = b.dir.join("book.m4a");
    let made = std::process::Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-v", "error", "-i"])
        .arg(&plain)
        .arg("-i")
        .arg(&list)
        .args(["-map", "0", "-map_chapters", "1", "-c", "copy"])
        .arg(&book)
        .status();
    assert!(made.unwrap().success());
    let outcome = b.run("change-audio-speed", &[&book], json!({"speed": 2}));
    assert!(outcome.note.unwrap().contains("Chapters are not kept"));
    assert_eq!(b.run("change-volume", &[&book], json!({})).note, None);
}

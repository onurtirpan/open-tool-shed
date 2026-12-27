mod common;
use common::*;
use serde_json::json;

#[test]
fn compress() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i testsrc2=s=1280x720:r=30:d=3 -f lavfi -i sine=d=3 -crf 5 -preset ultrafast -shortest");
    let out = b.one("compress-video", &input, json!({"height": "480"}));
    assert_eq!(streams(&out), ["h264 854x480", "aac"]);
    assert!(std::fs::metadata(&out).unwrap().len() < std::fs::metadata(&input).unwrap().len());
    assert_seconds(&out, 3.0);
}

#[test]
fn compress_to_a_size() {
    let b = Bench::new();
    let input =
        b.make("mp4", "-f lavfi -i testsrc2=s=1280x720:r=30:d=20 -f lavfi -i sine=d=20 -vf noise=alls=20:allf=t -crf 18 -preset ultrafast -shortest");
    assert!(std::fs::metadata(&input).unwrap().len() > 5_000_000);
    let out = b.one("compress-video", &input, json!({"mode": "size", "megabytes": 2}));
    let size = std::fs::metadata(&out).unwrap().len();
    assert!((1_000_000..=2_000_000).contains(&size), "{size}");
}

#[test]
fn compress_keeps_the_original_when_it_is_smaller() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=red:s=320x240:d=2 -crf 51");
    let outcome = b.run("compress-video", &[&input], json!({"quality": "23"}));
    assert!(outcome.files.is_empty() && outcome.note.is_some());
}

#[test]
fn convert_to_every_format() {
    let b = Bench::new();
    let input = b.video();
    for (format, expected) in [
        ("mp4", ["h264 320x240", "aac"]),
        ("mov", ["h264 320x240", "aac"]),
        ("mkv", ["h264 320x240", "aac"]),
        ("webm", [if cfg!(target_arch = "aarch64") { "av1 320x240" } else { "vp9 320x240" }, "opus"]),
        ("avi", ["mpeg4 320x240", "mp3"]),
    ] {
        let out = b.one("convert-video", &input, json!({"format": format}));
        assert_eq!(streams(&out), expected, "{format}");
        assert_seconds(&out, 2.0);
        assert_eq!(color(&frame(&out, 1.0), 0.25, 0.5), "red", "{format}");
    }
}

#[test]
fn trim_exact_and_fast() {
    let b = Bench::new();
    let input = b.video();
    assert_seconds(&b.one("trim-video", &input, json!({"start": "0.5", "end": "0:01.5"})), 1.0);
    let fast = b.one("trim-video", &input, json!({"end": "1", "fast": true}));
    assert_eq!(streams(&fast), ["h264 320x240", "aac"]);
    assert_seconds(&b.one("trim-video", &input, json!({"start": "1", "end": "99"})), 1.0);
    assert!(b.try_run("trim-video", &[&input], json!({"start": "5"})).is_err());
    assert!(b.try_run("trim-video", &[&input], json!({"start": "1", "end": "1"})).is_err());
}

#[test]
fn resize_crop_and_rotate() {
    let b = Bench::new();
    let input = b.video();
    assert_eq!(streams(&b.one("resize-video", &input, json!({"height": "360"})))[0], "h264 480x360");
    assert_eq!(streams(&b.one("resize-video", &input, json!({"height": "custom", "width": 101})))[0], "h264 100x76");
    assert_eq!(streams(&b.one("crop-video", &input, json!({})))[0], "h264 240x240");
    assert_eq!(streams(&b.one("crop-video", &input, json!({"shape": "9:16"})))[0], "h264 134x240");
    let custom = b.one("crop-video", &input, json!({"shape": "custom", "x": 160, "y": 0, "w": 100, "h": 100}));
    assert_eq!(color(&frame(&custom, 0.0), 0.5, 0.5), "blue");
    assert!(b.try_run("crop-video", &[&input], json!({"shape": "custom", "x": 300, "w": 100, "h": 100})).is_err());

    let turned = b.one("rotate-video", &input, json!({}));
    assert_eq!(streams(&turned), ["h264 240x320", "aac"]);
    let picture = frame(&turned, 1.0);
    assert_eq!([color(&picture, 0.5, 0.1), color(&picture, 0.5, 0.9)], ["red", "blue"]);
    let mirrored = frame(&b.one("rotate-video", &input, json!({"turn": "mirror"})), 1.0);
    assert_eq!(color(&mirrored, 0.1, 0.5), "blue");
}

#[test]
fn respects_phone_rotation() {
    let b = Bench::new();
    let plain = b.video();
    let phone = b.dir.join("phone.mp4");
    let status = std::process::Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-v", "error", "-display_rotation", "90", "-i"])
        .arg(&plain)
        .args(["-c", "copy"])
        .arg(&phone)
        .status();
    assert!(status.unwrap().success());
    // Shown as 240 × 320, although stored as 320 × 240.
    assert_eq!(streams(&b.one("resize-video", &phone, json!({"height": "480"})))[0], "h264 480x640");
}

#[test]
fn merge_different_clips() {
    let b = Bench::new();
    let first = b.video();
    let silent = b.make_named("silent.webm", "-f lavfi -i color=white:s=100x300:r=25:d=1 -c:v libsvtav1");
    let outcome = b.run("merge-videos", &[&first, &silent], json!({}));
    assert_eq!(streams(&outcome.files[0]), ["h264 320x240", "aac"]);
    assert_seconds(&outcome.files[0], 3.0);
    let second = frame(&outcome.files[0], 2.5);
    assert_eq!([color(&second, 0.5, 0.5), color(&second, 0.05, 0.5)], ["white", "black"]);
}

#[test]
fn mute_reverse_and_speed() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=black:s=320x240:r=30:d=1[a];color=white:s=320x240:r=30:d=1[b];[a][b]concat -f lavfi -i sine=d=2 -pix_fmt yuv420p -shortest");
    let muted = b.one("mute-video", &input, json!({}));
    assert_eq!(streams(&muted), ["h264 320x240"]);
    assert!(b.run("mute-video", &[&muted], json!({})).files.is_empty());

    let reversed = b.one("reverse-video", &input, json!({}));
    assert_seconds(&reversed, 2.0);
    assert_eq!([color(&frame(&reversed, 0.1), 0.5, 0.5), color(&frame(&reversed, 1.8), 0.5, 0.5)], ["white", "black"]);

    assert_seconds(&b.one("change-video-speed", &input, json!({"speed": 2})), 1.0);
    assert_seconds(&b.one("change-video-speed", &input, json!({"speed": 0.25})), 8.0);
}

#[test]
fn reverse_in_pieces_stays_in_sync() {
    let b = Bench::new();
    // Large enough to be cut into pieces of about a second.
    let input = b.make("mp4", "-f lavfi -i color=black:s=3840x2160:r=60:d=2[a];color=white:s=3840x2160:r=60:d=2[b];[a][b]concat -f lavfi -i sine=d=4 -preset ultrafast -shortest");
    let out = b.one("reverse-video", &input, json!({}));
    assert_seconds(&out, 4.0);
    assert_eq!([color(&frame(&out, 1.8), 0.5, 0.5), color(&frame(&out, 2.2), 0.5, 0.5)], ["white", "black"]);
}

#[test]
fn gif_audio_frames_and_info() {
    let b = Bench::new();
    let input = b.video();
    let gif = b.one("video-to-gif", &input, json!({"end": "1", "width": 160}));
    assert_eq!(streams(&gif), ["gif 160x120"]);
    assert_eq!(color(&frame(&gif, 0.0), 0.25, 0.5), "red");

    for format in ["mp3", "m4a", "wav", "flac", "ogg", "opus"] {
        assert_seconds(&b.one("extract-audio", &input, json!({"format": format})), 2.0);
    }
    let count = |values| std::fs::read_dir(b.one("extract-frames", &input, values)).unwrap().count();
    assert_eq!(count(json!({"seconds": 0.5})), 4);
    assert_eq!(count(json!({"mode": "all", "format": "png"})), 60);

    let info = b.run("media-info", &[&input], json!({})).text.unwrap();
    assert!(info.contains("320 × 240 px") && info.contains("Length: 0:00:02"), "{info}");
}

#[test]
fn hdr_becomes_normal_color() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=white:s=320x240:d=1 -vf format=yuv420p10le,setparams=color_primaries=bt2020:color_trc=arib-std-b67:colorspace=bt2020nc:range=tv -c:v libx265 -x265-params log-level=error -tag:v hvc1");
    let out = b.one("resize-video", &input, json!({"height": "360"}));
    let info = probe(&out);
    assert_eq!(info["streams"][0]["color_transfer"], "bt709");
    assert_eq!(info["streams"][0]["pix_fmt"], "yuv420p");
}

#[test]
fn bad_files_give_clear_errors() {
    let b = Bench::new();
    let broken = b.path("mp4");
    std::fs::write(&broken, "this is not a video").unwrap();
    let empty = b.dir.join("empty.mp4");
    std::fs::write(&empty, "").unwrap();
    let silent = b.make_named("silent.mp4", "-f lavfi -i color=red:s=64x64:d=1");
    let sound = b.make_named("sound.mp4", "-f lavfi -i sine=d=1");
    for path in [&broken, &empty] {
        let error = b.try_run("compress-video", &[path], json!({})).unwrap_err();
        assert!(error.message.contains("damaged"), "{}", error.message);
    }
    assert!(b.try_run("extract-audio", &[&silent], json!({})).unwrap_err().message.contains("no sound"));
    assert!(b.try_run("compress-video", &[&sound], json!({})).unwrap_err().message.contains("no video"));
    assert!(b.try_run("compress-video", &[&b.dir.join("gone.mp4")], json!({})).unwrap_err().message.contains("could not be found"));
}

#[test]
fn incomplete_files_get_a_warning() {
    let b = Bench::new();
    let whole = b.make("mp4", "-f lavfi -i testsrc2=s=640x360:r=30:d=20 -crf 10 -preset ultrafast -movflags +faststart");
    let bytes = std::fs::read(&whole).unwrap();
    let half = b.dir.join("half.mp4");
    std::fs::write(&half, &bytes[..bytes.len() / 2]).unwrap();
    for (tool, values) in [
        ("compress-video", json!({})),
        ("compress-video", json!({"mode": "size", "megabytes": 1})),
        ("reverse-video", json!({})),
        ("convert-video", json!({"format": "mkv"})),
    ] {
        let warning = b.run(tool, &[&half], values.clone()).warning.unwrap_or_default();
        assert!(warning.contains("damaged or incomplete"), "{tool} {values}: {warning}");
        assert!(b.run(tool, &[&whole], values).warning.is_none(), "{tool}");
    }
}

#[test]
fn a_file_cannot_pull_in_other_files() {
    let b = Bench::new();
    let secret = b.video();
    let secret = secret.to_string_lossy().replace('\\', "/");
    let manifest = format!(
        r#"<?xml version="1.0"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT2S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011"><Period><AdaptationSet mimeType="video/mp4"><Representation id="0" bandwidth="1"><BaseURL>file:{}</BaseURL></Representation></AdaptationSet></Period></MPD>"#,
        secret.replace('&', "&amp;")
    );
    let list = format!("ffconcat version 1.0\nfile 'file:{}'\n", secret.replace('\'', r"'\''"));
    for (name, text) in [("dash.mp4", manifest.clone()), ("list.mp4", list), ("dash.ts", manifest)] {
        let evil = b.dir.join(name);
        std::fs::write(&evil, text).unwrap();
        for tool in ["media-info", "convert-video", "extract-frames"] {
            assert!(b.try_run(tool, &[&evil], json!({})).is_err(), "{tool} opened {name}");
        }
    }
}

#[test]
fn camera_files_are_cut_exactly() {
    let b = Bench::new();
    // Black until 3 s, then white, with a full picture only every 10 s.
    let input = b.make("mts", "-f lavfi -i color=black:s=320x240:r=25:d=3[a];color=white:s=320x240:r=25:d=7[b];[a][b]concat -f lavfi -i sine=d=10 -g 250 -pix_fmt yuv420p -c:a ac3 -f mpegts");
    let out = b.one("trim-video", &input, json!({"start": "2", "end": "5"}));
    assert_seconds(&out, 3.0);
    assert_eq!([0.0, 0.9, 1.1].map(|at| color(&frame(&out, at), 0.5, 0.5)), ["black", "black", "white"]);
    // Without re-encoding the start may be early, but never late.
    let fast = b.one("trim-video", &input, json!({"start": "2", "end": "5", "fast": true}));
    assert_eq!(color(&frame(&fast, 0.0), 0.5, 0.5), "black");
    let frames = |path: &std::path::Path| std::fs::read_dir(b.one("extract-frames", path, json!({"mode": "all"}))).unwrap().count();
    assert_eq!(frames(&b.one("reverse-video", &input, json!({}))), 250);
}

#[test]
fn jpg_frames_have_the_right_colors() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i color=0xC61B1C:s=1280x720:d=1 -vf scale=out_color_matrix=bt709:out_range=tv,format=yuv420p -colorspace bt709 -color_primaries bt709 -color_trc bt709 -crf 5");
    for format in ["jpg", "png"] {
        let folder = b.one("extract-frames", &input, json!({"format": format}));
        let picture = image::open(folder.join(format!("000001.{format}"))).unwrap().to_rgb8();
        let [r, g, bl] = picture.get_pixel(600, 300).0;
        assert!(r.abs_diff(198) < 5 && g.abs_diff(27) < 5 && bl.abs_diff(28) < 5, "{format}: {r} {g} {bl}");
    }
}

#[test]
fn old_and_unusual_sources() {
    let b = Bench::new();
    // Wide DVD: 720 × 576 pixels that are shown as 1024 × 576, interlaced.
    let dvd = b.make("vob", "-f lavfi -i color=red:s=360x576:r=25:d=2[r];color=blue:s=360x576:r=25:d=2[b];[r][b]hstack,setsar=64/45,setfield=tff -f lavfi -i sine=d=2 -flags +ildct+ilme -c:v mpeg2video -b:v 4M -c:a ac3 -f vob");
    assert_eq!(streams(&b.one("crop-video", &dvd, json!({})))[0], "h264 576x576");
    assert_eq!(streams(&b.one("video-to-gif", &dvd, json!({"width": 512})))[0], "gif 512x288");
    let merged = b.run("merge-videos", &[&dvd, &dvd], json!({}));
    assert_eq!(streams(&merged.files[0])[0], "h264 1024x576");
    assert_eq!(probe(&b.one("compress-video", &dvd, json!({})))["streams"][0]["field_order"], "progressive");
    let avi = b.make("avi", "-f lavfi -i testsrc2=s=320x240:d=2 -f lavfi -i sine=d=2 -c:v libx264 -bf 3 -c:a libmp3lame");
    for input in [&dvd, &avi] {
        assert_seconds(&b.one("convert-video", input, json!({"format": "mkv"})), 2.0);
    }
    let tracks =
        b.make("mkv", "-f lavfi -i color=red:s=64x64:d=1 -f lavfi -i sine=d=1 -f lavfi -i sine=d=1 -map 0 -map 1 -map 2 -c:a:0 aac -c:a:1 wmav2");
    assert_eq!(streams(&b.one("convert-video", &tracks, json!({"format": "mp4"}))), ["h264 64x64", "aac", "aac"]);
    let fast = b.make_named("fast.mp4", "-f lavfi -i testsrc2=s=320x240:r=120:d=1");
    assert_eq!(probe(&b.one("reverse-video", &fast, json!({})))["streams"][0]["r_frame_rate"], "120/1");
}

#[test]
fn long_paths_and_read_only_folders() {
    let b = Bench::new();
    let mut deep = b.dir.clone();
    while deep.as_os_str().len() < 300 {
        deep.push("a folder with quite a long name");
    }
    std::fs::create_dir_all(&deep).unwrap();
    let inside = |from: std::path::PathBuf| {
        let to = deep.join(from.file_name().unwrap());
        std::fs::copy(&from, &to).unwrap();
        to
    };
    let (video, picture, pdf) = (inside(b.video()), inside(b.picture("png")), b.path("pdf"));
    write_pdf(&pdf, 3, false);
    let pdf = inside(pdf);
    for (tool, input, values) in [
        ("rotate-video", &video, json!({})),
        ("reverse-video", &video, json!({})),
        ("extract-frames", &video, json!({})),
        ("resize-images", &picture, json!({})),
        ("remove-metadata", &picture, json!({})),
        ("rotate-pdf", &pdf, json!({})),
        ("split-pdf", &pdf, json!({})),
        ("watermark-pdf", &pdf, json!({})),
        ("pdf-to-images", &pdf, json!({})),
    ] {
        assert!(b.one(tool, input, values).starts_with(&deep), "{tool}");
    }
}

#[test]
fn healthy_files_get_no_warning() {
    let b = Bench::new();
    let short_sound = b.make_named("short sound.mp4", "-f lavfi -i testsrc2=s=64x64:d=30 -f lavfi -i sine=d=6");
    let short_picture = b.make_named("short picture.mkv", "-f lavfi -i testsrc2=s=64x64:d=6 -f lavfi -i sine=d=30");
    let late = b.make_named("late.mkv", "-f lavfi -i testsrc2=s=320x240:d=12 -f lavfi -i sine=d=12 -output_ts_offset 50");
    for input in [&short_sound, &short_picture, &late] {
        for (tool, values) in [
            ("extract-audio", json!({})),
            ("mute-video", json!({})),
            ("video-to-gif", json!({"width": 64})),
            ("convert-video", json!({"format": "mov"})),
            ("trim-video", json!({"start": "1"})),
            ("reverse-video", json!({})),
        ] {
            assert_eq!(b.run(tool, &[input], values).warning, None, "{tool} {input:?}");
        }
    }
    let merged = b.run("merge-videos", &[&late, &short_sound], json!({}));
    assert_eq!(merged.warning, None);
    assert_seconds(&b.one("trim-video", &late, json!({"start": "2", "end": "5"})), 3.0);
}

#[test]
fn compress_with_the_graphics_card() {
    let b = Bench::new();
    let input = b.make("mp4", "-f lavfi -i testsrc2=s=1280x720:r=30:d=2 -f lavfi -i sine=d=2 -crf 5 -preset ultrafast -shortest");
    let out = b.one("compress-video", &input, json!({"engine": "gpu"}));
    assert_eq!(streams(&out), ["h264 1280x720", "aac"]);
    assert_seconds(&out, 2.0);
    // Wider than any H.264 encoder on a graphics card can do, so the processor has to help out.
    let wide = b.make("mp4", "-f lavfi -i testsrc2=s=8192x64:r=30:d=1 -crf 1 -preset ultrafast");
    let outcome = b.run("compress-video", &[&wide], json!({"engine": "gpu"}));
    assert_eq!(streams(&outcome.files[0]), ["h264 8192x64"]);
    assert!(outcome.note.unwrap().contains("the processor did it"));
    assert!(!b.run("compress-video", &[&wide], json!({})).note.unwrap().contains("processor"));
}

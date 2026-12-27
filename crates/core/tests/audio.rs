mod common;
use common::*;
use serde_json::json;

#[test]
fn convert_to_every_format() {
    let b = Bench::new();
    let input = b.audio("wav");
    for (format, codec) in [("mp3", "mp3"), ("m4a", "aac"), ("wav", "pcm_s16le"), ("flac", "flac"), ("ogg", "vorbis"), ("opus", "opus")] {
        let out = b.one("convert-audio", &input, json!({"format": format}));
        assert_eq!(streams(&out), [codec]);
        assert_seconds(&out, 3.0);
    }
}

#[test]
fn edits_keep_the_format_and_length() {
    let b = Bench::new();
    let input = b.audio("mp3");
    assert_seconds(&b.one("trim-audio", &input, json!({"start": "1", "end": "2"})), 1.0);
    assert_seconds(&b.one("change-audio-speed", &input, json!({"speed": 0.25})), 12.0);
    for (tool, values) in [("clean-up-audio", json!({})), ("normalize-volume", json!({})), ("change-volume", json!({"db": 12}))] {
        let out = b.one(tool, &input, values);
        assert_eq!(streams(&out), ["mp3"], "{tool}");
        assert_seconds(&out, 3.0);
    }
    let outcome = b.run("merge-audio", &[&input, &input], json!({"format": "flac"}));
    assert_seconds(&outcome.files[0], 6.0);
}

#[test]
fn normalizing_reaches_the_target() {
    let b = Bench::new();
    let input = b.make("wav", "-f lavfi -i sine=440:d=6 -af volume=-20dB");
    let out = b.one("normalize-volume", &input, json!({"target": "-23"}));
    let log = std::process::Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-nostdin", "-hide_banner", "-i"])
        .arg(&out)
        .args(["-af", "ebur128", "-f", "null", "NUL"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stderr).into_owned();
    let summary = &log[log.rfind("Integrated loudness").unwrap()..];
    let lufs: f64 = summary.split("I:").nth(1).unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert!((lufs + 23.0).abs() < 1.0, "{lufs}");
}

#[test]
fn silence_gives_a_clear_error() {
    let b = Bench::new();
    let input = b.make("wav", "-f lavfi -i anullsrc=d=3");
    assert!(b.try_run("normalize-volume", &[&input], json!({})).unwrap_err().message.contains("silent"));
}

#[test]
fn cover_art_survives() {
    let b = Bench::new();
    let input = b.make(
        "mp3",
        "-f lavfi -i sine=d=2 -f lavfi -i color=red:s=64x64 -frames:v 1 -map 0 -map 1 -c:v mjpeg -disposition:v attached_pic -metadata title=Song",
    );
    let out = b.one("convert-audio", &input, json!({"format": "m4a"}));
    assert_eq!(streams(&out), ["aac", "mjpeg 64x64"]);
    assert_eq!(probe(&out)["format"]["tags"]["title"], "Song");
}

#[test]
fn length_is_measured_when_it_is_not_stored() {
    let b = Bench::new();
    // Raw AAC stores no length. Loud noise followed by silence makes a guess from the bitrate wrong.
    let input = b.make("aac", "-f lavfi -i anoisesrc=d=5:a=0.9[n];anullsrc=d=40,aformat=channel_layouts=mono[s];[n][s]concat=v=0:a=1 -b:a 192k");
    assert_seconds(&b.one("trim-audio", &input, json!({"start": "1"})), 44.0);
    assert_seconds(&b.one("trim-audio", &input, json!({"start": "40", "end": "42"})), 2.0);
}

#[test]
fn incomplete_files_get_a_warning() {
    let b = Bench::new();
    let whole = b.make("flac", "-f lavfi -i anoisesrc=d=20");
    let bytes = std::fs::read(&whole).unwrap();
    let half = b.dir.join("half.flac");
    std::fs::write(&half, &bytes[..bytes.len() / 2]).unwrap();
    assert!(b.run("convert-audio", &[&half], json!({})).warning.unwrap().contains("damaged or incomplete"));
    let gaps = b.make_named("gaps.flac", "-f lavfi -i anoisesrc=d=20:r=48000,volume=enable='between(t\\,2\\,4)':volume=0");
    let bytes = std::fs::read(&gaps).unwrap();
    std::fs::write(&half, &bytes[..bytes.len() / 2]).unwrap();
    assert!(b.run("cut-silence", &[&half], json!({})).warning.unwrap().contains("damaged or incomplete"));
    assert!(b.run("cut-silence", &[&gaps], json!({})).warning.is_none());
    assert!(b.run("convert-audio", &[&whole], json!({})).warning.is_none());
}

#[test]
fn keeps_24_bits_and_surround() {
    let b = Bench::new();
    let deep = b.make("wav", "-f lavfi -i sine=d=1 -c:a pcm_s24le");
    assert_eq!(streams(&b.one("convert-audio", &deep, json!({"format": "wav"}))), ["pcm_s24le"]);
    let surround = b.make("ac3", "-f lavfi -i sine=d=1 -af aformat=channel_layouts=5.1(side)");
    for tool in ["convert-audio", "extract-audio"] {
        let input = if tool == "convert-audio" {
            surround.clone()
        } else {
            b.make_named("s.mkv", "-f lavfi -i sine=d=1 -af aformat=channel_layouts=5.1(side) -c:a ac3")
        };
        assert_eq!(probe(&b.one(tool, &input, json!({"format": "opus"})))["streams"][0]["channels"], 6, "{tool}");
    }
}

#[test]
fn silence_followed_by_sound_does_not_hang() {
    let b = Bench::new();
    let input = b.make("wav", "-f lavfi -i anullsrc=r=48000:cl=mono:d=2[s];anoisesrc=r=48000:d=2:a=0.3[n];[s][n]concat=v=0:a=1");
    for (tool, values) in [("convert-audio", json!({"format": "m4a"})), ("convert-audio", json!({"format": "m4a", "bitrate": "128"}))] {
        assert_seconds(&b.one(tool, &input, values), 4.0);
    }
    let video = b.make(
        "mkv",
        "-f lavfi -i color=red:s=64x64:d=4 -f lavfi -i anullsrc=r=48000:cl=mono:d=2[s];anoisesrc=r=48000:d=2:a=0.3[n];[s][n]concat=v=0:a=1 -c:a flac",
    );
    for (tool, values) in [
        ("trim-video", json!({"end": "3"})),
        ("change-video-speed", json!({})),
        ("convert-video", json!({"format": "mov"})),
        ("compress-video", json!({"quality": "33"})),
        ("reverse-video", json!({})),
        ("extract-audio", json!({"format": "m4a"})),
    ] {
        b.run(tool, &[&video], values);
    }
}

#[test]
fn ogg_takes_any_sample_rate() {
    let b = Bench::new();
    for rate in [8000, 16000, 22050, 32000, 44100] {
        let input = b.make("wav", &format!("-f lavfi -i sine=r={rate}:d=1"));
        for bitrate in ["128", "192", "320"] {
            b.one("convert-audio", &input, json!({"format": "ogg", "bitrate": bitrate}));
        }
    }
}

#[test]
fn cut_silence() {
    let b = Bench::new();
    // Tone, 3 s of silence, tone, 0.7 s of silence, tone, 1.8 s of silence at the end.
    let tones = "-f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*(lt(t\\,1)+between(t\\,4\\,5)+between(t\\,5.7\\,6.7))";
    for (extension, rate) in [("mp3", 44_100), ("wav", 22_050), ("wav", 11_025), ("opus", 48_000)] {
        let input = b.make(extension, &format!("{tones}:s={rate}:d=8.5"));
        assert_seconds(&b.one("cut-silence", &input, json!({})), 8.5 - 2.68 - 1.48);
        assert_seconds(&b.one("cut-silence", &input, json!({"pause": "0.5"})), 8.5 - 2.68 - 1.48 - 0.38);
        assert_seconds(&b.one("cut-silence", &input, json!({"pause": "2"})), 8.5 - 2.68);
    }
    let constant = b.audio("flac");
    let outcome = b.run("cut-silence", &[&constant], json!({}));
    assert!(outcome.files.is_empty() && outcome.note.is_some());
    let silent = b.make("wav", "-f lavfi -i anullsrc=d=5");
    assert!(b.try_run("cut-silence", &[&silent], json!({})).unwrap_err().message.contains("silent"));
}

#[test]
fn background_noise_counts_as_silence_only_when_chosen() {
    let b = Bench::new();
    let input = b.make(
        "wav",
        "-f lavfi -i anoisesrc=d=9:a=0.012:r=48000[n];aevalsrc=0.5*sin(2*PI*440*t)*(lt(t\\,3)+gt(t\\,6)):s=48000:d=9[t];[n][t]amix=normalize=0",
    );
    assert!(b.run("cut-silence", &[&input], json!({"quiet": "-50"})).files.is_empty());
    assert_seconds(&b.one("cut-silence", &input, json!({"quiet": "-30"})), 9.0 - 2.68);
}

#[test]
fn hundreds_of_pauses_are_cut() {
    let b = Bench::new();
    let input = b.make("flac", "-f lavfi -i aevalsrc=0.5*sin(2*PI*440*t)*lt(mod(t\\,2)\\,1):s=8000:d=2400");
    let length = seconds(&b.one("cut-silence", &input, json!({"pause": "0.5"})));
    assert!((1580.0..1660.0).contains(&length), "{length}");
}

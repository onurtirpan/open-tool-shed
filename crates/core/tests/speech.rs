//! `cargo test --test speech -- --ignored` downloads an AI model, so it doesn't run by default.
mod common;
use common::*;
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;

/// Spoken by the voice that comes with Windows.
fn speech(b: &Bench) -> PathBuf {
    let script = "Add-Type -AssemblyName System.Speech; $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; \
        $s.SelectVoiceByHints('NotSet', 'NotSet', 0, 'en-US'); $s.SetOutputToWaveFile($env:OTS_WAV); \
        $s.Speak('The quick brown fox jumps over the lazy dog. Yesterday we walked along the river, and in the evening we cooked soup with carrots, onions and a little bit of pepper.'); $s.Dispose()";
    let path = b.path("wav");
    let status = Command::new("powershell").args(["-NoProfile", "-Command", script]).env("OTS_WAV", &path).status().unwrap();
    assert!(status.success() && path.exists(), "this PC has no English voice");
    path
}

/// Start and end of each subtitle in seconds, and its text.
fn read_srt(path: &std::path::Path) -> Vec<(f64, f64, String)> {
    let seconds = |time: &str| ots_core::tool::parse_time(&time.replace(',', ".")).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let parts = text.trim().split("\n\n").enumerate().map(|(i, part)| {
        let mut lines = part.lines();
        assert_eq!(lines.next().unwrap(), (i + 1).to_string());
        let (from, to) = lines.next().unwrap().split_once(" --> ").unwrap();
        (seconds(from), seconds(to), lines.collect::<Vec<_>>().join(" "))
    });
    parts.collect()
}

#[test]
fn whisper_starts_on_this_pc() {
    // Needs all of its libraries. On ARM, Windows translates it.
    let out = Command::new(engines_dir().join("whisper-cli.exe")).arg("--help").output().unwrap();
    assert!(out.status.success(), "{:?}", out.status);
}

#[test]
fn needs_sound() {
    let b = Bench::new();
    let silent = b.make("mp4", "-f lavfi -i color=red:s=64x64:d=1");
    assert!(b.try_run("transcribe", &[&silent], json!({})).unwrap_err().message.contains("no sound"));
}

#[test]
#[ignore = "needs the internet"]
fn writes_down_what_is_said() {
    let b = Bench::new();
    let wav = speech(&b);
    let outcome = b.run("transcribe", &[&wav], json!({"quality": "base"}));
    let text = outcome.text.unwrap().to_lowercase();
    for word in ["quick brown fox", "lazy dog", "river", "carrots", "pepper"] {
        assert!(text.contains(word), "{word}: {text}");
    }
    assert_eq!(std::fs::read_to_string(&outcome.files[0]).unwrap().to_lowercase(), text);
    assert!(outcome.note.unwrap().contains("English"));

    // Subtitles for a video in which the sound starts after 10 seconds and is followed by silence.
    let sound = b.dir.join("sound.wav");
    std::fs::rename(&wav, &sound).unwrap();
    let video = b.dir.join("film.mkv");
    let made = Command::new(engines_dir().join("ffmpeg.exe"))
        .args(["-v", "error", "-f", "lavfi", "-i", "color=blue:s=64x64:d=60", "-itsoffset", "10", "-i"])
        .arg(&sound)
        .args(["-map", "0", "-map", "1", "-af", "apad=pad_dur=30", "-c:a", "flac"])
        .arg(&video)
        .status();
    assert!(made.unwrap().success());
    let srt = b.one("transcribe", &video, json!({"quality": "base", "format": "srt", "language": "en"}));
    assert_eq!(srt.file_name().unwrap(), "film.srt");
    let cues = read_srt(&srt);
    let length = seconds(&sound);
    assert!(cues.len() >= 3, "{cues:?}");
    assert!((cues[0].0 - 10.0).abs() < 1.0, "{cues:?}");
    assert!((cues.last().unwrap().1 - 10.0 - length).abs() < 2.0, "nothing is made up in silence: {cues:?}");
    assert!(cues.iter().all(|(from, to, text)| from < to && !text.is_empty()) && cues.windows(2).all(|c| c[0].1 <= c[1].0), "{cues:?}");
    assert!(cues[0].2.contains("fox"), "{cues:?}");
    let vtt = b.one("transcribe", &sound, json!({"quality": "base", "format": "vtt"}));
    assert!(std::fs::read_to_string(vtt).unwrap().starts_with("WEBVTT\n\n1\n00:00:0"));

    let noise = b.make("mp3", "-f lavfi -i anoisesrc=d=5:a=0.1");
    let outcome = b.run("transcribe", &[&noise], json!({"quality": "base"}));
    assert!(outcome.files.is_empty() && outcome.note.unwrap().contains("No speech"));
}

#[test]
#[ignore = "needs the internet"]
fn continues_an_interrupted_download() {
    let b = Bench::new();
    let sound = speech(&b);
    let models = b.folders().engines.data_dir.join("models");
    b.run("transcribe", &[&sound], json!({"quality": "base"}));
    let (done, part) = (models.join("ggml-base-q5_1.bin"), models.join("ggml-base-q5_1.part"));
    let bytes = std::fs::read(&done).unwrap();
    std::fs::write(&part, &bytes[..bytes.len() - 1_000_000]).unwrap();
    std::fs::remove_file(&done).unwrap();
    b.run("transcribe", &[&sound], json!({"quality": "base"}));
    assert!(std::fs::read(&done).unwrap() == bytes && !part.exists());
}

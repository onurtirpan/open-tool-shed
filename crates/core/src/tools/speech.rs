use std::path::Path;

use crate::ctx::{Ctx, Report};
use crate::media::Media;
use crate::models::{self, Model};
use crate::output::Pending;
use crate::tool::{Category, Input, Outcome, Tool, choice, parse_time};
use crate::{Error, Result, args, process};

const FILES: &[&str] = &[
    "mp3", "m4a", "wav", "flac", "ogg", "opus", "aac", "wma", "aif", "aiff", "amr", "ac3", "mka", "m4b", "mp4", "mov", "mkv", "webm", "avi", "m4v",
    "wmv", "flv", "mpg", "mpeg", "ts", "mts", "m2ts", "3gp", "ogv", "vob",
];
const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Recognize automatically"),
    ("ar", "Arabic"),
    ("bn", "Bengali"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("zh", "Chinese"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
];

pub const TOOLS: &[Tool] = &[Tool {
    id: "transcribe",
    name: "Speech to text",
    about: "Write down what is said in a recording or video, as text or subtitles. Runs on your PC.",
    category: Category::Audio,
    input: Input::EachFile { extensions: FILES },
    fields: &[
        choice("format", "Save as", "txt", &[("txt", "Text"), ("srt", "Subtitles, SRT"), ("vtt", "Subtitles for websites, VTT")]),
        choice("language", "Spoken language", "auto", LANGUAGES),
        choice("quality", "Quality", "small", &[("base", "Fast, 60 MB"), ("small", "Better, 190 MB"), ("turbo", "Best and slow, 574 MB")])
            .help("The first use downloads an AI model of this size. After that it works offline."),
    ],
    run: transcribe,
}];

/// Whisper by OpenAI, in the compact form of whisper.cpp.
macro_rules! whisper {
    ($file:literal, $bytes:literal, $sha256:literal) => {
        Model {
            file: $file,
            url: concat!("https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/", $file),
            bytes: $bytes,
            sha256: $sha256,
        }
    };
}
pub const BASE: Model = whisper!("ggml-base-q5_1.bin", 59_707_625, "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898");
pub const SMALL: Model = whisper!("ggml-small-q5_1.bin", 190_085_487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb");
pub const TURBO: Model = whisper!("ggml-large-v3-turbo-q5_0.bin", 574_041_195, "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2");

/// One piece of speech, in seconds.
#[derive(Debug, Clone, PartialEq)]
struct Cue {
    from: f64,
    to: f64,
    text: String,
}

fn transcribe(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    media.audio()?;
    let model = match ctx.values.str("quality") {
        "base" => BASE,
        "turbo" => TURBO,
        _ => SMALL,
    };
    ctx.step(0.0, 0.3);
    let model = models::get(&ctx.engines.data_dir, &model, |p| ctx.progress(p))?;
    ctx.step(0.3, 0.35);
    let (cues, language) = listen(ctx, &model, media.seconds)?;
    if cues.is_empty() {
        return Ok(Outcome::note("No speech was found in this file."));
    }
    let format = ctx.values.str("format");
    let text = match format {
        "srt" => subtitles(&cues, ","),
        "vtt" => format!("WEBVTT\n\n{}", subtitles(&cues, ".").replace('&', "&amp;").replace('<', "&lt;")),
        _ => plain(&cues),
    };
    let out = ctx.output(ctx.input(), if format == "txt" { "text" } else { "" }, format)?;
    std::fs::write(&out.path, &text)?;
    if let Some((_, name)) = LANGUAGES.iter().find(|(code, _)| ctx.values.str("language") == "auto" && *code == language) {
        ctx.note(format!("Recognized as {name}. If that is wrong, choose the language and try again."));
    }
    ctx.note("Read it through before you use it: words can be wrong or missing.");
    if media.sound_codecs.len() > 1 {
        ctx.note("Only the first sound track was read.");
    }
    Ok(Outcome { files: vec![out.commit()?], text: Some(text), ..Outcome::default() })
}

/// Runs whisper.cpp. Returns what was said and the code of the language.
fn listen(ctx: &Ctx, model: &Path, seconds: Option<f64>) -> Result<(Vec<Cue>, String)> {
    // whisper.cpp can't open paths with letters like ş. Inside this folder all names are plain.
    let models = model.parent().expect("models are in a folder");
    let folder = Pending::folder(models, "speech")?;
    (ctx.report)(Report::Temp(folder.path.clone()));
    std::fs::copy(ctx.engines.path("speech-detection.bin")?, folder.path.join("detection.bin"))?;
    let mut args = ctx.source(ctx.input());
    // Sound that starts later than the picture gets silence in front, so subtitles stay in time.
    args.extend(args!["-map", "0:a:0", "-af", "aresample=async=1:first_pts=0", "-ar", "16000", "-ac", "1", "-c:a", "pcm_s16le"]);
    args.push(folder.path.join("sound.wav").into());
    ctx.ffmpeg(args, seconds)?;

    ctx.step(0.35, 1.0);
    let mut command = ctx.engines.command("whisper-cli.exe")?;
    command.current_dir(&folder.path).arg("-m").arg(Path::new("..").join(model.file_name().unwrap_or_default()));
    command.args(["-f", "sound.wav", "-l", ctx.values.str("language"), "-t", &super::threads().to_string()]);
    // Whisper makes up sentences in silence, so it only gets the parts with speech. Short pauses stay
    // in, because it needs them to find the ends of sentences.
    command.args(["--vad", "-vm", "detection.bin", "-vt", "0.35", "-vsd", "1000", "-vp", "300"]);
    let mut cues = Vec::new();
    let finished = process::run(&mut command, None, |line| {
        let Some(cue) = parse(line) else { return };
        if let Some(seconds) = seconds {
            ctx.progress(cue.to / seconds);
        }
        cues.push(cue);
    })?;
    if finished.code != 0 {
        return Err(
            Error::new("The speech could not be recognized. The PC may not have enough free memory. Try the Fast quality.").detail(finished.stderr)
        );
    }
    let language = finished.stderr.split("auto-detected language: ").nth(1).and_then(|rest| rest.split_whitespace().next());
    Ok((cues, language.unwrap_or_default().into()))
}

/// Reads a line like "[00:00:03.280 --> 00:00:06.720]   Every tool works offline."
fn parse(line: &str) -> Option<Cue> {
    let (times, text) = line.strip_prefix('[')?.split_once("]  ")?;
    let (from, to) = times.split_once(" --> ")?;
    // Notes like [BLANK_AUDIO] are not speech.
    let is_note = text.trim().is_empty() || (text.trim().starts_with('[') && text.trim().ends_with(']'));
    let cue = Cue { from: parse_time(from)?, to: parse_time(to)?, text: text.into() };
    (!is_note).then_some(cue)
}

/// Running text, with a new paragraph after each longer pause.
fn plain(cues: &[Cue]) -> String {
    let mut text = String::new();
    let mut last = 0.0;
    for cue in cues {
        if !text.is_empty() && cue.from - last > 2.0 {
            text.push_str("\n\n");
            text.push_str(cue.text.trim_start());
        } else {
            // Languages with spaces between words start each piece with one.
            text.push_str(&cue.text);
        }
        last = cue.to;
    }
    format!("{}\n", text.trim())
}

/// The common part of SRT and VTT. They differ in the decimal sign.
fn subtitles(cues: &[Cue], decimal: &str) -> String {
    let cues: Vec<Cue> = cues.iter().flat_map(split).collect();
    let mut out = String::new();
    for (i, cue) in cues.iter().enumerate() {
        // Long enough to see, but never into the next one.
        let next = cues.get(i + 1).map(|next| next.from).filter(|next| *next > cue.from).unwrap_or(f64::MAX);
        let to = cue.to.max(cue.from + 0.5).min(next);
        out += &format!("{}\n{} --> {}\n{}\n\n", i + 1, clock(cue.from, decimal), clock(to, decimal), two_lines(&cue.text));
    }
    out
}

fn clock(seconds: f64, decimal: &str) -> String {
    let millis = (seconds * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{decimal}{:03}", millis / 3_600_000, millis / 60_000 % 60, millis / 1000 % 60, millis % 1000)
}

/// What people can read comfortably: two lines of about 42 letters.
const LINE: usize = 42;

/// Cuts a long sentence into evenly long pieces, each shown for its share of the time.
fn split(cue: &Cue) -> Vec<Cue> {
    let words: Vec<&str> = cue.text.split_whitespace().collect();
    let all: usize = words.iter().map(|w| w.chars().count() + 1).sum();
    let size = all.div_ceil(all.div_ceil(2 * LINE - 4).max(1));
    let time = |letters: usize| cue.from + (cue.to - cue.from) * letters as f64 / all as f64;
    let (mut pieces, mut text, mut start, mut end) = (Vec::new(), String::new(), 0, 0);
    for word in words {
        text = if text.is_empty() { word.into() } else { format!("{text} {word}") };
        end += word.chars().count() + 1;
        if end - start >= size || end == all {
            pieces.push(Cue { from: time(start), to: time(end), text: std::mem::take(&mut text) });
            start = end;
        }
    }
    pieces
}

fn two_lines(text: &str) -> String {
    let length = text.chars().count();
    if length <= LINE {
        return text.into();
    }
    let spaces = text.chars().enumerate().zip(text.char_indices()).filter(|((_, c), _)| *c == ' ');
    match spaces.min_by_key(|((i, _), _)| i.abs_diff(length / 2)) {
        Some((_, (at, _))) => format!("{}\n{}", &text[..at], &text[at + 1..]),
        None => text.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(from: f64, to: f64, text: &str) -> Cue {
        Cue { from, to, text: text.into() }
    }

    #[test]
    fn reads_the_output_of_whisper() {
        assert_eq!(parse("[00:00:03.280 --> 01:00:06.720]   Hi there."), Some(cue(3.28, 3606.72, " Hi there.")));
        for other in ["", "[00:00:00.000 --> 00:00:30.000]   [BLANK_AUDIO]", "whisper: loading", "[a --> b]  c", "[00:00:01.000 --> 00:00:02.000]  "]
        {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn long_sentences_become_several_subtitles() {
        let text = "one two three four five six seven eight nine ten ".repeat(4);
        let pieces = split(&cue(10.0, 20.0, &text));
        assert_eq!(pieces.len(), 3);
        assert_eq!((pieces[0].from, pieces[2].to), (10.0, 20.0));
        assert!(pieces.windows(2).all(|p| p[0].to == p[1].from));
        assert!(pieces.iter().all(|p| two_lines(&p.text).lines().all(|line| line.chars().count() <= LINE + 6)), "{pieces:?}");
        assert_eq!(pieces.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" "), text.trim());
    }

    #[test]
    fn writes_valid_subtitles() {
        let cues = [cue(0.0, 0.1, " Hello."), cue(3661.5, 3663.0, " Ciao ş.")];
        assert_eq!(subtitles(&cues, ","), "1\n00:00:00,000 --> 00:00:00,500\nHello.\n\n2\n01:01:01,500 --> 01:01:03,000\nCiao ş.\n\n");
        assert_eq!(subtitles(&[cue(0.0, 0.0, "")], ","), "");
        assert_eq!(plain(&cues), "Hello.\n\nCiao ş.\n");
        assert_eq!(plain(&[cue(0.0, 1.0, "你好"), cue(1.0, 2.0, "世界")]), "你好世界\n");
    }
}

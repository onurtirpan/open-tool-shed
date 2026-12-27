//! Finds tools the way people ask for them: "youtube", "make a photo smaller", "compres vidoe".

use std::collections::HashMap;

use serde::Serialize;

use crate::tool::Tool;
use crate::tools;

/// What people type when they want a tool, apart from its name and description. The first words
/// count most. A new tool needs a line here, a test checks that.
const LIKELY: &[(&str, &str)] = &[
    ("compress-video", "smaller shrink reduce size mb whatsapp email discord upload limit h264 h265 hevc handbrake big large movie clip"),
    ("convert-video", "mp4 mov mkv webm avi format change type transcode handbrake iphone quicktime movie wmv flv"),
    ("trim-video", "cut shorten clip start end part piece snip scissors movie"),
    ("resize-video", "resolution 1080p 720p 4k scale dimensions smaller width height"),
    ("crop-video", "vertical square portrait 9:16 aspect ratio black bars frame tiktok instagram reels shorts youtube"),
    ("merge-videos", "join combine append concat stitch together clips add"),
    ("rotate-video", "turn flip mirror sideways upside down orientation 90"),
    ("mute-video", "remove sound silent no audio delete voice silence"),
    ("reverse-video", "backwards rewind boomerang play back"),
    ("change-video-speed", "slow motion fast faster slower timelapse time lapse speed up"),
    ("video-to-gif", "animated animation meme loop mp4 clip sticker"),
    ("extract-audio", "mp3 sound song rip music from mp4 soundtrack save m4a"),
    ("extract-frames", "screenshot still picture photo image thumbnail stills jpg png snapshot"),
    ("add-subtitles", "captions srt ass vtt burn text translation subs"),
    ("add-music", "soundtrack song background sound voice over voiceover narration audio mp3 replace"),
    ("watermark-video", "logo brand copyright name text stamp overlay"),
    ("stabilize-video", "shaky shake smooth steady gopro drone wobble"),
    ("contact-sheet", "thumbnails preview overview grid storyboard frames"),
    ("split-video", "cut parts pieces chunks whatsapp discord size limit divide segments"),
    ("cut-silence-video", "pauses jump cut dead air silent quiet gaps tutorial podcast youtube"),
    ("media-info", "codec bitrate resolution fps details properties mediainfo metadata length"),
    ("convert-audio", "mp3 wav m4a flac ogg opus aac format change music song sound itunes wma"),
    ("trim-audio", "cut shorten ringtone clip part song mp3 start end sound"),
    ("merge-audio", "join combine append together songs mp3 mix sound"),
    ("clean-up-audio", "noise hiss hum denoise background voice podcast microphone enhance better quality sound wind"),
    ("normalize-volume", "loudness level even lufs podcast too quiet sound"),
    ("change-volume", "louder quieter boost gain loud quiet amplify sound mp3"),
    ("change-audio-speed", "faster slower tempo podcast audiobook slow fast sound"),
    ("cut-silence", "pauses gaps quiet dead air podcast silent remove sound"),
    ("transcribe", "transcript transcription transcribe whisper dictation subtitles captions srt meeting interview voice notes type words ai lyrics"),
    ("compress-images", "smaller shrink reduce size photo jpg jpeg png webp optimize tinypng kb mb email upload pics"),
    ("convert-images", "heic jpg jpeg png webp photo iphone format change type tiff bmp avif pics"),
    ("resize-images", "dimensions pixels scale photo width height smaller thumbnail pics"),
    ("crop-images", "cut trim square photo profile picture aspect ratio instagram pics"),
    ("rotate-images", "turn flip mirror sideways upside down photo orientation pics"),
    ("remove-metadata", "exif gps location privacy private photo strip data camera hide where"),
    ("watermark-images", "logo copyright brand name stamp photo text overlay pics"),
    ("combine-images", "collage merge join side by side grid before after stitch photos together"),
    ("frame-screenshot", "background shadow mockup beautiful pretty screen border rounded"),
    ("make-icon", "ico favicon app logo website"),
    ("picture-colors", "palette hex rgb color colour picker scheme theme eyedropper"),
    ("pictures-info", "exif metadata gps location camera date details properties photo dimensions where"),
    ("images-to-gif", "animated animation slideshow meme photos loop"),
    ("text-from-images", "ocr read recognize copy scan screenshot photo extract words handwriting receipt"),
    ("remove-background", "transparent cutout cut out bg erase photo product portrait ai green screen png"),
    ("blur-faces", "hide anonymous anonymize censor pixelate privacy private people person photo gdpr"),
    ("enlarge-images", "upscale upscaler bigger sharper enhance quality resolution hd 4k blurry ai photo old better"),
    ("merge-pdfs", "join combine together append documents files bind"),
    ("split-pdf", "separate divide extract pages cut parts document"),
    ("compress-pdf", "smaller shrink reduce size email upload mb limit document"),
    ("rotate-pdf", "turn sideways upside down pages scan document orientation"),
    ("remove-pdf-pages", "delete page erase cut blank document"),
    ("organize-pdf", "reorder rearrange sort move extract pages order duplicate document"),
    ("crop-pdf", "margins trim cut borders white space document"),
    ("pages-per-sheet", "print printing 2-up n-up booklet handout save paper two four"),
    ("searchable-pdf", "ocr scan scanned recognize text copy select document paper"),
    ("sign-pdf", "signature contract esign docusign autograph agreement form document name"),
    ("flatten-pdf", "form fields lock annotations comments read only fixed document"),
    ("clean-pdf", "metadata privacy private author hidden strip data anonymize document"),
    ("protect-pdf", "lock encrypt encryption secure security private document"),
    ("unlock-pdf", "decrypt open unprotect crack locked restriction document"),
    ("watermark-pdf", "draft confidential stamp logo text overlay document"),
    ("number-pdf-pages", "numbering paginate footer bates count document"),
    ("images-to-pdf", "photo jpg jpeg png scan convert document combine receipts pics"),
    ("pdf-to-images", "jpg jpeg png convert picture photo export screenshot"),
    ("pdf-to-text", "copy txt words convert read pdf word document"),
    (
        "download-video",
        "youtube link tiktok instagram reels shorts facebook twitter x reddit vimeo url website web internet online save yt-dlp ytdl mp3 music song movie playlist",
    ),
    ("qr-code", "barcode scan wifi website menu link url"),
    ("json-formatter", "beautify pretty print validate lint minify api parse"),
    ("base64", "encode decode data uri string"),
    ("hash-files", "sha256 md5 sha1 checksum verify integrity compare duplicate"),
    ("uuid", "guid random identifier unique id"),
    ("url-encode", "percent escape query parameters decode %20 link"),
    ("password-generator", "passphrase random secure strong login key pin security"),
    ("csv-json", "excel table convert spreadsheet data xlsx"),
    ("compare-text", "diff difference changes versions code"),
    ("text-tools", "uppercase lowercase capital case sort lines duplicates word count characters letters"),
    ("timestamp", "epoch date time clock milliseconds seconds"),
    ("jwt-decoder", "token bearer auth login claims decode"),
];

/// Words that say nothing about the tool.
const FILLER: &[&str] = &[
    "a", "an", "the", "to", "my", "me", "i", "it", "this", "that", "of", "for", "from", "in", "on", "into", "with", "and", "or", "is", "are", "how",
    "do", "can", "want", "need", "please", "make", "get", "tool", "file", "files", "some", "so",
];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hit {
    pub tool: &'static str,
    /// Not named like the search, but probably what was meant.
    pub likely: bool,
}

/// Name, description and likely words of tools in the language of the interface, by id.
pub type Names = HashMap<String, [String; 3]>;

/// The best tools for these words, best first. No words, no tools. English always works, other
/// languages need their `names`.
pub fn search(query: &str, names: &Names) -> Vec<Hit> {
    let lower = query.to_lowercase();
    // A pasted address says "link", its letters don't say anything.
    let is_link = |part: &str| part.contains("://") || part.starts_with("www.");
    let words: Vec<String> =
        lower.split_whitespace().flat_map(|part| if is_link(part) { vec!["link"] } else { split(part).collect() }).map(stem).collect();
    let fillers: Vec<String> = FILLER.iter().map(|word| stem(word)).collect();
    let mut telling: Vec<&String> = words.iter().filter(|word| !fillers.contains(word)).collect();
    if telling.is_empty() {
        telling = words.iter().collect();
    }
    if telling.is_empty() {
        return Vec::new();
    }

    let rate = |forgiving: bool| -> Vec<(usize, u32, bool, &'static str)> {
        tools::all()
            .filter_map(|tool| {
                let texts = Texts::of(tool, names.get(tool.id));
                let points: Vec<_> = telling.iter().map(|word| texts.points(word, forgiving)).collect();
                let found = points.iter().filter(|(points, _)| *points > 0).count();
                // "Text tools": the filler word still tells it apart from the other tools for text.
                let named = words.iter().filter(|word| texts.name.contains(word)).count() as u32;
                let sum = points.iter().map(|(points, _)| points).sum::<u32>() + named;
                (found > 0).then_some((found, sum, !points.iter().all(|(_, literal)| *literal), tool.id))
            })
            .collect()
    };
    let mut rated = rate(false);
    if !rated.iter().any(|(found, ..)| *found == telling.len()) {
        // Something is misspelled, or no tool does all of it.
        rated = rate(true);
    }
    let most = rated.iter().map(|(found, ..)| *found).max().unwrap_or(0);
    rated.retain(|(found, ..)| *found == most);
    // The order of the tools decides between equals.
    rated.sort_by_key(|(_, points, likely, _)| (*likely, std::cmp::Reverse(*points)));
    rated.into_iter().map(|(_, _, likely, tool)| Hit { tool, likely }).collect()
}

/// The words of a tool, from telling to vague.
struct Texts {
    name: Vec<String>,
    likely: Vec<String>,
    about: Vec<String>,
}

impl Texts {
    fn of(tool: &Tool, local: Option<&[String; 3]>) -> Self {
        let [name, about, words] = local.map_or([""; 3], |texts| texts.each_ref().map(String::as_str));
        let stems = |text: &str| split(&text.to_lowercase()).map(stem).collect();
        let likely = LIKELY.iter().find(|(id, _)| *id == tool.id).map_or("", |(_, words)| words);
        Self {
            name: stems(&format!("{name} {} {} {:?}", tool.name, tool.id, tool.category)),
            likely: stems(&format!("{words} {likely}")),
            about: stems(&format!("{about} {}", tool.about)),
        }
    }

    /// How well a word fits, and whether it is really written in the name or description.
    fn points(&self, word: &str, forgiving: bool) -> (u32, bool) {
        let equal = |list: &[String]| list.iter().position(|known| known == word);
        // While somebody is still typing, the beginning of a word is enough.
        let begins = |list: &[String]| word.len() > 1 && list.iter().any(|known| known.starts_with(word));
        let literal = begins(&self.name) || begins(&self.about) || equal(&self.name).is_some();
        let points = if equal(&self.name).is_some() {
            100
        } else if begins(&self.name) {
            80
        } else if let Some(place) = equal(&self.likely) {
            70 - (place as u32).min(30)
        } else if equal(&self.about).is_some() {
            35
        } else if begins(&self.likely) {
            30
        } else if literal {
            20
        } else {
            let typo = self.name.iter().chain(&self.likely).position(|known| forgiving && is_typo(word, known));
            typo.map_or(0, |place| 18 - (place as u32).min(17))
        };
        (points, literal)
    }
}

fn split(text: &str) -> impl Iterator<Item = &str> {
    // Two signs of Hindi are not letters, but part of the word.
    text.split(|c: char| !c.is_alphanumeric() && !matches!(c, '\u{93c}' | '\u{94d}')).filter(|word| !word.is_empty())
}

/// "cropping", "cropped" and "crop" are the same word here. The result is not always a real word.
fn stem(word: &str) -> String {
    let endings = [("ing", 3), ("ed", 4), ("er", 4), ("es", 4), ("s", 3), ("e", 3)];
    let short = endings.iter().find_map(|(ending, rest)| word.strip_suffix(ending).filter(|short| short.chars().count() >= *rest)).unwrap_or(word);
    let mut letters: Vec<char> = short.chars().collect();
    if let [.., a, b] = letters[..]
        && a == b
        && a.is_alphabetic()
        && letters.len() > 3
    {
        letters.pop();
    }
    letters.into_iter().collect()
}

/// One letter wrong, missing, extra or swapped with the next one. Short words are too alike for that.
fn is_typo(word: &str, known: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (word.chars().collect(), known.chars().collect());
    if a.len().min(b.len()) < 4 || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Greater => &a[1..] == b,
        std::cmp::Ordering::Equal => a.is_empty() || a[1..] == b[1..] || (a.len() > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search(query: &str) -> Vec<Hit> {
        super::search(query, &Names::new())
    }

    fn first(query: &str) -> &'static str {
        search(query).first().map_or("nothing", |hit| hit.tool)
    }

    #[test]
    fn every_tool_has_likely_words() {
        for tool in tools::all() {
            assert!(LIKELY.iter().any(|(id, _)| *id == tool.id), "{} has no line in LIKELY", tool.id);
        }
        for (i, (id, _)) in LIKELY.iter().enumerate() {
            assert!(tools::find(id).is_some(), "{id} is not a tool");
            assert!(!LIKELY[..i].iter().any(|(other, _)| other == id), "{id} is there twice");
        }
    }

    #[test]
    fn every_tool_is_found_by_its_own_name() {
        for tool in tools::all() {
            assert!(search(tool.name).iter().take(3).any(|hit| hit.tool == tool.id), "{}: {:?}", tool.name, search(tool.name));
            assert!(search(tool.id).iter().take(3).any(|hit| hit.tool == tool.id), "{}: {:?}", tool.id, search(tool.id));
        }
    }

    #[test]
    fn people_find_what_they_mean() {
        for (query, tool) in [
            ("youtube", "download-video"),
            ("youtube to mp3", "download-video"),
            ("https://www.youtube.com/watch?v=abc", "download-video"),
            ("instagram reel", "download-video"),
            ("ocr", "text-from-images"),
            ("heic", "convert-images"),
            ("signature", "sign-pdf"),
            ("transparent", "remove-background"),
            ("shaky", "stabilize-video"),
            ("captions", "add-subtitles"),
            ("make a photo smaller", "compress-images"),
            ("make video smaller for whatsapp", "compress-video"),
            ("how do i join my pdfs", "merge-pdfs"),
            ("collage", "combine-images"),
            ("upscale", "enlarge-images"),
            ("noise", "clean-up-audio"),
            ("guid", "uuid"),
            ("sha256", "hash-files"),
            ("censor", "blur-faces"),
            ("slow motion", "change-video-speed"),
            ("compress vid", "compress-video"),
        ] {
            assert_eq!(first(query), tool, "{query}: {:?}", search(query).iter().take(5).collect::<Vec<_>>());
        }
    }

    #[test]
    fn forgives_typos_and_endings() {
        for (query, tool) in
            [("compres vidoe", "compress-video"), ("yuotube", "download-video"), ("cropping pictures", "crop-images"), ("transcribing", "transcribe")]
        {
            assert_eq!(first(query), tool, "{query}: {:?}", search(query).iter().take(5).collect::<Vec<_>>());
        }
    }

    #[test]
    fn tells_literal_and_likely_apart() {
        assert!(!search("compress video")[0].likely);
        assert!(search("youtube")[0].likely);
        assert_eq!(search("  "), []);
        assert_eq!(search("qqqqzz"), []);
        // Literal finds come first.
        let hits = search("mp3");
        assert!(hits.is_sorted_by_key(|hit| hit.likely), "{hits:?}");
    }

    #[test]
    fn knows_the_language_of_the_interface() {
        let names = Names::from([
            ("compress-video".into(), ["videoyu sikistir", "bir videoyu cok daha kucuk yap", "kucult boyut whatsapp"].map(String::from)),
            ("compress-pdf".into(), ["pdf sikistir", "bir pdf yi kucult", "boyut azalt"].map(String::from)),
            ("trim-video".into(), [" 剪  辑  视  频 ", "", " 剪  短 "].map(String::from)),
        ]);
        assert_eq!(super::search("videoyu kucult", &names)[0].tool, "compress-video");
        assert_eq!(super::search("pdf boyut", &names)[0].tool, "compress-pdf");
        assert_eq!(super::search(" 视  频  剪 ", &names)[0].tool, "trim-video");
        // English still works.
        assert_eq!(super::search("youtube", &names)[0].tool, "download-video");
    }

    #[test]
    fn every_translated_tool_is_found_by_its_name() {
        // Like `simplify` in ui/src/language.ts: Chinese and Japanese are searched letter by letter.
        let simplify = |text: &str| -> String {
            text.to_lowercase().chars().flat_map(|c| if ('\u{3040}'..='\u{9fff}').contains(&c) { vec![' ', c, ' '] } else { vec![c] }).collect()
        };
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/lang");
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let language: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let text = |english: &str| simplify(language["texts"][english].as_str().unwrap_or(english));
            let names: Names = tools::all()
                .map(|tool| (tool.id.into(), [text(tool.name), text(tool.about), simplify(language["words"][tool.id].as_str().unwrap())]))
                .collect();
            for tool in tools::all() {
                let hits = super::search(&names[tool.id][0], &names);
                assert!(hits.iter().take(3).any(|hit| hit.tool == tool.id), "{}: {}: {hits:?}", path.display(), names[tool.id][0]);
            }
            assert_eq!(super::search("youtube", &names)[0].tool, "download-video", "{}", path.display());
        }
    }
}

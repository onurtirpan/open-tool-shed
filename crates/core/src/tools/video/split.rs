use super::{Tool, extension, main_streams, tool};
use crate::args;
use crate::ctx::{Ctx, SAFE_INPUT};
use crate::media::Media;
use crate::process;
use crate::tool::{Outcome, choice, number};
use crate::{Error, Result};

pub const TOOL: Tool = tool(
    "split-video",
    "Split video",
    "Cut a long video into parts, by length or to fit a size limit. No quality is lost.",
    &[
        choice("mode", "Parts", "minutes", &[("minutes", "By length"), ("size", "By file size")]),
        number("minutes", "Longest part", 10.0, [0.5, 600.0, 0.5], "min").when("mode", &["minutes"]),
        number("megabytes", "Largest part", 10.0, [1.0, 10_000.0, 1.0], "MB").when("mode", &["size"]).help("For messengers and e-mail."),
    ],
    split,
);

/// The stretch from one complete picture to the next. Without re-encoding, a video can only be cut
/// between two of them.
struct Scene {
    start: f64,
    /// Bytes or seconds, whichever is limited.
    amount: f64,
}

fn split(ctx: &Ctx) -> Result<Outcome> {
    let media = Media::read(ctx, ctx.input())?;
    media.video()?;
    let seconds = media.seconds()?;
    let bytes = std::fs::metadata(ctx.input())?.len() as f64;
    let by_size = ctx.values.str("mode") == "size";
    let limit = if by_size { ctx.values.num("megabytes") * 1e6 } else { ctx.values.num("minutes") * 60.0 };
    if (if by_size { bytes } else { seconds }) <= limit {
        return Ok(Outcome::note("This video already fits. Nothing was saved."));
    }
    let mut scenes = scenes(ctx, &media)?;
    if by_size {
        // The container needs room too, about as much as it does now.
        let packets: f64 = scenes.iter().map(|scene| scene.amount).sum();
        scenes.iter_mut().for_each(|scene| scene.amount *= (bytes / packets).clamp(1.0, 1.5));
        if scenes.iter().any(|scene| scene.amount > limit) {
            return Err(Error::new("This video can't be cut into parts that small. Allow a larger size or compress it first."));
        }
    } else {
        for i in 0..scenes.len() {
            scenes[i].amount = scenes.get(i + 1).map_or(seconds, |next| next.start) - scenes[i].start;
        }
    }
    // The size is only an estimate, so aim lower if a part gets too big.
    for aim in if by_size { [0.99, 0.9, 0.75] } else { [1.0; 3] } {
        let cuts = cuts(&scenes, limit * aim);
        if cuts.is_empty() {
            return Err(Error::new("This video can't be cut without re-encoding. Run Compress video first and split the result."));
        }
        let folder = ctx.output_folder(ctx.input(), "parts")?;
        // "%" starts a number in this kind of file name, so any others are doubled.
        let names = format!(r"{}\part %03d.{}", folder.path.to_string_lossy().replace('%', "%%"), extension(ctx.input()));
        let mut args = ctx.source(ctx.input());
        args.extend(main_streams(ctx, &media));
        args.extend(args!["-c", "copy", "-f", "segment", "-segment_times", &cuts.join(","), "-segment_start_number", "1"]);
        args.extend(args!["-reset_timestamps", "1", &names]);
        ctx.ffmpeg(args, media.seconds)?;
        let sizes = std::fs::read_dir(&folder.path)?.map(|file| Ok(file?.metadata()?.len())).collect::<Result<Vec<_>>>()?;
        if !by_size || sizes.iter().all(|size| *size as f64 <= limit) {
            return Ok(Outcome::file(folder.commit()?).with_note(format!("{} parts", sizes.len())));
        }
    }
    Err(Error::new("This video can't be cut into parts that small. Allow a larger size or compress it first."))
}

/// Reads where the complete pictures are and how many bytes follow each of them.
fn scenes(ctx: &Ctx, media: &Media) -> Result<Vec<Scene>> {
    let format = &media.raw["format"];
    let offset = format["start_time"].as_str().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    let mut command = ctx.engines.command("ffprobe.exe")?;
    command.args(["-v", "error", "-show_entries", "packet=codec_type,pts_time,dts_time,size,flags", "-print_format", "compact=p=0"]);
    command.args(SAFE_INPUT).arg("-i").arg(ctx.input());
    let mut scenes: Vec<Scene> = Vec::new();
    process::run(&mut command, None, |line| {
        // codec_type=video|pts_time=1.000000|dts_time=0.933333|size=1234|flags=K__
        let value = |key: &str| line.split('|').find_map(|part| part.strip_prefix(key)?.strip_prefix('='));
        let time = ["pts_time", "dts_time"].into_iter().find_map(|key| value(key)?.parse::<f64>().ok());
        let is_complete_picture = value("codec_type") == Some("video") && value("flags").is_some_and(|f| f.starts_with('K'));
        if let Some(time) = time.filter(|_| is_complete_picture)
            && scenes.last().is_none_or(|last| time - offset > last.start)
        {
            scenes.push(Scene { start: time - offset, amount: 0.0 });
        }
        if let (Some(scene), Some(size)) = (scenes.last_mut(), value("size").and_then(|s| s.parse::<f64>().ok())) {
            scene.amount += size;
        }
    })?;
    Ok(scenes)
}

/// Fills each part with as many scenes as fit. FFmpeg cuts at the first complete picture after each
/// of these times, so a time halfway between two pictures is safe from rounding.
fn cuts(scenes: &[Scene], limit: f64) -> Vec<String> {
    let mut used = 0.0;
    let mut cuts = Vec::new();
    for (i, scene) in scenes.iter().enumerate() {
        if i > 0 && used + scene.amount > limit + 0.001 {
            cuts.push(format!("{:.4}", (scenes[i - 1].start + scene.start) / 2.0));
            used = 0.0;
        }
        used += scene.amount;
    }
    cuts
}

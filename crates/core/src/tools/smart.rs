//! Picture tools that use AI models. Everything is calculated on this PC by ONNX Runtime.

use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

use image::imageops::{self, FilterType as Resample};
use image::{DynamicImage, GenericImage, GenericImageView, ImageBuffer, Luma, Rgb, RgbImage, Rgba, Rgba32FImage, RgbaImage};
use ort::environment::Environment;
use ort::ep::CPU;
use ort::session::Session;
use ort::value::Tensor;
use windows::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
use windows::core::HSTRING;

use super::image::{FILES, edit, on_white, open, same_format, save, scale};
use crate::ctx::Ctx;
use crate::error::OrFail;
use crate::models::{self, Model};
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, text};
use crate::{Error, Result};

const fn tool(id: &'static str, name: &'static str, about: &'static str, fields: &'static [Field], run: fn(&Ctx) -> Result<Outcome>) -> Tool {
    Tool { id, name, about, category: Category::Images, input: Input::EachFile { extensions: FILES }, fields, run }
}

pub const TOOLS: &[Tool] = &[
    tool(
        "remove-background",
        "Remove background",
        "Cut out the person, animal or thing in a picture. The first use downloads an AI model (92 MB).",
        &[
            choice(
                "background",
                "New background",
                "transparent",
                &[("transparent", "Transparent, PNG"), ("white", "White"), ("black", "Black"), ("color", "Another color")],
            )
            .help("The first use downloads an AI model (92 MB). After that it works offline."),
            text("color", "Color", "#3b82f6", "#3b82f6").when("background", &["color"]).help("A web color like #ff8800."),
        ],
        remove_background,
    ),
    tool(
        "blur-faces",
        "Blur faces",
        "Find every face in a photo and make it unrecognizable.",
        &[choice("style", "Style", "blur", &[("blur", "Blur"), ("pixelate", "Pixelate"), ("black", "Black out")])],
        blur_faces,
    ),
    tool(
        "enlarge-images",
        "Enlarge images",
        "Make small pictures bigger and sharper. AI fills in fine detail, so it is a good guess, not a proof.",
        &[choice("factor", "Size", "2", &[("2", "2 times as wide and high"), ("4", "4 times as wide and high")])
            .help("Large photos can take several minutes.")],
        enlarge,
    ),
];

/// BiRefNet lite by Peng Zheng and others, converted so that it needs 1.5 GB of memory instead of 6.
pub const CUT_OUT: Model = Model {
    file: "birefnet-lite.onnx",
    url: "https://huggingface.co/ipsilondev/birefnet-lite-onnx/resolve/e6406f47d3833a4c613b754a7ed7ede358860ab0/model_dcn_fp16w.onnx",
    bytes: 91_570_827,
    sha256: "9af0e2e7307eba1f132817b195200296c7d13c6a6f4c789e401e5f95f902c0fc",
};

struct Net(Session);
type Outputs = HashMap<String, Vec<f32>>;

impl Net {
    fn open(ctx: &Ctx, model: &Path) -> Result<Self> {
        let start = || -> ort::Result<Self> {
            let session = Session::builder(environment(ctx)?)?
                .with_intra_threads(super::threads())?
                // Otherwise waiting threads keep the processor busy, and two jobs at once slow each other down.
                .with_intra_op_spinning(false)?
                // Slightly slower, but takes only half the memory.
                .with_memory_pattern(false)?
                .with_execution_providers([CPU::default().with_arena_allocator(false).build()])?
                .commit_from_file(model)?;
            Ok(Self(session))
        };
        start().or_fail("The AI model could not be started. Reinstalling the app usually fixes this.")
    }

    /// Takes the red, green and blue values of a picture, one color after the other.
    fn run(&mut self, input: Vec<f32>, width: u32, height: u32) -> Result<Outputs> {
        let run = || -> ort::Result<Outputs> {
            let input = Tensor::from_array(([1, 3, height as usize, width as usize], input))?;
            let outputs = self.0.run(ort::inputs![input])?;
            outputs.iter().map(|(name, value)| Ok((name.to_string(), value.try_extract_tensor::<f32>()?.1.to_vec()))).collect()
        };
        run().or_fail("The AI model could not process this picture. There may not be enough free memory. Close other apps or try a smaller picture.")
    }
}

/// ONNX Runtime allows one environment per process.
fn environment(ctx: &Ctx) -> ort::Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    let start = || {
        let library = ctx.engines.path("onnxruntime.dll").map_err(|e| e.detail)?;
        // Loaded this way, Windows also looks for the C++ runtime next to the file. Not every PC has one.
        unsafe { LoadLibraryExW(&HSTRING::from(library.as_path()), None, LOAD_WITH_ALTERED_SEARCH_PATH) }.map_err(|e| e.to_string())?;
        // Microsoft's builds report usage to Windows unless told not to.
        ort::init_from(library).map_err(|e| e.to_string())?.with_telemetry(false).build().map_err(|e| e.to_string())
    };
    ENVIRONMENT.get_or_init(start).as_ref().map_err(ort::Error::new)
}

/// The values of one output, if there are as many as the picture needs.
fn output<'a>(outputs: &'a Outputs, name: &str, length: usize) -> Result<&'a [f32]> {
    outputs.get(name).filter(|values| values.len() == length).map(Vec::as_slice).or_fail("The AI model gave an unexpected answer.")
}

fn planes(image: &RgbImage, order: [usize; 3], value: impl Fn(usize, f32) -> f32) -> Vec<f32> {
    order.into_iter().flat_map(|c| image.pixels().map(move |p| (c, f32::from(p.0[c])))).map(|(c, v)| value(c, v)).collect()
}

fn remove_background(ctx: &Ctx) -> Result<Outcome> {
    let v = &ctx.values;
    let background = match v.str("background") {
        "white" => Some([255; 3]),
        "black" => Some([0; 3]),
        "color" => Some(web_color(v.str("color"))?),
        _ => None,
    };
    let mut picture = open(ctx, ctx.input())?;
    ctx.step(0.0, 0.5);
    let model = models::get(&ctx.engines.data_dir, &CUT_OUT, |p| ctx.progress(p))?;
    ctx.step(0.5, 1.0);
    let mut result = cut_out(&mut Net::open(ctx, &model)?, &picture.image)?;
    ctx.progress(0.8);
    if let Some(color) = background {
        for p in result.pixels_mut() {
            let alpha = f32::from(p.0[3]) / 255.0;
            p.0 = [0, 1, 2, 3].map(|c| if c == 3 { 255 } else { mix(f32::from(color[c]), f32::from(p.0[c]), alpha) as u8 });
        }
    }
    picture.image = DynamicImage::ImageRgba8(result);
    let format = if background.is_some() { same_format(ctx.input()) } else { "png" };
    if background.is_some() {
        picture.image = DynamicImage::ImageRgb8(picture.image.into_rgb8());
    }
    let out = ctx.output(ctx.input(), "no background", format)?;
    save(ctx, &picture, &out.path, format, 92)?;
    Ok(Outcome::file(out.commit()?))
}

/// "#ff8800" or "f80"
fn web_color(text: &str) -> Result<[u8; 3]> {
    let digits: Option<Vec<u8>> = text.trim_start_matches('#').chars().map(|c| Some(c.to_digit(16)? as u8)).collect();
    match digits.as_deref() {
        Some(&[r, g, b]) => Ok([r * 17, g * 17, b * 17]),
        Some(&[a, b, c, d, e, f]) => Ok([a * 16 + b, c * 16 + d, e * 16 + f]),
        _ => Err(Error::new("Color: write a web color like #ff8800.")),
    }
}

fn mix(from: f32, to: f32, share: f32) -> f32 {
    from + (to - from) * share
}

fn cut_out(net: &mut Net, image: &DynamicImage) -> Result<RgbaImage> {
    const SIDE: u32 = 1024;
    let small = on_white(image).resize_exact(SIDE, SIDE, Resample::Triangle).into_rgb8();
    let input = planes(&small, [0, 1, 2], |c, v| (v / 255.0 - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c]);
    let outputs = net.run(input, SIDE, SIDE)?;
    let mask = output(&outputs, "output_image", (SIDE * SIDE) as usize)?.iter().map(|v| 1.0 / (1.0 + (-v).exp())).collect();
    let mask: ImageBuffer<Luma<f32>, Vec<f32>> = ImageBuffer::from_vec(SIDE, SIDE, mask).expect("the length was checked");
    if !mask.pixels().any(|p| p.0[0] > 0.5) {
        return Err(Error::new("No clear subject was found in this picture, so nothing was saved."));
    }
    let only = |wanted: fn(f32) -> bool| {
        Nearby::new(&RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            let [r, g, b] = small.get_pixel(x, y).0;
            Rgba([r, g, b, if wanted(mask.get_pixel(x, y).0[0]) { 255 } else { 0 }])
        }))
    };
    let (subject, background) = (only(|share| share > 0.95), only(|share| share < 0.05));
    let mut result = image.to_rgba8();
    let (width, height) = result.dimensions();
    for (x, y, p) in result.enumerate_pixels_mut() {
        let (u, v) = ((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32);
        let share = sample(&mask, u, v).0[0];
        p.0[3] = (f32::from(p.0[3]) * share).round() as u8;
        if p.0[3] == 0 {
            // Invisible isn't gone: the old background could be made visible again.
            p.0 = [0; 4];
        } else if share < 0.99
            && let (Some(front), Some(back)) = (subject.color(u, v), background.color(u, v))
        {
            // Edges and hair are a mix of both. Take the old background out.
            for c in 0..3 {
                p.0[c] = (front[c] + share * (f32::from(p.0[c]) - mix(back[c], front[c], share))) as u8;
            }
        }
    }
    Ok(result)
}

/// A smooth value between the pixels. `u` and `v` go from 0 to 1.
fn sample<P: image::Pixel<Subpixel = f32>>(image: &ImageBuffer<P, Vec<f32>>, u: f32, v: f32) -> P {
    let at = |v: f32, size: u32| (v * size as f32 - 0.5).clamp(0.0, size as f32 - 1.0);
    imageops::interpolate_bilinear(image, at(u, image.width()), at(v, image.height())).expect("the position is inside")
}

/// The color of the visible pixels around a place.
struct Nearby(Rgba32FImage);

impl Nearby {
    fn new(image: &RgbaImage) -> Self {
        let weighted = Rgba32FImage::from_fn(image.width(), image.height(), |x, y| {
            // Resizing cuts off everything above 1.
            let [r, g, b, alpha] = image.get_pixel(x, y).0.map(|v| f32::from(v) / 255.0);
            Rgba([r * alpha, g * alpha, b * alpha, alpha])
        });
        let side = |size: u32| size.div_ceil(8);
        Self(imageops::resize(&weighted, side(image.width()), side(image.height()), Resample::Triangle))
    }

    fn color(&self, u: f32, v: f32) -> Option<[f32; 3]> {
        let [r, g, b, alpha] = sample(&self.0, u, v).0;
        (alpha > 0.01).then(|| [r, g, b].map(|c| c / alpha * 255.0))
    }
}

fn blur_faces(ctx: &Ctx) -> Result<Outcome> {
    let style = ctx.values.str("style");
    let mut net = Net::open(ctx, &ctx.engines.path("faces.onnx")?)?;
    // Such a picture is meant for others, so it doesn't say where it was taken either.
    let mut picture = open(ctx, ctx.input())?.without_details();
    let found = find_faces(&mut net, &picture.image)?;
    if found.is_empty() {
        return Err(Error::new("No face was found in this picture, so nothing was saved."));
    }
    found.iter().for_each(|face| hide(&mut picture.image, face, style));
    let format = same_format(ctx.input());
    let out = ctx.output(ctx.input(), "faces hidden", format)?;
    save(ctx, &picture, &out.path, format, 92)?;
    let count = if found.len() == 1 { "1 face was hidden.".into() } else { format!("{} faces were hidden.", found.len()) };
    ctx.note("Camera details and the place were taken out too.");
    ctx.warn(format!("{count} Check the picture before you share it, because small, turned or covered faces can be missed."));
    Ok(Outcome::file(out.commit()?))
}

/// In pixels of the picture.
#[derive(Debug, Clone, Copy)]
struct Face {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    score: f32,
}

impl Face {
    /// How much two finds overlap, from 0 to 1.
    fn overlap(&self, other: &Self) -> f32 {
        let shared = |a: f32, a_size: f32, b: f32, b_size: f32| ((a + a_size).min(b + b_size) - a.max(b)).max(0.0);
        let both = shared(self.x, self.width, other.x, other.width) * shared(self.y, self.height, other.y, other.height);
        both / (self.width * self.height + other.width * other.height - both)
    }
}

fn find_faces(net: &mut Net, image: &DynamicImage) -> Result<Vec<Face>> {
    let image = on_white(image);
    let longest = image.width().max(image.height());
    let mut all = Vec::new();
    // The model sees faces from about 10 to 300 pixels, so it looks at several sizes of the picture.
    let mut sizes = [320, 960, 2400].map(|size: u32| size.min(longest)).to_vec();
    sizes.dedup();
    for size in sizes {
        let factor = size as f32 / longest as f32;
        let side = |v: u32| ((v as f32 * factor).round() as u32).max(1);
        let small = image.resize_exact(side(image.width()), side(image.height()), Resample::Triangle).into_rgb8();
        for face in detect(net, &small)? {
            let [x, y, width, height] = [face.x, face.y, face.width, face.height].map(|v| v / factor);
            all.push(Face { x, y, width, height, score: face.score });
        }
    }
    all.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut faces: Vec<Face> = Vec::new();
    for face in all {
        if faces.iter().all(|other| face.overlap(other) < 0.3) {
            faces.push(face);
        }
    }
    Ok(faces)
}

fn detect(net: &mut Net, image: &RgbImage) -> Result<Vec<Face>> {
    let (width, height) = (image.width().next_multiple_of(32), image.height().next_multiple_of(32));
    let mut canvas = RgbImage::new(width, height);
    imageops::replace(&mut canvas, image, 0, 0);
    let outputs = net.run(planes(&canvas, [2, 1, 0], |_, v| v), width, height)?;
    let mut faces = Vec::new();
    // The model divides the picture into squares of three sizes and describes a possible face for each.
    for step in [8, 16, 32] {
        let columns = (width / step) as usize;
        let squares = columns * (height / step) as usize;
        let values = |name: &str, each: usize| output(&outputs, &format!("{name}_{step}"), squares * each);
        let (class, object, boxes) = (values("cls", 1)?, values("obj", 1)?, values("bbox", 4)?);
        for i in 0..squares {
            let score = (class[i].clamp(0.0, 1.0) * object[i].clamp(0.0, 1.0)).sqrt();
            let step = step as f32;
            let [x, y, w, h] = [0, 1, 2, 3].map(|n| boxes[i * 4 + n]);
            let (face_width, face_height) = (w.exp() * step, h.exp() * step);
            let x = ((i % columns) as f32 + x) * step - face_width / 2.0;
            let y = ((i / columns) as f32 + y) * step - face_height / 2.0;
            if score > 0.6 && [x, y, face_width, face_height].iter().all(|v| v.is_finite()) {
                faces.push(Face { x, y, width: face_width, height: face_height, score });
            }
        }
    }
    Ok(faces)
}

/// Hides an oval that covers the whole face. So little of it is kept that it can't be restored.
fn hide(image: &mut DynamicImage, face: &Face, style: &str) {
    const PIECES: f32 = 7.0;
    // An oval has to be √2 times as large as a rectangle to cover it.
    let (rx, ry) = (face.width * 0.75, face.height * 0.75);
    let (cx, cy) = (face.x + face.width / 2.0, face.y + face.height / 2.0);
    let (left, top) = ((cx - rx).max(0.0) as u32, (cy - ry).max(0.0) as u32);
    let right = ((cx + rx).max(0.0).ceil() as u32).min(image.width());
    let bottom = ((cy + ry).max(0.0).ceil() as u32).min(image.height());
    if left >= right || top >= bottom {
        return;
    }
    let (width, height) = (right - left, bottom - top);
    let piece = (rx.max(ry) * 2.0 / PIECES).max(1.0);
    let few = |size: u32| ((size as f32 / piece).round() as u32).max(1);
    let small = image.crop_imm(left, top, width, height).resize_exact(few(width), few(height), Resample::Triangle);
    let cover = match style {
        "black" => DynamicImage::ImageRgb8(RgbImage::new(width, height)),
        "pixelate" => small.resize_exact(width, height, Resample::Nearest),
        _ => small.resize_exact(width, height, Resample::CatmullRom),
    };
    for (x, y, color) in cover.pixels() {
        let (x, y) = (left + x, top + y);
        let inside = ((x as f32 + 0.5 - cx) / rx).powi(2) + ((y as f32 + 0.5 - cy) / ry).powi(2) <= 1.0;
        if inside {
            image.put_pixel(x, y, color);
        }
    }
}

fn enlarge(ctx: &Ctx) -> Result<Outcome> {
    let factor = if ctx.values.str("factor") == "4" { 4 } else { 2 };
    let mut net = Net::open(ctx, &ctx.engines.path("enlarge.onnx")?)?;
    edit(ctx, &format!("{factor}x"), |image| {
        let (width, height) = image.dimensions();
        if u64::from(width) * u64::from(height) * factor * factor > 200_000_000 {
            return Err(Error::new("The result would be larger than 200 megapixels. Choose 2 times, or a smaller picture."));
        }
        if same_format(ctx.input()) == "webp" && u64::from(width.max(height)) * factor > 16_383 {
            return Err(Error::new("The result would be too large for WebP. Convert the picture to PNG first."));
        }
        enlarge_picture(ctx, &mut net, image, factor as u32)
    })
}

fn enlarge_picture(ctx: &Ctx, net: &mut Net, image: &DynamicImage, factor: u32) -> Result<DynamicImage> {
    let (width, height) = (image.width() * factor, image.height() * factor);
    let source = if image.color().has_alpha() { fill_transparent(image) } else { image.to_rgb8() };
    let result = enlarge_tiles(ctx, net, &source, factor)?;
    if image.color().has_alpha() {
        let alpha = ImageBuffer::<Luma<u8>, _>::from_fn(image.width(), image.height(), |x, y| Luma([image.get_pixel(x, y).0[3]]));
        let alpha = imageops::resize(&alpha, width, height, Resample::CatmullRom);
        let result = RgbaImage::from_fn(width, height, |x, y| {
            let [r, g, b] = result.get_pixel(x, y).0;
            Rgba([r, g, b, alpha.get_pixel(x, y).0[0]])
        });
        return Ok(DynamicImage::ImageRgba8(result));
    }
    let result = DynamicImage::ImageRgb8(result);
    Ok(if image.color().has_color() { result } else { DynamicImage::ImageLuma8(result.into_luma8()) })
}

/// Gives invisible pixels the color of their visible neighbors. Otherwise edges would get a dark rim.
fn fill_transparent(image: &DynamicImage) -> RgbImage {
    let (width, height) = image.dimensions();
    let nearby = Nearby::new(&scale(image, width.min(1024), height.min(1024)).into_rgba8());
    RgbImage::from_fn(width, height, |x, y| {
        let Rgba([r, g, b, alpha]) = image.get_pixel(x, y);
        let color = if alpha == 0 { nearby.color((x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32) } else { None };
        Rgb(color.map_or([r, g, b], |color| color.map(|v| v as u8)))
    })
}

/// Works in tiles, so that even large photos need little memory. The model always makes everything
/// 4 times as large. For half of that, 4 pixels become 1.
fn enlarge_tiles(ctx: &Ctx, net: &mut Net, image: &RgbImage, factor: u32) -> Result<RgbImage> {
    const TILE: u32 = 256;
    // The model looks this far around each pixel. Without it, the edges of the tiles would show.
    const MARGIN: u32 = 24;
    const MODEL: u32 = 4;
    let (width, height) = image.dimensions();
    let mut result = RgbImage::new(width * factor, height * factor);
    let tiles: Vec<(u32, u32)> = (0..height).step_by(TILE as usize).flat_map(|y| (0..width).step_by(TILE as usize).map(move |x| (x, y))).collect();
    let block = MODEL / factor;
    for (done, &(x, y)) in tiles.iter().enumerate() {
        ctx.progress(0.95 * done as f64 / tiles.len() as f64);
        let (left, top) = (x.saturating_sub(MARGIN), y.saturating_sub(MARGIN));
        let (right, bottom) = ((x + TILE + MARGIN).min(width), (y + TILE + MARGIN).min(height));
        let tile = imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
        let outputs = net.run(planes(&tile, [0, 1, 2], |_, v| v / 255.0), tile.width(), tile.height())?;
        let (wide, high) = ((tile.width() * MODEL) as usize, (tile.height() * MODEL) as usize);
        let values = output(&outputs, "output", 3 * wide * high)?;
        for to_y in y * factor..(y + TILE).min(height) * factor {
            for to_x in x * factor..(x + TILE).min(width) * factor {
                let (from_x, from_y) = ((to_x - left * factor) * block, (to_y - top * factor) * block);
                let color = [0, 1, 2].map(|c| {
                    let rows = (from_y..from_y + block).map(|row| c * wide * high + row as usize * wide + from_x as usize);
                    let sum: f32 = rows.flat_map(|at| &values[at..at + block as usize]).sum();
                    (sum / (block * block) as f32 * 255.0).round() as u8
                });
                result.put_pixel(to_x, to_y, Rgb(color));
            }
        }
    }
    Ok(result)
}

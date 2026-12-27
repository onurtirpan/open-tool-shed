use std::ffi::OsString;

use krilla::Document;

use super::commit_if_smaller;
use super::image as pictures;
use crate::args;
use crate::ctx::Ctx;
use crate::tool::{Category, Field, Input, Outcome, Tool, choice, file, number, password, text, toggle};
use crate::{Error, Result, ocr};

mod boxes;
mod clean;
mod flat;
mod marks;
mod searchable;
mod sign;
mod typeface;
mod view;

const FILES: &[&str] = &["pdf"];
const PAGES_HELP: &str = "Like 1-3, 5, 8-. A dash at the end means up to the last page.";

const fn tool(id: &'static str, name: &'static str, about: &'static str, fields: &'static [Field], run: fn(&Ctx) -> Result<Outcome>) -> Tool {
    Tool { id, name, about, category: Category::Pdf, input: Input::EachFile { extensions: FILES }, fields, run }
}

const PLACES: &[(&str, &str)] = &[
    ("bottom-center", "Bottom center"),
    ("bottom-right", "Bottom right"),
    ("bottom-left", "Bottom left"),
    ("top-center", "Top center"),
    ("top-right", "Top right"),
    ("top-left", "Top left"),
];

pub const TOOLS: &[Tool] = &[
    Tool {
        id: "merge-pdfs",
        name: "Merge PDFs",
        about: "Join PDFs into one, in the order you choose.",
        category: Category::Pdf,
        input: Input::AllFiles { extensions: FILES, min: 2 },
        fields: &[],
        run: merge,
    },
    tool(
        "split-pdf",
        "Split PDF",
        "Break a PDF into several files.",
        &[
            choice("mode", "Split", "every", &[("every", "Every few pages"), ("ranges", "By page numbers")]),
            number("every", "Pages per file", 1.0, [1.0, 10_000.0, 1.0], "").when("mode", &["every"]),
            text("ranges", "Pages", "", "1-3, 4-10, 11-").help("Each part between commas becomes one file.").required().when("mode", &["ranges"]),
        ],
        split,
    ),
    tool(
        "compress-pdf",
        "Compress PDF",
        "Make a PDF smaller.",
        &[choice(
            "level",
            "Goal",
            "75",
            &[("75", "Good quality"), ("50", "Smaller pictures, lower quality"), ("scan", "Smallest: turn pages into pictures")],
        )
        .help("Turning pages into pictures suits scans. Text can't be selected or searched afterwards.")],
        compress,
    ),
    tool(
        "rotate-pdf",
        "Rotate PDF",
        "Turn all or some pages.",
        &[
            choice("turn", "Turn", "+90", &[("+90", "Quarter turn right"), ("-90", "Quarter turn left"), ("+180", "Upside down")]),
            text("pages", "Pages", "", "All pages").help(PAGES_HELP),
        ],
        rotate,
    ),
    tool(
        "remove-pdf-pages",
        "Remove pages",
        "Take pages out of a PDF.",
        &[text("pages", "Pages to remove", "", "2, 5-7").help(PAGES_HELP).required()],
        remove_pages,
    ),
    tool(
        "organize-pdf",
        "Organize pages",
        "Put pages in a new order, repeat them, or take out only the ones you need.",
        &[text("order", "New order", "", "3, 1, 2, 5-8, 8-5")
            .help("Write the pages in the order you want. 8-5 goes backwards, 9- means up to the last page. Pages you don't write are left out.")
            .required()],
        organize,
    ),
    tool(
        "crop-pdf",
        "Crop PDF",
        "Cut off the margins. The parts cut off are hidden, not deleted.",
        &[
            choice("mode", "Cut", "auto", &[("auto", "Empty margins, automatically"), ("sides", "The same amount every time")]),
            number("space", "Margin to keep", 5.0, [0.0, 100.0, 1.0], "mm").when("mode", &["auto"]),
            toggle("same", "Cut all pages the same", true).help("Off: every page is cut to its own content.").when("mode", &["auto"]),
            number("left", "Left", 10.0, [0.0, 2000.0, 1.0], "mm").when("mode", &["sides"]),
            number("right", "Right", 10.0, [0.0, 2000.0, 1.0], "mm").when("mode", &["sides"]),
            number("top", "Top", 10.0, [0.0, 2000.0, 1.0], "mm").when("mode", &["sides"]),
            number("bottom", "Bottom", 10.0, [0.0, 2000.0, 1.0], "mm").when("mode", &["sides"]),
        ],
        boxes::crop,
    ),
    tool(
        "pages-per-sheet",
        "Pages per sheet",
        "Put 2 or 4 pages on one sheet to save paper when printing.",
        &[choice("count", "Pages on a sheet", "2", &[("2", "2"), ("4", "4")]), choice("paper", "Paper", "a4", &[("a4", "A4"), ("letter", "Letter")])],
        flat::pages_per_sheet,
    ),
    tool(
        "searchable-pdf",
        "Searchable PDF",
        "Make the text of scanned pages searchable and copyable. The pages look exactly as before.",
        &[ocr::LANGUAGE],
        searchable::searchable,
    ),
    tool(
        "sign-pdf",
        "Sign PDF",
        "Put your signature on a page, as a picture or as your name in handwriting. This is a visible signature, not a digital certificate.",
        &[
            choice("kind", "Signature", "picture", &[("picture", "A picture of it"), ("name", "Your name, typed")]),
            file("picture", "Picture", &["png", "jpg", "jpeg"])
                .help("A photo or scan of your signature. Dark ink on white paper works best.")
                .when("kind", &["picture"])
                .required(),
            toggle("clear", "Make the paper transparent", true).when("kind", &["picture"]),
            text("name", "Name", "", "Ada Lovelace").when("kind", &["name"]).required(),
            choice(
                "font",
                "Handwriting",
                "segoesc.ttf",
                &[("segoesc.ttf", "Segoe Script"), ("Inkfree.ttf", "Ink Free"), ("segoepr.ttf", "Segoe Print")],
            )
            .when("kind", &["name"]),
            choice("ink", "Ink", "blue", &[("blue", "Blue"), ("black", "Black")]).when("kind", &["name"]),
            choice("page", "Page", "last", &[("last", "Last page"), ("first", "First page"), ("all", "All pages"), ("number", "Page number")]),
            number("number", "Page number", 1.0, [1.0, 100_000.0, 1.0], "").when("page", &["number"]),
            choice("place", "Place", "bottom-right", PLACES),
            number("width", "Width", 50.0, [10.0, 200.0, 1.0], "mm"),
            number("edge", "Distance from the edge", 20.0, [0.0, 200.0, 1.0], "mm"),
            choice(
                "date",
                "Today's date",
                "none",
                &[("none", "No date"), ("dmy", "Day.month.year"), ("mdy", "Month/day/year"), ("ymd", "Year-month-day")],
            ),
        ],
        sign::sign,
    ),
    tool(
        "flatten-pdf",
        "Flatten PDF",
        "Turn filled-in forms and notes into a fixed part of the pages, so nobody can change them by accident.",
        &[],
        flat::flatten,
    ),
    tool(
        "clean-pdf",
        "Clean PDF",
        "Remove hidden details: title, author, dates, photo locations, names in comments, scripts and attached files. The pages stay the same.",
        &[],
        clean::clean,
    ),
    tool(
        "protect-pdf",
        "Add password",
        "Lock a PDF so it only opens with a password.",
        &[password("password", "Password").help("Keep it safe. Nobody can open the file without it, and it can't be recovered.")],
        protect,
    ),
    tool(
        "unlock-pdf",
        "Remove password",
        "Save a copy that opens without a password. You need to know the current one.",
        &[password("password", "Current password")],
        unlock,
    ),
    tool(
        "watermark-pdf",
        "Watermark PDF",
        "Put text like “Draft” or your name on every page.",
        &[
            text("label", "Text", "DRAFT", "Draft").required(),
            choice("place", "Place", "diagonal", &[("diagonal", "Diagonal, large"), ("top", "Top"), ("bottom", "Bottom")]),
            choice("color", "Color", "gray", &[("gray", "Gray"), ("red", "Red"), ("blue", "Blue"), ("black", "Black")]),
            number("opacity", "Strength", 25.0, [5.0, 100.0, 5.0], "%"),
        ],
        marks::watermark,
    ),
    tool(
        "number-pdf-pages",
        "Page numbers",
        "Add page numbers to a PDF.",
        &[
            choice("place", "Place", "bottom-center", PLACES),
            choice("style", "Style", "n", &[("n", "1"), ("of", "1 / 10"), ("page", "Page 1"), ("page-of", "Page 1 of 10")]),
            number("start", "First number", 1.0, [0.0, 100_000.0, 1.0], ""),
            toggle("skip", "No number on the first page", false),
        ],
        marks::number_pages,
    ),
    Tool {
        id: "images-to-pdf",
        name: "Images to PDF",
        about: "Put pictures into one PDF, one per page, in the order you choose.",
        category: Category::Pdf,
        input: Input::AllFiles { extensions: pictures::FILES, min: 1 },
        fields: &[
            choice("page", "Page size", "fit", &[("fit", "Same as the picture"), ("a4", "A4"), ("letter", "Letter")]),
            number("margin", "Margin", 10.0, [0.0, 80.0, 1.0], "mm").when("page", &["a4", "letter"]),
        ],
        run: view::from_images,
    },
    tool(
        "pdf-to-images",
        "PDF to images",
        "Save every page as a picture.",
        &[
            choice("format", "Format", "jpg", &[("jpg", "JPG"), ("png", "PNG, lossless")]),
            choice("dpi", "Sharpness", "150", &[("96", "Screen, 96 dpi"), ("150", "Good, 150 dpi"), ("300", "Print, 300 dpi")]),
            text("pages", "Pages", "", "All pages").help(PAGES_HELP),
        ],
        view::to_images,
    ),
    tool("pdf-to-text", "Extract text", "Save the text of a PDF as a text file.", &[], view::to_text),
];

/// Runs qpdf from `ctx.input()` to a new file.
fn edit(ctx: &Ctx, label: &str, before: Vec<OsString>, after: Vec<OsString>) -> Result<Outcome> {
    let out = ctx.output(ctx.input(), label, "pdf")?;
    let mut args = before;
    args.extend(args![ctx.input()]);
    args.extend(after);
    args.push(out.path.clone().into());
    ctx.qpdf(&args, None)?;
    Ok(Outcome::file(out.commit()?))
}

fn merge(ctx: &Ctx) -> Result<Outcome> {
    let out = ctx.output(ctx.input(), "merged", "pdf")?;
    // Starting from the first file instead of an empty one keeps its bookmarks and links.
    let mut args = args![ctx.input(), "--decrypt", "--pages", "."];
    args.extend(ctx.inputs[1..].iter().map(Into::into));
    args.extend(args!["--", &out.path]);
    ctx.qpdf(&args, None)?;
    Ok(Outcome::file(out.commit()?).with_note("Bookmarks and inner links of the first file are kept. Those of the other files may be lost."))
}

fn split(ctx: &Ctx) -> Result<Outcome> {
    let count = page_count(ctx)?;
    let folder = ctx.output_folder(ctx.input(), "split")?;
    // qpdf can't work in a folder with a very long path, so the parts are made elsewhere and moved.
    let parts_folder = ctx.scratch()?;
    if ctx.values.str("mode") == "every" {
        let every = ctx.values.int("every");
        ctx.qpdf(&args![&format!("--split-pages={every}"), ctx.input(), "page.pdf"], Some(&parts_folder.path))?;
    } else {
        let parts: Vec<&str> = ctx.values.str("ranges").split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
        for (i, part) in parts.iter().enumerate() {
            let pages = to_qpdf(&parse_pages(part, count)?);
            let name = format!("part {:02}, pages {pages}.pdf", i + 1);
            ctx.qpdf(&args![ctx.input(), "--pages", ".", &pages, "--", &name], Some(&parts_folder.path))?;
            ctx.progress((i + 1) as f64 / parts.len() as f64);
        }
    }
    let mut files = 0;
    for part in std::fs::read_dir(&parts_folder.path)? {
        let part = part?;
        std::fs::copy(part.path(), folder.path.join(part.file_name()))?;
        files += 1;
    }
    Ok(Outcome::file(folder.commit()?).with_note(format!("{files} files")))
}

fn compress(ctx: &Ctx) -> Result<Outcome> {
    let level = ctx.values.str("level");
    let scan = level == "scan";
    let out = ctx.output(ctx.input(), "compressed", "pdf")?;
    let quality = format!("--jpeg-quality={}", if scan { "50" } else { level });
    let options =
        args!["--object-streams=generate", "--recompress-flate", "--compression-level=9", "--optimize-images", &quality, ctx.input(), &out.path];
    ctx.qpdf(&options, None)?;
    if !scan {
        return commit_if_smaller(out, ctx.input());
    }
    let pictures = ctx.output(ctx.input(), "compressed", "pdf")?;
    let mut document = Document::new();
    view::render(ctx, None, 150.0, |_, size, picture| view::add_picture(ctx, &mut document, &picture, None, size, 0.0, 50))?;
    view::write(document, &pictures)?;
    // Pages of plain text are often smaller as they were.
    commit_if_smaller(if pictures.size() < out.size() { pictures } else { out }, ctx.input())
}

fn rotate(ctx: &Ctx) -> Result<Outcome> {
    let pages = parse_pages(ctx.values.str("pages"), page_count(ctx)?)?;
    edit(ctx, "rotated", args![], args![&format!("--rotate={}:{}", ctx.values.str("turn"), to_qpdf(&pages))])
}

fn remove_pages(ctx: &Ctx) -> Result<Outcome> {
    let count = page_count(ctx)?;
    let remove = parse_pages(ctx.values.str("pages"), count)?;
    let keep: Vec<usize> = (1..=count).filter(|page| !remove.contains(page)).collect();
    if keep.is_empty() {
        return Err(Error::new("That would remove every page."));
    }
    edit(ctx, "pages removed", args![], args!["--pages", ".", &to_qpdf(&keep), "--"])
}

fn organize(ctx: &Ctx) -> Result<Outcome> {
    let count = page_count(ctx)?;
    let order: Vec<usize> = parse_order(ctx.values.str("order"), count)?
        .into_iter()
        .flat_map(|(from, to)| if from <= to { (from..=to).collect::<Vec<_>>() } else { (to..=from).rev().collect() })
        .collect();
    let left_out: Vec<usize> = (1..=count).filter(|page| !order.contains(page)).collect();
    if !left_out.is_empty() {
        ctx.note(format!("Pages left out: {}.", to_qpdf(&left_out).replace(',', ", ")));
    }
    edit(ctx, "organized", args![], args!["--pages", ".", &to_qpdf(&order), "--"])
}

fn protect(ctx: &Ctx) -> Result<Outcome> {
    let password = ctx.values.raw("password");
    if password.len() > 127 {
        return Err(Error::new("PDF passwords can't be longer than 127 letters."));
    }
    edit(
        ctx,
        "protected",
        args![],
        args!["--encrypt", &format!("--user-password={password}"), &format!("--owner-password={password}"), "--bits=256", "--"],
    )
}

fn unlock(ctx: &Ctx) -> Result<Outcome> {
    let password = format!("--password={}", ctx.values.raw("password"));
    edit(ctx, "unlocked", args![&password, "--decrypt"], args![])
        .map_err(|e| if e.detail.contains("invalid password") { Error::new("That password is not right for this PDF.").detail(e.detail) } else { e })
}

fn page_count(ctx: &Ctx) -> Result<usize> {
    view::with_pdf(ctx, |pdf| Ok(pdf.pages().len() as usize))
}

/// "1-3, 5, 8-" to page numbers in ascending order. Empty means all pages.
fn parse_pages(text: &str, count: usize) -> Result<Vec<usize>> {
    if text.trim().is_empty() {
        return Ok((1..=count).collect());
    }
    let mut wanted = vec![false; count + 1];
    for (from, to) in parse_order(text, count)? {
        if from > to {
            return Err(Error::new(format!("“{from}-{to}” is the wrong way round. Write {to}-{from}.")));
        }
        wanted[from..=to].fill(true);
    }
    Ok((1..=count).filter(|page| wanted[*page]).collect())
}

/// "3, 8-5, 9-" to the first and last page of each part, in the order written.
fn parse_order(text: &str, count: usize) -> Result<Vec<(usize, usize)>> {
    let mut parts = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (from, to) = match part.split_once('-') {
            Some((from, "")) => (from.trim(), None),
            Some((from, to)) => (from.trim(), Some(to.trim())),
            None => (part, Some(part)),
        };
        let page = |text: &str| text.parse::<usize>().map_err(|_| Error::new(format!("“{part}” isn't a page range. Write pages like 1-3, 5, 8-.")));
        let (from, to) = (page(from)?, to.map_or(Ok(count), page)?);
        if from == 0 || to == 0 || from.max(to) > count {
            return Err(Error::new(format!("“{part}” doesn't fit. This PDF has {count} pages.")));
        }
        parts.push((from, to));
    }
    if parts.is_empty() { Err(Error::new("Write at least one page number.")) } else { Ok(parts) }
}

/// Page numbers back to short ranges, so even huge PDFs give short commands.
fn to_qpdf(pages: &[usize]) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for &page in pages {
        match ranges.last_mut() {
            Some((_, to)) if *to + 1 == page => *to = page,
            _ => ranges.push((page, page)),
        }
    }
    ranges.iter().map(|(from, to)| if from == to { from.to_string() } else { format!("{from}-{to}") }).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_page_ranges() {
        assert_eq!(parse_pages("", 3).unwrap(), [1, 2, 3]);
        assert_eq!(parse_pages("5, 1-2,4-", 6).unwrap(), [1, 2, 4, 5, 6]);
        for bad in ["0", "7", "3-2", "a", "-", "1-9", ","] {
            assert!(parse_pages(bad, 6).is_err(), "{bad}");
        }
        assert_eq!(parse_order("3, 8-5, 9-, 3", 10).unwrap(), [(3, 3), (8, 5), (9, 10), (3, 3)]);
        assert!(parse_order("2-0", 6).is_err() && parse_order("", 6).is_err());
        assert_eq!(to_qpdf(&[1, 2, 4, 5, 6, 9]), "1-2,4-6,9");
    }
}

---
name: open-tool-shed
description: Work on local video, audio, image and PDF files on this Windows PC with the ots command. Use it to compress, convert, trim, resize, crop, rotate, stabilize, split or merge media, add subtitles, music or watermarks, transcribe speech, make GIFs, clean up sound, cut silence, open HEIC photos, remove backgrounds, blur faces, enlarge pictures, strip metadata, read text in images, merge, split, sign, lock, unlock, reorder, watermark or number PDFs, make scans searchable, download a video from a link, or make QR codes, passwords and checksums.
---

<!-- Installed by Open Tool Shed. It is replaced when the app is updated and removed with it. -->

# Open Tool Shed

{COUNT} file tools in one command. Everything runs on this PC. Call it by its full path:

```
"{OTS}"
```

In PowerShell put `&` in front. Below it is written as `ots`.

## How to use it

1. Find the tool: `ots tools compress` (no word lists all of them)
2. See its options: `ots help compress-video` (`ots help` explains everything else)
3. Run it: `ots compress-video "C:/Videos/trip.mp4" --quality 28 --json`

`--json` gives one entry per result with `ok`, `files`, `text`, `note`, `warning` or `error`. The exit code is 0 when everything worked, 1 when something failed and 2 for wrong usage.

## Good to know

- Originals are never changed. Results are saved next to them under a new name. Use the paths in `files`; don't guess names. `--out <folder>` saves them elsewhere.
- Several files and `*.jpg` work. Tools that merge keep the order you give.
- Options that aren't given have sensible defaults, so start with few.
- When quoting is a problem, or for passwords, send the request as JSON to `ots run`. `ots help run` shows the form.
- Text and links are passed as they are: `ots qr-code "https://example.com"`. Use `-` to read long text from the input.
- Always tell the user about a `warning`. It means the original is damaged or the result needs checking.
- A `note` without `files` means nothing had to be saved, for example because the file was already small enough.
- Long videos can take minutes. Run them in the background or allow enough time.
- Only download videos the user has the right to.

## Examples

```
ots compress-video big.mp4 --mode size --megabytes 10
ots trim-video talk.mp4 --start 1:30 --end 4:00
ots convert-images *.heic --format jpg
ots merge-pdfs a.pdf b.pdf --out C:/Users/me/Desktop
ots text-from-images receipt.png --language en
ots transcribe interview.mp3 --format srt
ots remove-background portrait.jpg
ots searchable-pdf scan.pdf
ots download-video "https://example.com/video" --quality 720
```

# Open Tool Shed

79 file tools for Windows in one app: video, audio, images, PDF, downloads and developer helpers. Everything runs on your PC. No account, no ads, no tracking, no price.

**[Download](https://github.com/onurtirpan/open-tool-shed/releases/latest)** · Donate with **[GitHub Sponsors](https://github.com/sponsors/onurtirpan)** or **[PayPal](https://www.paypal.com/donate/?business=XXXUA36CFZEHJ&no_recurring=0&currency_code=USD)** if it saves you time. Every tool stays free either way.

## Pick your own view

Switch at the top right. The app remembers your choice.

| Start: begin with a file | Goals: begin with what you want to do | Wall: every tool at a glance |
|---|---|---|
| ![Start](docs/start.png) | ![Goals](docs/goals.png) | ![Wall](docs/wall.png) |

The search understands what you mean: "youtube" finds the video downloader, "make a photo smaller" finds Compress images, and typos are fine. You can also paste a link into it.

## Your language

English, 中文, हिन्दी, Español, العربية, Français, Português, Русский, Deutsch, 日本語 and Türkçe. Switch with the button next to Settings (from the version after 0.1.1 on). The search knows your language too. The translations were made with AI, so tell us if something sounds wrong.

## The tools

| | |
|---|---|
| **Video** | compress (also with the graphics card, or to fit a size), convert, trim, split, resize, crop, merge, rotate, mute, reverse, change speed, stabilize, add subtitles, add music, watermark, cut silence, GIF, contact sheet, extract audio, extract frames, media info |
| **Audio** | transcribe, convert, trim, merge, clean up, normalize, change volume, change speed, cut silence |
| **Images** | compress, convert (also iPhone HEIC), resize, enlarge, crop, rotate, remove background, blur faces, watermark, combine, frame a screenshot, make an icon, remove metadata, picture info, main colors, images to GIF, text from images |
| **PDF** | merge, split, compress, organize, rotate, crop, remove pages, sign, make scans searchable, flatten forms, clean hidden details, pages per sheet, add and remove password, watermark, page numbers, images to PDF, PDF to images, extract text |
| **Download** | save a video from a link |
| **Developer** | QR code, JSON, CSV and JSON, Base64, checksums, UUIDs, passwords, compare texts, timestamps, JWT, text tools, URL encoding |

Transcribing, removing backgrounds, blurring faces and enlarging use AI models that run on your own PC. Nothing is uploaded and there is no account. Large models are downloaded once, when you first use the tool, and the app says how big they are.

## Install

Download the installer from https://github.com/onurtirpan/open-tool-shed/releases and open it. It needs no administrator rights and brings everything it needs.

| Your PC | Installer |
|---|---|
| Windows 10 or 11, 64-bit | `x64`, tested on every release before it is published. On Windows 10 itself, only an earlier version with 48 tools was tested so far |
| Windows 11 on ARM | `arm64`, tested on every release before it is published |
| 32-bit Windows, Windows 8 and older | not supported |

Windows may say "Windows protected your PC", because the installer is not signed yet. Compare its checksum with `SHA256SUMS.txt` on the releases page, then click **More info** and **Run anyway**.

## From the terminal and AI assistants

The same tools work as a command. Turn it on in Settings under "AI assistants and terminal", then open a new terminal:

```
ots /help
ots tools pdf
ots compress-video /help
ots compress-video trip.mp4 --mode size --megabytes 10
```

Scripts and other programs can add `--json`, or send whole requests as JSON to `ots run`.

**In Windows Explorer** you can right-click files and choose Open Tool Shed. Turn it on at the first start or in Settings.

**Claude Code and Codex** can use the tools too. At the first start the app asks whether you want that, and for which of them. Nothing is set up unless you tick it. You can change it later in Settings or with `ots agents`:

| Choice | What it does |
|---|---|
| Skill | One file that teaches the assistant the `ots` command. Enough for most people. |
| MCP server | Gives the assistant the tools directly. |

**Any other AI assistant** can add the tools to itself: press "Copy instructions" in Settings, or run `ots agents instructions`, and paste the text into it.

Uninstalling the app takes the skill and the MCP server out of Claude Code and Codex again.

## What you can rely on

- **Originals are never changed or replaced.** Results get their own name. If that name is taken, a number is added.
- **No half-finished files.** A result only gets its real name when it is complete. Cancelling, crashes and power cuts leave nothing behind.
- **One bad file can't take the app down.** Every job runs in its own process.
- **It stays offline**, except when you download a video, update the downloader or first use a tool that says it needs an AI model. Your files are never sent anywhere.
- **You can check it.** Each bundled program is pinned by checksum in `engines.lock.json`, and Settings shows whether the installed files are intact.

Still, keep backups. The software comes without any warranty.

## License

[Open Tool Shed License 1.0](LICENSE.md). In short:

- Use it for free, privately and at work.
- Don't sell it.
- If you improve it, publish your improvement under the same license.
- It comes as is. Nobody is liable.

The source code is open to everyone. Because selling is not allowed, this is not an "open source" license as the Open Source Initiative defines the term; the exact word is *source-available*.

The programs and libraries inside keep their own licenses, listed in [THIRD-PARTY.md](licenses/THIRD-PARTY.md). [SOURCE-CODE.md](licenses/SOURCE-CODE.md) says where to get their source code.

## Support the project

Open Tool Shed is free and has no ads. If you want to give something back, you can do it once or monthly, with any amount:

- GitHub Sponsors: https://github.com/sponsors/onurtirpan
- PayPal, without a GitHub account: https://www.paypal.com/donate/?business=XXXUA36CFZEHJ&no_recurring=0&currency_code=USD

Donations are voluntary. They never unlock a tool or an update.

## Build it yourself

You need [Rust](https://rustup.rs), [Node.js](https://nodejs.org) 22 or newer, [pnpm](https://pnpm.io) and the Visual Studio Build Tools with "Desktop development with C++".

```
pnpm install
pnpm engines      # downloads FFmpeg and the others, checks their checksums
pnpm dev          # runs the app
pnpm check        # types, formatting, lints and all tests
pnpm installer    # makes the installer in target/release/bundle/nsis
```

[CONTRIBUTING.md](CONTRIBUTING.md) explains how the code is organized and how to add a tool.

# Source code

**Open Tool Shed** itself: https://github.com/onurtirpan/open-tool-shed. Every release has a tag with the same version number.

**The programs it is delivered with** are unmodified builds. `engines.lock.json` lists the exact download and checksum of each one. Their complete source code is free to download, without registering, at these places:

| Program | Source code | How the build was made |
|---|---|---|
| FFmpeg n9.1-7-gb19b76de55 | https://github.com/FFmpeg/FFmpeg/tree/b19b76de55 | https://github.com/FFmpeg-Builds/FFmpeg-Builds/tree/autobuild-2026-11-30-12-45 |
| yt-dlp 2026.12.12 | https://github.com/yt-dlp/yt-dlp/tree/2026.12.12 | same repository |
| qpdf 12.4.4 | https://github.com/qpdf/qpdf/tree/v12.4.4 | same repository |
| QuickJS-ng 0.19.0 | https://github.com/quickjs-ng/quickjs/tree/v0.19.0 | same repository |
| PDFium 8230 | https://pdfium.googlesource.com/pdfium/+/refs/heads/chromium/8230 | https://github.com/bblanchon/pdfium-binaries/tree/chromium/8230 |

FFmpeg contains many libraries, such as x264 and x265. The build recipe above names the repository and the exact commit of each. They are also listed one by one in THIRD-PARTY.md.

Every release page of Open Tool Shed also offers archives of the source code of the components under the GPL, LGPL and MPL.

FFmpeg and yt-dlp are licensed under the GNU General Public License, version 3 or later. It gives you the right to get, change and share their source code. You can replace `ffmpeg.exe`, `ffprobe.exe`, the `av*.dll` and `sw*.dll` files and `yt-dlp.exe` in the `engines` folder with your own builds.

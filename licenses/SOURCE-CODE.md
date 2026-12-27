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
| whisper.cpp 1.9.6 | https://github.com/ggml-org/whisper.cpp/tree/b5907 | same repository |
| Microsoft OpenMP runtime 14.52 | not public, part of Visual C++ | https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist |
| Silero VAD 6.2.0 (model) | https://github.com/snakers4/silero-vad | https://huggingface.co/ggml-org/whisper-vad/tree/9ffd54a1e1ee413ddf265af9913beaf518d1639b |
| ONNX Runtime 1.28.3 | https://github.com/microsoft/onnxruntime/tree/v1.28.3 | same repository |
| YuNet 2026may (model) | https://github.com/ShiqiYu/libfacedetection.train | https://github.com/opencv/opencv_zoo/tree/48b10fa505aeb51fbd127fc60a5c660040e823b7/models/face_detection_yunet |
| Real-ESRGAN general-x4v3 (model) | https://github.com/xinntao/Real-ESRGAN/tree/v0.2.5.0 | https://huggingface.co/vlad-grig/realesr-general-x4v3-onnx/tree/0e95d93e454cf6b5de9bdf5a1c9e7ec340d38231 |

These AI models are not in the installer. The app downloads them when a tool needs them for the first time, and `crates/core/src/tools/` holds their links and checksums:

| Model | Source code | How the file was made |
|---|---|---|
| Whisper base, small and large-v3-turbo | https://github.com/openai/whisper | https://huggingface.co/ggerganov/whisper.cpp/tree/5359861c739e955e79d9a303bcbc70fb988958b1 |
| BiRefNet lite | https://github.com/ZhengPeng7/BiRefNet | https://huggingface.co/ipsilondev/birefnet-lite-onnx/tree/e6406f47d3833a4c613b754a7ed7ede358860ab0 |

FFmpeg contains many libraries, such as x264 and x265. The build recipe above names the repository and the exact commit of each. They are also listed one by one in THIRD-PARTY.md.

Every release page of Open Tool Shed also offers archives of the source code of the components under the GPL, LGPL and MPL.

FFmpeg and yt-dlp are licensed under the GNU General Public License, version 3 or later. It gives you the right to get, change and share their source code. You can replace `ffmpeg.exe`, `ffprobe.exe`, the `av*.dll` and `sw*.dll` files and `yt-dlp.exe` in the `engines` folder with your own builds.

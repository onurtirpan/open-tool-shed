import {
  AudioLines, AudioWaveform, Binary, Braces, Captions, Combine, Crop, Download, FastForward, FileAudio, FileImage, FileLock, FileMinus,
  FileOutput, FileText, Film, FlipHorizontal2, Gauge, Hash, ImageDown, Images, Info, Fingerprint, Link, ListOrdered, LockOpen, MapPinOff,
  Maximize2, Merge, Music, QrCode, RefreshCw, Rewind, RotateCw, Scissors, ScanText, Shrink, SplitSquareHorizontal, Stamp, Volume2, VolumeX,
  AppWindow, BadgeCheck, CalendarClock, CaseSensitive, Clapperboard, Columns2, Diff, Eraser, FileSearch, FileStack, Frame, Grid3x3, HatGlasses, IdCard,
  KeyRound, Mic, MicOff, Music4, Palette, Signature, SquareStack, Subtitles, Table2,
  Vibrate, ZoomIn, Wrench, type LucideIcon,
} from "lucide-react";
import type { Category, Tool } from "./api";

/** Optional. A tool without an entry gets the icon of its category. */
const TOOLS: Record<string, LucideIcon> = {
  "compress-video": Shrink, "convert-video": RefreshCw, "trim-video": Scissors, "resize-video": Maximize2, "crop-video": Crop,
  "merge-videos": Merge, "rotate-video": RotateCw, "mute-video": VolumeX, "reverse-video": Rewind, "change-video-speed": FastForward,
  "video-to-gif": Film, "extract-audio": FileAudio, "extract-frames": Images, "media-info": Info,
  "add-subtitles": Subtitles, "add-music": Music4, "watermark-video": Stamp, "stabilize-video": Vibrate, "contact-sheet": Grid3x3,
  "split-video": Clapperboard, "cut-silence": MicOff, "cut-silence-video": MicOff, transcribe: Mic,
  "convert-audio": RefreshCw, "trim-audio": Scissors, "merge-audio": Merge, "clean-up-audio": AudioLines, "normalize-volume": AudioWaveform,
  "change-volume": Volume2, "change-audio-speed": Gauge,
  "compress-images": Shrink, "convert-images": RefreshCw, "resize-images": Maximize2, "crop-images": Crop, "rotate-images": FlipHorizontal2,
  "remove-metadata": MapPinOff, "images-to-gif": Film, "text-from-images": ScanText,
  "watermark-images": Stamp, "combine-images": Columns2, "make-icon": AppWindow, "picture-colors": Palette, "frame-screenshot": Frame,
  "pictures-info": Info, "remove-background": Eraser, "blur-faces": HatGlasses, "enlarge-images": ZoomIn,
  "merge-pdfs": Combine, "split-pdf": SplitSquareHorizontal, "compress-pdf": Shrink, "rotate-pdf": RotateCw, "remove-pdf-pages": FileMinus,
  "protect-pdf": FileLock, "unlock-pdf": LockOpen, "watermark-pdf": Stamp, "number-pdf-pages": ListOrdered, "images-to-pdf": FileImage,
  "pdf-to-images": FileOutput, "pdf-to-text": Captions,
  "searchable-pdf": FileSearch, "sign-pdf": Signature, "organize-pdf": FileStack, "crop-pdf": Crop, "flatten-pdf": BadgeCheck,
  "clean-pdf": Eraser, "pages-per-sheet": SquareStack,
  "password-generator": KeyRound, "csv-json": Table2, "compare-text": Diff, timestamp: CalendarClock, "jwt-decoder": IdCard, "text-tools": CaseSensitive,
  "qr-code": QrCode, "json-formatter": Braces, base64: Binary, "hash-files": Hash, uuid: Fingerprint, "url-encode": Link,
};

const CATEGORIES: Record<Category, LucideIcon> = {
  video: Film, audio: Music, images: ImageDown, pdf: FileText, download: Download, developer: Wrench,
};

export function ToolIcon({ tool, size }: { tool: Tool; size: number }) {
  const Icon = TOOLS[tool.id] ?? CATEGORIES[tool.category];
  return <Icon size={size} strokeWidth={1.75} aria-hidden />;
}

import type { Tool } from "./api";
import { mark } from "./language";
import { read, write } from "./memory";

/** What people want to do. Each line finishes the sentence "I want to". Other languages may word both differently. */
const GOALS: [string, string[]][] = [
  [mark("make it smaller"), ["compress-video", "compress-images", "compress-pdf", "resize-video", "resize-images"]],
  [mark("change the file type"), ["convert-video", "convert-images", "convert-audio", "video-to-gif", "images-to-gif", "images-to-pdf", "pdf-to-images", "make-icon", "csv-json"]],
  [mark("cut, crop or split"), ["trim-video", "trim-audio", "crop-video", "crop-images", "crop-pdf", "split-video", "split-pdf", "cut-silence-video", "cut-silence", "remove-pdf-pages", "remove-background"]],
  [mark("join or rearrange"), ["merge-videos", "merge-audio", "merge-pdfs", "combine-images", "organize-pdf", "pages-per-sheet", "rotate-video", "rotate-images", "rotate-pdf"]],
  [mark("add something to it"), ["add-subtitles", "add-music", "watermark-video", "watermark-images", "watermark-pdf", "sign-pdf", "number-pdf-pages", "frame-screenshot"]],
  [mark("improve picture or sound"), ["stabilize-video", "enlarge-images", "clean-up-audio", "normalize-volume", "change-volume", "mute-video", "change-video-speed", "change-audio-speed", "reverse-video"]],
  [mark("get text, sound or pictures out"), ["transcribe", "text-from-images", "pdf-to-text", "searchable-pdf", "extract-audio", "extract-frames", "contact-sheet"]],
  [mark("protect or hide something"), ["protect-pdf", "unlock-pdf", "blur-faces", "remove-metadata", "clean-pdf", "flatten-pdf"]],
  [mark("look inside or compare"), ["media-info", "pictures-info", "picture-colors", "hash-files", "compare-text", "jwt-decoder"]],
  [mark("download or create something"), ["download-video", "qr-code", "password-generator", "uuid"]],
  [mark("work with text and code"), ["text-tools", "json-formatter", "base64", "url-encode", "timestamp"]],
];

export type Goal = { name: string; tools: Tool[] };

/** Only goals that these tools can reach. A tool without a goal still shows up, under the last one. */
export function byGoal(tools: Tool[]): Goal[] {
  const pick = (ids: string[]) => ids.flatMap((id) => tools.find((tool) => tool.id === id) ?? []);
  const rest = tools.filter((tool) => !GOALS.some(([, ids]) => ids.includes(tool.id)));
  return [...GOALS.map(([name, ids]) => ({ name, tools: pick(ids) })), { name: mark("do something else"), tools: rest }].filter((goal) => goal.tools.length > 0);
}

/** On the start screen until there are tools you have used. */
const STARTERS = ["compress-video", "download-video", "convert-images", "merge-pdfs", "remove-background", "transcribe"];

export const LOOKS = ["start", "goals", "wall"] as const;
export type Look = (typeof LOOKS)[number];
export const savedLook = (): Look => LOOKS.find((look) => look === read("look")) ?? "start";
export const saveLook = (look: Look) => write("look", look);

const used = () => read("used").split(" ").filter(Boolean);
export const saveUsed = (id: string) => write("used", [id, ...used().filter((old) => old !== id)].slice(0, 6).join(" "));
export const quickPicks = (tools: Tool[]): Tool[] =>
  [...new Set([...used(), ...STARTERS])].flatMap((id) => tools.find((tool) => tool.id === id) ?? []).slice(0, 6);

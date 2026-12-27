// The English text is the key of its translation. Texts without one stay English.
// scripts/languages.mjs checks that nothing is missing.
import type { Tool } from "./api";
import { read, write } from "./memory";

export const LANGUAGES = [
  ["en", "English"],
  ["zh", "中文"],
  ["hi", "हिन्दी"],
  ["es", "Español"],
  ["ar", "العربية"],
  ["fr", "Français"],
  ["pt", "Português"],
  ["ru", "Русский"],
  ["de", "Deutsch"],
  ["ja", "日本語"],
  ["tr", "Türkçe"],
] as const;
export type Language = (typeof LANGUAGES)[number][0];

type Dictionary = { texts: Record<string, string>; words: Record<string, string> };
const files = import.meta.glob<Dictionary>("./lang/*.json", { import: "default" });

let current: Dictionary = { texts: {}, words: {} };
/** Messages with parts that change, such as "Needs {1} GB of memory.", the most exact ones first. */
let patterns: { shape: RegExp; names: string[]; oneSentence: boolean; translated: string }[] = [];

export const savedLanguage = (): Language => LANGUAGES.find(([code]) => code === read("language"))?.[0] ?? "en";

export async function loadLanguage(code: Language) {
  current = (await files[`./lang/${code}.json`]?.()) ?? { texts: {}, words: {} };
  const fixed = (text: string) => text.replace(/\{\w+\}/g, "");
  patterns = Object.entries(current.texts)
    .filter(([text]) => /\{\w+\}/.test(text) && /\p{L}{2}/u.test(fixed(text)))
    .sort(([a], [b]) => fixed(b).length - fixed(a).length)
    .map(([text, translated]) => ({
      shape: new RegExp(`^${text.split(/\{\w+\}/).map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("([^]+?)")}$`),
      names: [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]!),
      oneSentence: !/[.?] /.test(text),
      translated,
    }));
  document.documentElement.lang = code;
  document.documentElement.dir = code === "ar" ? "rtl" : "ltr";
  write("language", code);
}

const fill = (text: string, parts: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (hole, name: string) => String(parts[name] ?? hole));

/** Only marks a text for the script. It is translated later, when it is shown. */
export const mark = (text: string) => text;

/** The translation of exactly this text, or null. */
function whole(text: string, parts: Record<string, string | number> = {}): string | null {
  const exact = current.texts[text];
  if (exact) return fill(exact, parts);
  for (const { shape, names, oneSentence, translated } of patterns) {
    const found = shape.exec(text)?.slice(1);
    // A part of one sentence can't be several sentences. Those are two messages.
    if (!found || (oneSentence && found.some((part) => /[.?] /.test(part)))) continue;
    // A part can be a text of its own, like the name of a field.
    return fill(translated, Object.fromEntries(names.map((name, i) => [name, t(found[i]!)])));
  }
  return null;
}

/** Translates a text of the interface or a finished message from the Rust side. */
export function t(text: string, parts: Record<string, string | number> = {}): string {
  const done = whole(text, parts);
  if (done !== null) return done;
  // Several notes arrive as one text. The longest known beginning is one of them.
  const sentences = text.split(/(?<=[.?]) (?=\S)/);
  for (let n = sentences.length - 1; n > 0; n--) {
    const start = whole(sentences.slice(0, n).join(" "));
    if (start !== null) return `${start} ${t(sentences.slice(n).join(" "))}`;
  }
  return fill(text, parts);
}

/** For the search: "sikistir" finds "sıkıştır", and Chinese and Japanese work without spaces. */
export const simplify = (text: string) =>
  text
    .toLowerCase()
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .normalize("NFC")
    .replace(/ı/g, "i")
    .replace(/[\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}]/gu, " $& ");

/** What the tools are called in this language: name, description and likely words. */
export const localNames = (tools: Tool[]): Record<string, string[]> =>
  Object.fromEntries(tools.filter((tool) => current.words[tool.id]).map((tool) => [tool.id, [t(tool.name), t(tool.about), current.words[tool.id]!].map(simplify)]));

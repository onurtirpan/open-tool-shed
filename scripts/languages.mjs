// Checks that every text of the app is translated in every file of ui/src/lang.
// usage: languages.mjs            what is missing or wrong, ends with an error if anything is
//        languages.mjs --texts    every English text as JSON, to translate a new language from
// The English text itself is the key. Texts from the Rust side need no extra work there: this
// script finds them in the source code, with {1}, {2} for the parts that change.
import { execFileSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const read = (path) => readFileSync(join(root, path), "utf8");
const filesIn = (dir, end) => readdirSync(join(root, dir), { recursive: true }).filter((file) => file.endsWith(end)).map((file) => join(dir, file));

const texts = new Set();
const add = (text) => /\p{L}{2}/u.test(text ?? "") && texts.add(text);

// Names, descriptions and options of the tools.
const ots = process.env.OTS ?? "";
const list = ots ? execFileSync(ots, ["tools", "--json"]) : execFileSync("cargo", ["run", "-q", "-p", "open-tool-shed", "--bin", "ots", "--", "tools", "--json"], { cwd: root });
const tools = JSON.parse(list.toString("utf8"));
for (const tool of tools) {
  [tool.name, tool.about, tool.input.label].forEach(add);
  for (const field of tool.fields) {
    [field.label, field.help, field.unit, field.placeholder].forEach(add);
    field.options?.forEach(([, label]) => add(label));
  }
}

// Messages of the Rust side: every string that is a sentence.
const SOURCES = [...filesIn("crates/core/src", ".rs"), ...filesIn("src-tauri/src", ".rs"), ...["agents", "explorer", "terminal"].map((name) => `crates/cli/src/${name}.rs`)];
for (const file of SOURCES) {
  const code = read(file).split("#[cfg(test)]")[0].replace(/^\s*\/\/.*$/gm, "");
  for (const [, literal] of code.matchAll(/(?<![\w#])"((?:[^"\\]|\\[\s\S])*)"/g)) {
    const text = literal.replace(/\\\r?\n\s*/g, "").replace(/\\(["\\])/g, "$1");
    if (!/ /.test(text) || !/[.?%]$|smaller$/.test(text) || /\\n|^[a-z#-]|^\W*\{\}?\W*$/.test(text)) continue;
    let n = 0;
    add(text.replace(/\{[^{}]*\}/g, () => `{${++n}}`));
  }
}

// Messages of the Rust side that are no sentences, or parts that fill a {1}. New ones have to be added here.
[
  "1 row",
  "{1} rows",
  "{1} pictures",
  "{1} parts",
  "Valid JSON",
  "Paste one complete link that starts with https://",
  "This tool can't run on this PC.",
  "semicolons",
  "tabs",
  "vertical bars",
  "commas",
  "Weak. Make it longer",
  "Good for most accounts",
  "Very strong",
].forEach(add);

// Texts of the interface: t("...") and mark("...")
for (const file of filesIn("ui/src", ".tsx").concat(filesIn("ui/src", ".ts"))) {
  for (const [, text] of read(file).matchAll(/\b(?:t|mark)\(\s*"((?:[^"\\]|\\.)*)"/g)) add(JSON.parse(`"${text}"`));
}

if (process.argv.includes("--texts")) {
  console.log(JSON.stringify({ texts: [...texts], words: Object.fromEntries(tools.map((tool) => [tool.id, tool.name])) }, null, 1));
  process.exit();
}

const problems = [];
const holes = (text) => (text.match(/\{\w+\}/g) ?? []).sort().join();
for (const file of filesIn("ui/src/lang", ".json")) {
  const { texts: done, words } = JSON.parse(read(file));
  for (const text of texts) {
    if (!done[text]) problems.push(`${file}: missing "${text}"`);
    else if (holes(done[text]) !== holes(text)) problems.push(`${file}: other {parts} in "${text}"`);
  }
  for (const text of Object.keys(done)) if (!texts.has(text)) problems.push(`${file}: no longer used "${text}"`);
  for (const { id } of tools) if (!words[id]) problems.push(`${file}: no search words for ${id}`);
}
if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`${texts.size} texts in ${filesIn("ui/src/lang", ".json").length} languages`);

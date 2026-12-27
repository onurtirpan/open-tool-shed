// Writes licenses/THIRD-PARTY.md: every component in the app with its version, license, source and
// full license text. Stops the build when something has an unknown license or no text.
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const read = (...path) => readFileSync(join(root, ...path), "utf8");
const json = (...path) => JSON.parse(read(...path));

/** Licenses that allow linking into the app under its own license. */
const LINKABLE = new Set([
  "MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "CC0-1.0",
  "Unlicense", "Unicode-3.0", "BSL-1.0", "IJG", "MPL-2.0", "bzip2-1.0.6",
]);
const problems = [];

/** "MIT OR Apache-2.0", "(A OR B) AND C": true if some allowed combination satisfies it. */
function allowed(expression) {
  const parts = expression.replace(/\//g, " OR ").match(/\(|\)|\bAND\b|\bOR\b|[^\s()]+(?: WITH [^\s()]+)?/g) ?? [];
  let at = 0;
  const atom = () => {
    if (parts[at] !== "(") return LINKABLE.has(parts[at++]);
    at++;
    const value = any();
    at++;
    return value;
  };
  const all = () => {
    let value = atom();
    while (parts[at] === "AND") (at++, (value = atom() && value));
    return value;
  };
  const any = () => {
    let value = all();
    while (parts[at] === "OR") (at++, (value = all() || value));
    return value;
  };
  return any() && at === parts.length;
}

const isLicenseFile = (name) => /^(licen[cs]e|copying|copyright|notice|unlicense)/i.test(name) && !/\.(rs|js|ts|html)$/i.test(name);

function textsIn(dir, expression, name) {
  const files = readdirSync(dir, { withFileTypes: true }).filter((f) => f.isFile() && isLicenseFile(f.name));
  const texts = files.map((f) => readFileSync(join(dir, f.name), "utf8"));
  if (texts.length > 0) return texts;
  // Some packages only name their license. Then the standard text is added.
  for (const id of expression.split(/[\s()/]+/)) {
    if (LINKABLE.has(id) && existsSync(join(root, "licenses", "spdx", `${id}.txt`))) return [read("licenses", "spdx", `${id}.txt`)];
  }
  problems.push(`${name}: no license text for ${expression}`);
  return [];
}

function rustCrates() {
  // Both processor types, so one list is right for both installers.
  const crates = new Map();
  for (const target of ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"]) {
    const args = ["metadata", "--format-version", "1", "--locked", "--filter-platform", target];
    const metadata = JSON.parse(execFileSync("cargo", args, { cwd: root, maxBuffer: 1 << 28, encoding: "utf8" }));
    const packages = new Map(metadata.packages.map((p) => [p.id, p]));
    const nodes = new Map(metadata.resolve.nodes.map((n) => [n.id, n]));
    const queue = [metadata.packages.find((p) => p.name === "open-tool-shed").id];
    const seen = new Set(queue);
    while (queue.length > 0) {
      const id = queue.pop();
      const p = packages.get(id);
      // Macros run while building and are not part of the program.
      const isMacro = p.targets.some((t) => t.kind.includes("proc-macro"));
      if (p.source && !isMacro) crates.set(`${p.name} ${p.version}`, p);
      if (isMacro) continue;
      for (const dep of nodes.get(id).deps) {
        if (dep.dep_kinds.some((k) => k.kind === null) && !seen.has(dep.pkg)) (seen.add(dep.pkg), queue.push(dep.pkg));
      }
    }
  }
  return [...crates.values()].map((p) => ({
    name: p.name,
    version: p.version,
    license: p.license ?? "unknown",
    source: `https://crates.io/crates/${p.name}/${p.version}`,
    texts: textsIn(dirname(p.manifest_path), p.license ?? "", p.name),
  }));
}

function npmPackages() {
  const found = new Map();
  const visit = (name, from) => {
    let dir = from;
    while (!existsSync(join(dir, "node_modules", name, "package.json"))) {
      if (dir === dirname(dir)) throw new Error(`npm package ${name} is not installed`);
      dir = dirname(dir);
    }
    const home = realpathSync(join(dir, "node_modules", name));
    const info = JSON.parse(readFileSync(join(home, "package.json"), "utf8"));
    if (found.has(info.name)) return;
    found.set(info.name, {
      name: info.name,
      version: info.version,
      license: info.license,
      source: `https://www.npmjs.com/package/${info.name}/v/${info.version}`,
      texts: textsIn(home, info.license, info.name),
    });
    Object.keys(info.dependencies ?? {}).forEach((dep) => visit(dep, home));
  };
  Object.keys(json("package.json").dependencies).forEach((name) => visit(name, root));
  return [...found.values()];
}

function engineComponents() {
  const names = new Map(json("engines.lock.json").engines.map((e) => [e.id, e]));
  const components = json("licenses", "engines", "components.json");
  for (const engine of names.values()) {
    const own = components.find((c) => c.engine === engine.id && c.name.toLowerCase().startsWith(engine.name.toLowerCase().slice(0, 6)));
    if (!own) problems.push(`${engine.name}: not in licenses/engines/components.json`);
  }
  return components.map((c) => {
    if (c.files.length === 0 && !c.missing) problems.push(`${c.engine}/${c.name}: no license text`);
    return { ...c, texts: c.files.map((file) => read("licenses", "engines", file)) };
  });
}

/** The words for easy passphrases carry their notice in the lines on top of the file. */
function wordList() {
  const notice = read("crates", "core", "src", "tools", "developer", "words.txt").match(/^(#.*\r?\n)+/)?.[0] ?? "";
  if (!notice.includes("Copyright")) problems.push("words.txt: no copyright notice on top");
  return [{ name: "BIP-39 word list", version: "English", license: "MIT", source: "https://github.com/bitcoin/bips", texts: [notice.replace(/^# ?/gm, "")] }];
}

const libraries = [...rustCrates(), ...npmPackages(), ...wordList()].sort((a, b) => a.name.localeCompare(b.name));
for (const c of libraries) if (!allowed(c.license)) problems.push(`${c.name}: license "${c.license}" is not on the allowed list`);
const engines = engineComponents();
if (problems.length > 0) {
  console.error(`License problems:\n- ${problems.join("\n- ")}`);
  process.exit(1);
}

// The same text is often used by many components. It is printed once, with a number.
const texts = new Map();
const cite = (component) =>
  component.texts
    .map((text) => text.replace(/\r\n/g, "\n").trim())
    .filter(Boolean)
    .map((text) => {
      if (!texts.has(text)) texts.set(text, texts.size + 1);
      return `[${texts.get(text)}]`;
    })
    .join(" ");
const row = (c, name = c.name) => `- ${name} ${c.version}, ${c.license}, ${c.source} ${c.missing ? `(${c.missing})` : cite(c)}`;

const lines = [
  "# Third-party components",
  "",
  "Open Tool Shed is delivered together with the programs and libraries below. Each stays under its own license. The numbers in brackets point to the full license texts at the end.",
  "",
  "## Programs and models",
  "",
  "These are separate programs, libraries and AI models. Open Tool Shed starts or loads them. They are unmodified copies of the builds their projects or packagers publish. The models marked \"downloaded on first use\" are not in the installer. See SOURCE-CODE.md for how to get their source code.",
  "",
];
for (const engine of json("engines.lock.json").engines) {
  lines.push(`### ${engine.name} ${engine.version}`, "");
  lines.push(...engines.filter((c) => c.engine === engine.id).map((c) => row(c)), "");
}
lines.push(
  "## Acknowledgements",
  "",
  "This software is based in part on the work of the Independent JPEG Group. Portions of this software are copyright The FreeType Project (https://freetype.org), all rights reserved. MP3 encoding uses LAME (https://lame.sourceforge.io).",
  "",
);
lines.push("## Libraries inside the app", "", ...libraries.map((c) => row(c)), "", "## License texts", "");
for (const [text, number] of texts) lines.push(`### [${number}]`, "", text, "");
writeFileSync(join(root, "licenses", "THIRD-PARTY.md"), lines.join("\n"));
console.log(`${engines.length} engine components, ${libraries.length} libraries, ${texts.size} license texts`);

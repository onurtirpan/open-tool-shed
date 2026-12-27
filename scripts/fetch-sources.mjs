// Saves the source code of everything under the GPL, LGPL or MPL that we ship, for the release page.
// usage: fetch-sources.mjs <folder>
import { execFile } from "node:child_process";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { promisify } from "node:util";

const folder = process.argv[2];
if (!folder) throw new Error("usage: fetch-sources.mjs <folder>");
mkdirSync(folder, { recursive: true });
const json = (path) => JSON.parse(readFileSync(new URL(path, import.meta.url), "utf8"));

/** The archive that belongs to the web page of a version. */
function archive(page) {
  let m;
  if ((m = page.match(/^(https:\/\/github\.com\/[^/]+\/[^/]+)\/tree\/(.+)$/))) return `${m[1]}/archive/${m[2]}.tar.gz`;
  if ((m = page.match(/^(https:\/\/[^/]+\/.+)\/-\/tree\/([^/]+)$/))) return `${m[1]}/-/archive/${m[2]}/source-${m[2]}.tar.gz`;
  if ((m = page.match(/^https:\/\/crates\.io\/crates\/([^/]+)\/([^/]+)$/))) return `https://static.crates.io/crates/${m[1]}/${m[1]}-${m[2]}.crate`;
  return null;
}

const wanted = new Map();
const byLink = [];
const add = (name, page) => {
  const url = archive(page);
  if (url) wanted.set(url, `source-${name.toLowerCase().replace(/[^a-z0-9.]+/g, "-")}.tar.gz`);
  else byLink.push(`${name}: ${page}`);
};
for (const engine of json("../engines.lock.json").engines) {
  if (engine.buildScripts?.includes("github.com")) add(`${engine.id} build scripts`, engine.buildScripts);
}
for (const c of json("../licenses/engines/components.json")) {
  // Compiler runtimes are free of these duties, and folders inside a repository come with it.
  if (/GPL|MPL/.test(c.license) && !/GCC-exception|Bootloader-exception/.test(c.license) && !/\/tree\/[^/]+\/.+/.test(c.source)) add(c.name, c.source);
}

const run = promisify(execFile);
const queue = [...wanted];
const work = async () => {
  for (let next; (next = queue.pop()); ) {
    const [url, name] = next;
    // curl, because GitLab refuses the headers that Node's own fetch sends.
    await run("curl", ["-sSfL", "--retry", "3", "--max-time", "300", "-o", join(folder, name), url]);
  }
};
await Promise.all(Array.from({ length: 6 }, work));
writeFileSync(join(folder, "source-by-link.txt"), `The source code of these is at the link:\n\n${byLink.join("\n")}\n`);
const total = [...wanted.values()].reduce((sum, name) => sum + statSync(join(folder, name)).size, 0);
console.log(`${wanted.size} archives, ${(total / 1e6).toFixed(0)} MB. By link: ${byLink.length}\n${byLink.join("\n")}`);

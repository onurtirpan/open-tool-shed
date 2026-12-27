// The only place that talks to the Rust side. Types mirror crates/core/src/tool.rs and jobs.rs.
import { invoke } from "@tauri-apps/api/core";

export type Category = "video" | "audio" | "images" | "pdf" | "download" | "developer";

export type Input =
  | { kind: "eachFile"; extensions: string[] }
  | { kind: "allFiles"; extensions: string[]; min: number }
  | { kind: "text"; label: string }
  | { kind: "none" };

export type Value = string | number | boolean;
export type Values = Record<string, Value>;

export type Field = {
  key: string;
  label: string;
  help: string;
  when: [string, string[]] | null;
} & (
  | { type: "choice"; options: [string, string][]; default: string }
  | { type: "number"; min: number; max: number; step: number; unit: string; default: number }
  | { type: "toggle"; default: boolean }
  | { type: "text"; placeholder: string; default: string; required: boolean }
  | { type: "file"; extensions: string[]; required: boolean }
  | { type: "time"; placeholder: string }
  | { type: "password" }
);

export type Tool = {
  id: string;
  name: string;
  about: string;
  category: Category;
  input: Input;
  fields: Field[];
};

/** A tool, or one choice of it, that this PC can't run. */
export type Limit = { tool: string; choice: [string, string] | null; reason: string };

/** A tool the search found. "likely" means it isn't named like that, but was probably meant. */
export type Hit = { tool: string; likely: boolean };

export type Failure = { message: string; detail: string };

export type Outcome = { files: string[]; text: string | null; preview: string | null; note: string | null; warning: string | null };

export type JobState =
  | { name: "waiting" }
  | { name: "running"; progress: number }
  | { name: "done"; outcome: Outcome }
  | { name: "failed"; error: Failure }
  | { name: "cancelled" };

export type Job = { id: number; tool: string; inputs: string[]; state: JobState };
export type Settings = { outDir: string | null; assistantsAsked: boolean };
export type Assistant = { id: string; name: string; found: boolean; skill: boolean; mcp: boolean };
export type Integrations = { assistants: Assistant[]; terminal: boolean; menu: boolean };
export type Engine = { name: string; version: string; license: string; source: string; ok: boolean };

export const api = {
  tools: () => invoke<Tool[]>("tools"),
  search: (query: string, names: Record<string, string[]>) => invoke<Hit[]>("search", { query, names }),
  limits: (graphics: boolean) => invoke<Limit[]>("limits", { graphics }),
  addJob: (tool: string, inputs: string[], text: string, values: Values) =>
    invoke<Job[]>("add_job", { request: { tool, inputs, text, values } }),
  jobs: () => invoke<Job[]>("jobs"),
  cancelJob: (id: number) => invoke<void>("cancel_job", { id }),
  clearJobs: () => invoke<void>("clear_jobs"),
  openResult: (path: string) => invoke<void>("open_result", { path }),
  showResult: (path: string) => invoke<void>("show_result", { path }),
  settings: () => invoke<Settings>("settings"),
  setOutDir: (dir: string | null) => invoke<Settings>("set_out_dir", { dir }),
  engines: () => invoke<Engine[]>("engines"),
  updateDownloader: () => invoke<string>("update_downloader"),
  license: () => invoke<string>("license"),
  openThirdPartyLicenses: () => invoke<void>("open_third_party_licenses"),
  integrations: () => invoke<Integrations>("integrations"),
  setAssistant: (id: string, skill: boolean, mcp: boolean) => invoke<Assistant>("set_assistant", { id, skill, mcp }),
  assistantInstructions: () => invoke<string>("assistant_instructions"),
  setTerminal: (wanted: boolean) => invoke<void>("set_terminal", { wanted }),
  setMenu: (wanted: boolean) => invoke<void>("set_menu", { wanted }),
  openedFiles: () => invoke<string[]>("opened_files"),
  assistantsAsked: () => invoke<void>("assistants_asked"),
  donationWays: () => invoke<string[]>("donation_ways"),
  donate: (way: string) => invoke<void>("donate", { way }),
  quit: () => invoke<void>("quit"),
};

/** Rust errors arrive as { message, detail }, everything else as text. */
export function failure(error: unknown): Failure {
  if (typeof error === "object" && error !== null && "message" in error) {
    return { message: String(error.message), detail: "detail" in error ? String(error.detail) : "" };
  }
  return { message: String(error), detail: "" };
}

export const isFinished = (job: Job) => job.state.name !== "waiting" && job.state.name !== "running";
export const fileName = (path: string) => path.slice(path.lastIndexOf("\\") + 1);
export const extension = (path: string) => fileName(path).split(".").slice(1).pop()?.toLowerCase() ?? "";

/** Why this PC can't run a tool at all, if so. */
export const reasonAgainst = (tool: Tool, limits: Limit[]) => limits.find((limit) => limit.tool === tool.id && !limit.choice)?.reason;

/** Whether a tool can take all of these files. */
export function accepts(tool: Tool, files: string[]): boolean {
  if (tool.input.kind !== "eachFile" && tool.input.kind !== "allFiles") return false;
  const { extensions } = tool.input;
  return extensions.length === 0 || files.every((file) => extensions.includes(extension(file)));
}

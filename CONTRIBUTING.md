# How it works

```
crates/core/          all tools, without any UI
  src/tools/          one file or folder per category, each with a list called TOOLS
  src/tool.rs         what a tool is; checks every option before a tool runs
  src/output.rs       safe result files
  src/jobs.rs         the queue; starts one worker process per job
  src/worker.rs       the worker process
  tests/              runs every tool with the real engines
crates/cli/           the ots command, the MCP server and the set-up of AI assistants
src-tauri/            the window, settings and installer
ui/                   React interface; builds its forms from the tool definitions
engines.lock.json     every bundled program, pinned by checksum
licenses/             license texts of everything inside
```

A click on the start button goes: `ui` → `add_job` in `src-tauri/src/commands.rs` → the queue in `jobs.rs` → a worker process → the tool's `run` function → FFmpeg, qpdf and so on.

## Add a tool

1. Add a `Tool` to `TOOLS` in the right file in `crates/core/src/tools/`: a name, one sentence, the options and a `run` function.
2. Add a line to `LIKELY` in `crates/core/src/search.rs`: the words people type when they want this tool, most important first.
3. Add a test in `crates/core/tests/`.

That is all. The interface, the `ots` command and the MCP server show it by themselves. If you like, give it an icon in `ui/src/icons.tsx` and a goal in `ui/src/goals.ts`.

Try it without the app: `cargo run -p open-tool-shed --bin ots -- <tool id> <file> --option value`

## Languages

The app is written in English, and the English text is the key of every translation in `ui/src/lang/`. In the interface, write `t("Your text")`. Messages from Rust need nothing: they are found in the source code, with `{1}`, `{2}` for the parts that change.

- `pnpm languages` lists what is missing or no longer used. Texts without a translation stay English.
- To add a language: translate what `node scripts/languages.mjs --texts` prints into `ui/src/lang/<code>.json`, and add it to `LANGUAGES` in `ui/src/language.ts`. `words` are what people type in the search.
- The `ots` command and the texts for AI assistants stay English.

## Rules for tools

- Get result files from `ctx.output(...)` and finish with `commit()`. Never write to the input.
- Pass arguments as a list with `args![...]`, never as one command line.
- Error messages say what happened and what to do next. Technical text goes into `detail`.
- Only add a dependency when writing it yourself would clearly be worse.

## Update a bundled program

Change its version, link and checksum in `engines.lock.json`, run `pnpm engines`, update its texts in `licenses/engines/` and `licenses/SOURCE-CODE.md`, then run `pnpm notices` and `pnpm check`. `pnpm check` with the internet tests: `cargo test -p ots-core --test download -- --ignored`.

## Test the installer

`scripts/test-installer.ps1 -Installer <file> -ThrowawayPC` installs, uses, updates and uninstalls the app. Only run it in Windows Sandbox or a virtual machine, because it changes user settings.

## Release

Set the version in `Cargo.toml` and `package.json`, then push a tag like `v0.1.0`. GitHub builds both installers, tests each one on a real x64 and ARM PC, and prepares a draft release with checksums and the source code of the GPL programs.

By contributing you agree to section 6 of the [license](LICENSE.md).

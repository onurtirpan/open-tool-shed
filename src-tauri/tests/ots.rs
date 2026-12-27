//! The real `ots` program: command line, MCP server and the set-up of assistants.
//! Every test has its own home folder, so nobody's real settings are touched.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

struct Home {
    dir: PathBuf,
    _temp: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Ünal & co");
        std::fs::create_dir(&dir).unwrap();
        Self { dir, _temp: temp }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ots"));
        command
            .current_dir(&self.dir)
            .env("USERPROFILE", &self.dir)
            .env("LOCALAPPDATA", self.dir.join("Local"))
            .env("PATH", self.dir.join("bin"))
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME");
        command
    }

    fn ots(&self, args: &[&str]) -> Output {
        self.command().args(args).output().unwrap()
    }

    fn picture(&self, name: &str) -> PathBuf {
        // The smallest valid BMP: 2 × 2 white pixels.
        let mut bytes = b"BM\x46\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x02\0\0\0\x02\0\0\0\x01\0\x18\0\0\0\0\0\x10\0\0\0".to_vec();
        bytes.extend([0; 16]);
        bytes.extend([255, 255, 255, 255, 255, 255, 0, 0].repeat(2));
        let path = self.dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn command_line() {
    let home = Home::new();
    home.picture("a.bmp");
    home.picture("b.bmp");
    assert!(out(&home.ots(&["tools", "pdf"])).contains("merge-pdfs"));
    assert!(out(&home.ots(&["help", "resize-images"])).contains("--side 1 to 20000 px; normally 1920"));

    let result = home.ots(&["convert-images", "*.bmp", "--format", "png", "--out", "made", "--json"]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let list: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(Path::new(list[0]["files"][0].as_str().unwrap()).ends_with("made/a.png"), "{list}");

    std::fs::write(home.dir.join("bad.png"), "nope").unwrap();
    assert_eq!(home.ots(&["convert-images", "a.bmp", "bad.png"]).status.code(), Some(1));
    assert_eq!(home.ots(&["convert-images", "a.bmp", "--nope", "1"]).status.code(), Some(2));
    assert_eq!(home.ots(&["no-such-tool"]).status.code(), Some(2));
    assert_eq!(home.ots(&["convert-images", "a.bmp", "--quality", "900"]).status.code(), Some(2));
    assert_eq!(home.ots(&["qr-code", "https://example.com/help", "--json"]).status.code(), Some(0));
    assert_eq!(home.ots(&["hash-files", "a.bmp", "--expected", "abc"]).status.code(), Some(1));
    assert_eq!(out(&home.ots(&["url-encode", "a b"])).trim(), "a%20b");
    // Nothing of the app's own bookkeeping stays behind.
    let left: Vec<_> = std::fs::read_dir(home.dir.join("Local/io.github.open-tool-shed")).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn help_answers_in_every_way() {
    let home = Home::new();
    let general = out(&home.ots(&["help"]));
    for args in [&[][..], &["/help"], &["/?"], &["-h"], &["--help"]] {
        assert_eq!(out(&home.ots(args)), general, "{args:?}");
    }
    let of_tool = out(&home.ots(&["help", "compress-video"]));
    assert!(of_tool.contains("Example: ots compress-video file.mp4 --mode size"), "{of_tool}");
    for args in [["compress-video", "/help"], ["compress-video", "/?"], ["compress-video", "--help"], ["compress-video", "help"]] {
        assert_eq!(out(&home.ots(&args)), of_tool, "{args:?}");
    }
    for topic in ["run", "mcp", "agents", "path", "menu"] {
        let text = out(&home.ots(&[topic, "/?"]));
        assert!(text.starts_with(&format!("ots {topic}: ")), "{text}");
        assert_eq!(out(&home.ots(&["help", topic])), text);
    }
    let tool: Value = serde_json::from_slice(&home.ots(&["help", "uuid", "--json"]).stdout).unwrap();
    assert_eq!((&tool["id"], &tool["fields"][0]["key"]), (&json!("uuid"), &json!("count")));
}

#[test]
fn requests_in_json() {
    let home = Home::new();
    let picture = home.picture("a.bmp");
    let run = |input: String| {
        let mut child = home.command().arg("run").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let output = child.wait_with_output().unwrap();
        (output.status.code(), serde_json::from_slice::<Value>(&output.stdout).unwrap())
    };
    let folder = home.dir.join("made");
    // Windows PowerShell puts an invisible mark in front of what it sends.
    let good = format!("\u{feff}{}", json!({"tool": "convert-images", "files": [picture], "options": {"quality": 80}, "output_folder": folder}));
    let (code, answer) = run(good);
    assert_eq!(code, Some(0), "{answer}");
    assert!(Path::new(answer[0]["files"][0].as_str().unwrap()).starts_with(&folder));
    let file_in_the_way = home.picture("taken");
    for bad in [
        "nope".into(),
        "[]".into(),
        json!({"tool": "x"}).to_string(),
        json!({"tool": "convert-images", "files": ["a.bmp"]}).to_string(),
        json!({"tool": "convert-images", "files": picture}).to_string(),
        json!({"tool": "uuid", "options": "{\"count\":1}"}).to_string(),
        json!({"tool": "uuid", "option": {"count": 1}}).to_string(),
        json!({"tool": "uuid", "output_folder": 5}).to_string(),
        json!({"tool": "uuid", "options": {"count": 0}}).to_string(),
        json!({"tool": "convert-images", "files": [picture], "output_folder": file_in_the_way}).to_string(),
    ] {
        let (code, answer) = run(bad);
        assert_eq!((code, &answer[0]["ok"]), (Some(2), &json!(false)));
    }
}

struct Server {
    child: Child,
    lines: std::io::Lines<BufReader<ChildStdout>>,
}

impl Server {
    fn start(home: &Home) -> Self {
        let mut child = home.command().arg("mcp").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, lines }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{message}").unwrap();
    }

    fn next(&mut self) -> Value {
        serde_json::from_str(&self.lines.next().unwrap().unwrap()).unwrap()
    }

    fn ask(&mut self, id: impl Into<Value>, method: &str, params: Value) -> Value {
        let id = id.into();
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let answer = self.next();
        assert_eq!(answer["id"], id, "{answer}");
        answer
    }

    /// Closing the input has to end the server by itself.
    fn close(mut self) {
        drop(self.child.stdin.take());
        for _ in 0..200 {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success());
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        self.child.kill().unwrap();
        panic!("the server kept running");
    }
}

#[test]
fn mcp_with_a_handshake() {
    let home = Home::new();
    let picture = home.picture("a.bmp");
    let mut server = Server::start(&home);
    let hello =
        server.ask(0, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert_eq!(server.ask("x", "tools/list", json!({}))["result"]["tools"].as_array().unwrap().len(), 2);

    let found = server.ask(2, "tools/call", json!({"name": "find_tools", "arguments": {"query": "convert image"}}));
    assert!(found["result"]["content"][0]["text"].as_str().unwrap().contains("ots convert-images"));

    let arguments = json!({"tool": "convert-images", "files": [picture], "options": {"format": "jpg", "quality": "80"}});
    let made = server.ask(3, "tools/call", json!({"name": "run_tool", "arguments": arguments}));
    assert_eq!(made["result"]["isError"], false, "{made}");
    let results: Value = serde_json::from_str(made["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(Path::new(results[0]["files"][0].as_str().unwrap()).is_file());

    for arguments in [
        json!({"tool": "nope"}),
        json!({"tool": "convert-images", "files": ["a.bmp"]}),
        json!({"tool": "convert-images", "files": []}),
        json!({"tool": "convert-images", "files": [picture], "options": {"size": 1}}),
        json!({"tool": "convert-images", "files": [home.dir.join("gone.bmp")]}),
        json!({"tool": "convert-images", "files": [picture], "options": {"quality": 900}}),
    ] {
        let answer = server.ask(4, "tools/call", json!({"name": "run_tool", "arguments": arguments}));
        assert_eq!(answer["result"]["isError"], true, "{answer}");
    }
    assert_eq!(server.ask(5, "nope", json!({}))["error"]["code"], -32601);
    // Broken letters and several messages at once must not end the connection.
    server.child.stdin.as_mut().unwrap().write_all(b"\xff\xfe{\n").unwrap();
    assert_eq!(server.next()["error"]["code"], -32700);
    server.send(json!([{"jsonrpc": "2.0", "id": 6, "method": "ping"}, {"jsonrpc": "2.0", "id": 7, "method": "ping"}]));
    assert_eq!([server.next()["id"].clone(), server.next()["id"].clone()], [json!(6), json!(7)]);
    server.close();
}

#[test]
fn mcp_without_a_handshake() {
    let home = Home::new();
    let mut server = Server::start(&home);
    let meta =
        |version: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": version, "io.modelcontextprotocol/clientCapabilities": {}}});
    let found = server.ask("d", "server/discover", meta("2026-07-28"));
    assert_eq!(found["result"]["supportedVersions"], json!(["2026-07-28"]));
    let list = server.ask(1, "tools/list", meta("2026-07-28"));
    assert_eq!(list["result"]["resultType"], "complete");
    assert!(list["result"]["ttlMs"].is_u64() && list["result"]["cacheScope"] == "public");
    let old = server.ask(2, "tools/list", meta("1900-01-01"));
    assert_eq!(old["error"]["code"], -32022);
    assert_eq!(old["error"]["data"]["supported"][0], "2026-07-28");
    server.close();
}

#[test]
fn mcp_cancel_and_close_stop_the_work() {
    let home = Home::new();
    let video = home.dir.join("long.mp4");
    let ffmpeg = Path::new(env!("CARGO_BIN_EXE_ots")).with_file_name("engines").join("ffmpeg.exe");
    let made =
        Command::new(ffmpeg).args("-v error -f lavfi -i testsrc2=s=1920x1080:r=60:d=60 -preset ultrafast -crf 40".split(' ')).arg(&video).status();
    assert!(made.unwrap().success());
    let unfinished =
        || std::fs::read_dir(&home.dir).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("~ots-")).count();
    let mut server = Server::start(&home);
    let run = json!({"name": "run_tool", "arguments": {"tool": "convert-video", "files": [video], "options": {"format": "webm"}}, "_meta": {"progressToken": "p"}});
    let call = |id: u32| json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": run});

    server.send(call(1));
    let progress = server.next();
    assert_eq!((&progress["method"], &progress["params"]["progressToken"]), (&json!("notifications/progress"), &json!("p")));
    server.send(json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}));
    // The next answer belongs to the next question, so the cancelled one stays silent.
    server.send(json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}));
    let answer = std::iter::from_fn(|| Some(server.next())).find(|m| m.get("id").is_some()).unwrap();
    assert_eq!(answer["id"], 2);

    server.send(call(3));
    server.next();
    server.close();
    assert_eq!(unfinished(), 0);
}

#[test]
fn assistants_are_set_up_and_taken_out_again() {
    let home = Home::new();
    let file = |path: &str| home.dir.join(path);
    assert!(out(&home.ots(&["agents"])).contains("claude     not found"));
    assert_eq!(home.ots(&["agents", "add", "claude"]).status.code(), Some(2));

    // Stand-ins for the assistants' own commands. They write down how they were called.
    std::fs::create_dir_all(file("bin")).unwrap();
    for name in ["claude", "codex"] {
        std::fs::create_dir_all(file(&format!(".{name}"))).unwrap();
        std::fs::write(file(&format!("bin/{name}.cmd")), format!("@echo %*>>\"%USERPROFILE%\\{name}.log\"\r\n")).unwrap();
    }
    let result = home.ots(&["agents", "add", "all", "--skill", "--mcp"]);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    let skills = [".claude/skills", ".agents/skills"].map(|dir| file(dir).join("open-tool-shed/SKILL.md"));
    for skill in &skills {
        let text = std::fs::read_to_string(skill).unwrap();
        let command = text.lines().find(|line| line.ends_with("ots.exe\"")).unwrap().trim_matches('"').to_string();
        assert!(Path::new(&command).is_file(), "{command}");
        assert!(text.starts_with("---\nname: open-tool-shed\n") && !text.contains("{OTS}"));
    }
    let log = |name: &str| std::fs::read_to_string(file(&format!("{name}.log"))).unwrap();
    assert!(
        log("claude").starts_with("mcp add --scope user open-tool-shed -- ") && log("claude").trim_end().ends_with("ots.exe mcp"),
        "{}",
        log("claude")
    );
    assert!(log("codex").starts_with("mcp add open-tool-shed -- "), "{}", log("codex"));
    // Naming one part leaves the other alone, and a typo changes nothing.
    assert!(out(&home.ots(&["agents", "add", "claude", "--skill"])).contains("claude     skill"));
    assert_eq!(home.ots(&["agents", "remove", "claude", "--mpc"]).status.code(), Some(2));
    home.ots(&["agents", "remove", "codex", "--mcp"]);
    assert!(skills.iter().all(|skill| skill.is_file()));

    assert_eq!(home.ots(&["agents", "remove", "all"]).status.code(), Some(0));
    assert!(skills.iter().all(|skill| !skill.parent().unwrap().exists()));
}

#[test]
fn the_installer_can_stop_its_own_copies_only() {
    let home = Home::new();
    // Own files, so that the servers of the other tests keep running.
    let copies = ["one", "two"].map(|name| {
        let file = home.dir.join(name).join("ots.exe");
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::fs::copy(env!("CARGO_BIN_EXE_ots"), &file).unwrap();
        let server = Command::new(&file).arg("mcp").env("LOCALAPPDATA", &home.dir).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        (file, server)
    });
    let [(first, mut one), (_, mut two)] = copies;
    assert!(one.try_wait().unwrap().is_none());
    assert!(Command::new(&first).arg("--stop-others").status().unwrap().success());
    assert!(one.try_wait().unwrap().is_some(), "still running");
    assert!(two.try_wait().unwrap().is_none(), "stopped a different program");
    std::fs::remove_file(first).unwrap();
    two.kill().unwrap();
    two.wait().unwrap();
}

#[test]
fn a_foreign_skill_is_left_alone() {
    let home = Home::new();
    let skill = home.dir.join(".claude/skills/open-tool-shed/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, "somebody else's skill").unwrap();
    assert_eq!(home.ots(&["agents", "add", "claude", "--skill"]).status.code(), Some(2));
    home.ots(&["agents", "remove", "claude"]);
    assert_eq!(std::fs::read_to_string(skill).unwrap(), "somebody else's skill");
}

#[test]
fn other_assistants_get_instructions() {
    let home = Home::new();
    let text = out(&home.ots(&["agents", "instructions"]));
    assert!(!text.contains("{OTS") && !text.contains("{COUNT"), "{text}");
    // The command in it exists and the MCP settings are valid JSON with the same command.
    let command = text.lines().find(|line| line.ends_with("ots.exe\"")).unwrap().trim_matches('"').to_string();
    assert!(Path::new(&command).is_file());
    let settings: Value = serde_json::from_str(text.lines().find(|line| line.contains("mcpServers")).unwrap()).unwrap();
    assert_eq!(settings["mcpServers"]["open-tool-shed"]["command"].as_str().unwrap().replace('\\', "/"), command);
    assert!(out(&home.ots(&["agents", "skill"])).starts_with("---\nname: open-tool-shed\n"));
}

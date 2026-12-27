//! Sets up AI assistants to use the tools, only when the user asks for it.
//!
//! Claude Code and Codex are set up directly: the skill is one file in their skill folder, and the MCP
//! server is registered with their own command. Both can be taken out again without a trace. Any
//! other assistant gets [`instructions`] to add the tools to itself.

use std::path::PathBuf;

use ots_core::{Error, Result, process};
use serde::Serialize;
use serde_json::Value;

const NAME: &str = "open-tool-shed";
const SKILL: &str = include_str!("skill.md");
const INSTRUCTIONS: &str = include_str!("instructions.md");
/// Only a skill with this line is ours to replace or delete.
const MARK: &str = "Installed by Open Tool Shed.";

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub id: String,
    pub name: String,
    /// The assistant is on this PC.
    pub found: bool,
    pub skill: bool,
    pub mcp: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Agent {
    Claude,
    Codex,
}

const ALL: [Agent; 2] = [Agent::Claude, Agent::Codex];

pub fn status() -> Vec<Status> {
    ALL.iter().map(Agent::status).collect()
}

/// Makes the set-up of one assistant exactly this.
pub fn set(id: &str, skill: bool, mcp: bool) -> Result<Status> {
    let agent = ALL
        .into_iter()
        .find(|a| a.id() == id)
        .ok_or_else(|| Error::new(format!("Unknown assistant \"{id}\". Use claude or codex. For any other, see \"ots agents instructions\".")))?;
    let now = agent.status();
    if !now.found && (skill || mcp) {
        return Err(Error::new(format!("{} was not found on this PC.", agent.name())));
    }
    if skill {
        agent.write_skill()?;
    } else if now.skill {
        agent.delete_skill()?;
    }
    if mcp && !now.mcp {
        agent.add_mcp()?;
    } else if !mcp && now.mcp {
        agent.remove_mcp()?;
    }
    Ok(agent.status())
}

/// The skill with the real path of the command in it.
pub fn skill() -> Result<String> {
    Ok(fill_in(SKILL, &command_text()?))
}

/// Text to give to any other AI assistant. With it, the assistant can add the tools to itself.
pub fn instructions() -> Result<String> {
    Ok(fill_in(INSTRUCTIONS, &command_text()?).replace("{OTS_JSON}", &own_command()?.to_string_lossy().replace('\\', "\\\\")))
}

fn fill_in(text: &str, command: &str) -> String {
    text.replace("{OTS}", command).replace("{COUNT}", &ots_core::tools::all().count().to_string())
}

/// With forward slashes, which every Windows terminal understands and nobody has to escape.
fn command_text() -> Result<String> {
    Ok(own_command()?.to_string_lossy().replace('\\', "/"))
}

/// After an update of the app: brings installed skills up to date, installs nothing new.
pub fn refresh() {
    for agent in ALL {
        if agent.status().skill {
            let _ = agent.write_skill();
        }
    }
}

impl Agent {
    fn id(&self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    fn status(&self) -> Status {
        let skill = std::fs::read_to_string(self.skill_file()).is_ok_and(|text| text.contains(MARK));
        let found = self.settings_folder().is_dir() || find_program(self.id()).is_some();
        Status { id: self.id().into(), name: self.name().into(), found, skill, mcp: self.has_mcp() }
    }

    fn settings_folder(&self) -> PathBuf {
        match self {
            Self::Claude => folder("CLAUDE_CONFIG_DIR", ".claude"),
            Self::Codex => folder("CODEX_HOME", ".codex"),
        }
    }

    fn skill_file(&self) -> PathBuf {
        let skills = match self {
            // Codex reads the user's skills from the folder that several assistants share.
            Self::Codex => home().join(".agents"),
            _ => self.settings_folder(),
        };
        skills.join("skills").join(NAME).join("SKILL.md")
    }

    fn write_skill(&self) -> Result<()> {
        let file = self.skill_file();
        if std::fs::read_to_string(&file).is_ok_and(|text| !text.contains(MARK)) {
            return Err(Error::new(format!("{} already has another skill called {NAME}. It was left alone.", self.name())).detail(file.display()));
        }
        std::fs::create_dir_all(file.parent().expect("it has a folder"))?;
        Ok(std::fs::write(file, skill()?)?)
    }

    fn delete_skill(&self) -> Result<()> {
        let file = self.skill_file();
        std::fs::remove_file(&file)?;
        // Only goes if it is empty, so files somebody added stay.
        let _ = std::fs::remove_dir(file.parent().expect("it has a folder"));
        Ok(())
    }

    fn has_mcp(&self) -> bool {
        match self {
            Self::Claude => std::fs::read(claude_settings())
                .is_ok_and(|bytes| serde_json::from_slice::<Value>(&bytes).is_ok_and(|s| s["mcpServers"].get(NAME).is_some())),
            Self::Codex => std::fs::read_to_string(self.settings_folder().join("config.toml")).is_ok_and(|text| {
                text.lines().any(|l| [format!("[mcp_servers.{NAME}]"), format!("[mcp_servers.\"{NAME}\"]")].contains(&l.trim().into()))
            }),
        }
    }

    fn add_mcp(&self) -> Result<()> {
        let command = own_command()?.to_string_lossy().into_owned();
        match self {
            Self::Claude => self.run(&["mcp", "add", "--scope", "user", NAME, "--", &command, "mcp"]),
            Self::Codex => self.run(&["mcp", "add", NAME, "--", &command, "mcp"]),
        }
    }

    fn remove_mcp(&self) -> Result<()> {
        match self {
            Self::Claude => self.run(&["mcp", "remove", "--scope", "user", NAME]),
            Self::Codex => self.run(&["mcp", "remove", NAME]),
        }
    }

    /// Uses the assistant's own command, because only it knows how to change its settings safely.
    fn run(&self, args: &[&str]) -> Result<()> {
        let program = find_program(self.id()).ok_or_else(|| {
            Error::new(format!("The \"{}\" command was not found, so the MCP server could not be set up. The skill works without it.", self.id()))
        })?;
        let mut output = String::new();
        let finished = process::run(std::process::Command::new(program).args(args).current_dir(home()), None, |line| {
            output.push_str(line);
            output.push('\n');
        })?;
        if finished.code == 0 {
            Ok(())
        } else {
            Err(Error::new(format!("{} did not accept the MCP server.", self.name())).detail(output + &finished.stderr))
        }
    }
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").map_or_else(std::env::temp_dir, PathBuf::from)
}

fn folder(variable: &str, normal: &str) -> PathBuf {
    std::env::var_os(variable).filter(|v| !v.is_empty()).map_or_else(|| home().join(normal), PathBuf::from)
}

/// `ots.exe`, also when the app itself is asking.
fn own_command() -> Result<PathBuf> {
    let command = std::env::current_exe()?.with_file_name("ots.exe");
    if command.is_file() { Ok(command) } else { Err(Error::new("ots.exe is missing. Reinstall the app to fix this.").detail(command.display())) }
}

/// Looks on the PATH and where the assistants install themselves, because the app may have been
/// started before the PATH changed.
fn find_program(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let usual = [home().join(".local\\bin"), home().join("AppData\\Roaming\\npm")];
    std::env::split_paths(&path)
        .chain(usual)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| ["exe", "cmd"].map(|extension| dir.join(format!("{name}.{extension}"))))
        .find(|file| file.is_file())
}

fn claude_settings() -> PathBuf {
    // Next to the .claude folder, unless that folder was moved.
    folder("CLAUDE_CONFIG_DIR", "").join(".claude.json")
}

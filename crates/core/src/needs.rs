//! What the heavy tools need from a PC. A tool or option that can't work here is shown in gray with the
//! reason, instead of failing after a long wait.

use std::path::Path;
use std::sync::OnceLock;

use serde::Serialize;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::HSTRING;

use crate::ctx::Ctx;
use crate::engine::Engines;
use crate::models::{self, Model};
use crate::tool::Values;
use crate::tools::{smart, speech, video};
use crate::{Error, Result};

/// As Windows and the box of the PC count it.
const GB: f64 = (1_u64 << 30) as f64;

struct Need {
    tool: &'static str,
    /// A field and the choice this is about. `None` means the whole tool.
    choice: Option<(&'static str, &'static str)>,
    /// Memory the job itself uses, measured.
    uses_gb: f64,
    /// Memory the PC should have, so that Windows and other apps still fit.
    memory_gb: f64,
    /// Fewer processor threads would mean waiting for hours.
    threads: usize,
    model: Option<&'static Model>,
    /// Uses a program for x64 processors, which ARM PCs only run since Windows 11.
    x64_program: bool,
    graphics_card: bool,
}

const NOTHING: Need =
    Need { tool: "", choice: None, uses_gb: 0.0, memory_gb: 0.0, threads: 1, model: None, x64_program: false, graphics_card: false };

const NEEDS: &[Need] = &[
    Need { tool: "transcribe", x64_program: true, ..NOTHING },
    Need { tool: "transcribe", choice: Some(("quality", "base")), uses_gb: 0.9, memory_gb: 3.0, model: Some(&speech::BASE), ..NOTHING },
    Need { tool: "transcribe", choice: Some(("quality", "small")), uses_gb: 1.2, memory_gb: 3.5, model: Some(&speech::SMALL), ..NOTHING },
    Need { tool: "transcribe", choice: Some(("quality", "turbo")), uses_gb: 1.5, memory_gb: 5.5, threads: 4, model: Some(&speech::TURBO), ..NOTHING },
    Need { tool: "remove-background", uses_gb: 1.6, memory_gb: 5.5, model: Some(&smart::CUT_OUT), ..NOTHING },
    Need { tool: "enlarge-images", uses_gb: 0.5, memory_gb: 2.5, threads: 4, ..NOTHING },
    Need { tool: "compress-video", choice: Some(("engine", "gpu")), graphics_card: true, ..NOTHING },
];

/// A tool, or one choice of it, that this PC can't run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Limit {
    pub tool: &'static str,
    pub choice: Option<(&'static str, &'static str)>,
    pub reason: String,
}

struct Machine {
    memory_gb: f64,
    threads: usize,
    arm: bool,
    windows_build: u32,
}

impl Machine {
    fn this_one() -> Self {
        Self {
            memory_gb: memory().ullTotalPhys as f64 / GB,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
            arm: cfg!(target_arch = "aarch64"),
            windows_build: windows_version(),
        }
    }
}

impl Need {
    fn problem(&self, machine: &Machine, free_disk: Option<u64>) -> Option<String> {
        if machine.memory_gb < self.memory_gb {
            // PCs report a bit less than what is written on the box, so 5.5 stands for 6.
            let (has, wants) = (machine.memory_gb.ceil(), self.memory_gb.ceil());
            return Some(format!("Needs {wants} GB of memory. This PC has {has}."));
        }
        if machine.threads < self.threads {
            return Some(format!("Needs a processor with {} threads, or it would take hours. This PC has {}.", self.threads, machine.threads));
        }
        if self.x64_program && machine.arm && machine.windows_build < 22_000 {
            return Some("Needs Windows 11 on PCs with an ARM processor.".into());
        }
        let model = self.model?;
        (free_disk? < model.bytes).then(|| format!("Needs {:.0} MB of free disk space for its AI model.", model.bytes as f64 / 1e6))
    }
}

/// Everything this PC can't run, apart from graphics cards. Takes no noticeable time.
pub fn limits(data_dir: &Path) -> Vec<Limit> {
    let machine = Machine::this_one();
    NEEDS
        .iter()
        .filter_map(|need| Some(Limit { tool: need.tool, choice: need.choice, reason: need.problem(&machine, space_for(need, data_dir))? }))
        .collect()
}

/// Finds out if a graphics card can encode video by trying it, because the name of a card says little.
/// Takes a second or two the first time.
pub fn graphics_limits(engines: &Engines) -> Vec<Limit> {
    static HAS_CARD: OnceLock<bool> = OnceLock::new();
    if *HAS_CARD.get_or_init(|| video::a_graphics_card_works(engines)) {
        return Vec::new();
    }
    let reason = "No graphics card in this PC can compress videos.";
    NEEDS.iter().filter(|n| n.graphics_card).map(|n| Limit { tool: n.tool, choice: n.choice, reason: reason.into() }).collect()
}

/// Refuses a job that can't work, and one that would run out of memory right now.
pub fn check(ctx: &Ctx, tool: &str) -> Result<()> {
    check_chosen(&limits(&ctx.engines.data_dir), tool, &ctx.values)?;
    let free = memory().ullAvailPageFile as f64 / GB;
    match NEEDS.iter().find(|n| n.tool == tool && is_chosen(n.choice, &ctx.values) && free < n.uses_gb) {
        Some(need) => Err(Error::new(format!(
            "This needs about {:.1} GB of free memory, and only {free:.1} GB are free right now. Close other apps and try again.",
            need.uses_gb
        ))),
        None => Ok(()),
    }
}

fn check_chosen(limits: &[Limit], tool: &str, values: &Values) -> Result<()> {
    match limits.iter().find(|limit| limit.tool == tool && is_chosen(limit.choice, values)) {
        Some(Limit { choice: Some(_), reason, .. }) => {
            Err(Error::new(format!("This PC can't do this with the chosen option. {reason} Choose another one.")))
        }
        Some(Limit { reason, .. }) => Err(Error::new(format!("This tool can't run on this PC. {reason}"))),
        None => Ok(()),
    }
}

fn is_chosen(choice: Option<(&str, &str)>, values: &Values) -> bool {
    choice.is_none_or(|(field, value)| values.str(field) == value)
}

/// Free space where the model would go, or `None` if it is there already.
fn space_for(need: &Need, data_dir: &Path) -> Option<u64> {
    if models::is_there(data_dir, need.model?) {
        return None;
    }
    // The folder is only made at the first download. Its drive exists before that.
    let folder = data_dir.ancestors().find(|folder| folder.is_dir())?;
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

fn memory() -> MEMORYSTATUSEX {
    let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_err() {
        // Not knowing is no reason to lock a tool.
        (status.ullTotalPhys, status.ullAvailPageFile) = (u64::MAX, u64::MAX);
    }
    status
}

/// The build number. `GetVersionEx` would claim to be an older Windows.
fn windows_version() -> u32 {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let (mut text, mut size) = ([0_u16; 16], 32);
    let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let result = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(text.as_mut_ptr().cast()), Some(&mut size))
    };
    if result.is_err() {
        return u32::MAX;
    }
    String::from_utf16_lossy(&text).trim_end_matches('\0').parse().unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::FieldKind;
    use crate::tools;

    fn blocked(machine: Machine, free_disk: Option<u64>) -> Vec<(&'static str, Option<&'static str>)> {
        NEEDS.iter().filter(|n| n.problem(&machine, free_disk).is_some()).map(|n| (n.tool, n.choice.map(|c| c.1))).collect()
    }

    const NORMAL: Machine = Machine { memory_gb: 15.8, threads: 8, arm: false, windows_build: 19_045 };

    #[test]
    fn names_real_tools_and_choices() {
        for need in NEEDS {
            let tool = tools::find(need.tool).unwrap_or_else(|| panic!("{}", need.tool));
            let Some((key, value)) = need.choice else { continue };
            let field = tool.fields.iter().find(|f| f.key == key).unwrap();
            assert!(matches!(field.kind, FieldKind::Choice { options, .. } if options.iter().any(|(k, _)| *k == value)), "{key} {value}");
        }
    }

    #[test]
    fn weak_pcs_lose_only_what_they_cannot_run() {
        assert!(blocked(NORMAL, None).is_empty());
        let small = blocked(Machine { memory_gb: 3.9, ..NORMAL }, None);
        assert_eq!(small, [("transcribe", Some("turbo")), ("remove-background", None)]);
        let slow = blocked(Machine { threads: 2, ..NORMAL }, None);
        assert_eq!(slow, [("transcribe", Some("turbo")), ("enlarge-images", None)]);
        assert_eq!(blocked(Machine { arm: true, ..NORMAL }, None), [("transcribe", None)]);
        assert!(blocked(Machine { arm: true, windows_build: 26_100, ..NORMAL }, None).is_empty());
        assert_eq!(blocked(NORMAL, Some(100_000_000)), [("transcribe", Some("small")), ("transcribe", Some("turbo"))]);
    }

    #[test]
    fn reasons_say_what_is_missing() {
        let need = NEEDS.iter().find(|n| n.tool == "remove-background").unwrap();
        assert_eq!(need.problem(&Machine { memory_gb: 3.9, ..NORMAL }, None).unwrap(), "Needs 6 GB of memory. This PC has 4.");
    }

    #[test]
    fn a_blocked_choice_leaves_the_others() {
        let limits = [Limit { tool: "transcribe", choice: Some(("quality", "turbo")), reason: "No.".into() }];
        let fields = tools::find("transcribe").unwrap().fields;
        let values = |quality: &str| Values::check(fields, &[("quality".into(), quality.into())].into()).unwrap();
        assert!(check_chosen(&limits, "transcribe", &values("base")).is_ok());
        assert!(check_chosen(&limits, "transcribe", &values("turbo")).unwrap_err().message.contains("Choose another one"));
    }
}

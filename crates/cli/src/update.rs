//! Help for the installer. An open assistant keeps `ots.exe` running, and Windows can't replace a
//! running file.

use std::path::{Path, PathBuf};

use ots_core::Result;
use windows::Win32::Foundation::{HANDLE, MAX_PATH};
use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, QueryFullProcessImageNameW,
    TerminateProcess, WaitForSingleObject,
};
use windows::core::{Owned, PWSTR};

/// Not in the help, because only the installer needs it.
pub const FLAG: &str = "--stop-others";

/// Ends every other running copy of this exact file, and nothing else. The usual way, the Restart
/// Manager of Windows, presses Ctrl+C in the whole terminal and would also stop the assistant.
pub fn stop_others() -> Result<()> {
    let own = std::env::current_exe()?;
    for id in process_ids() {
        if id != std::process::id() {
            unsafe { stop_if(id, &own) };
        }
    }
    Ok(())
}

fn process_ids() -> Vec<u32> {
    let mut ids = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return ids };
        let list = Owned::new(list);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*list, &mut entry);
        while more.is_ok() {
            ids.push(entry.th32ProcessID);
            more = Process32NextW(*list, &mut entry);
        }
    }
    ids
}

unsafe fn stop_if(id: u32, file: &Path) {
    unsafe {
        let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE;
        let Ok(process) = OpenProcess(rights, false, id) else { return };
        let process = Owned::new(process);
        if program_of(*process).is_some_and(|path| path.as_os_str().eq_ignore_ascii_case(file)) {
            let _ = TerminateProcess(*process, 1);
            WaitForSingleObject(*process, 5000);
        }
    }
}

unsafe fn program_of(process: HANDLE) -> Option<PathBuf> {
    let mut buffer = vec![0_u16; 32 * MAX_PATH as usize];
    let mut length = buffer.len() as u32;
    unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..length as usize]).into())
}

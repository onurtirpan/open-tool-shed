//! The entry "Open Tool Shed" in the menu that opens with a right-click on files.

use ots_core::Result;
use ots_core::error::OrFail;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW};
use windows::core::{HSTRING, PCWSTR, w};

/// For the current user only, so no administrator is needed. `*` means files of every type.
const KEY: PCWSTR = w!(r"Software\Classes\*\shell\OpenToolShed");
const COMMAND: PCWSTR = w!(r"Software\Classes\*\shell\OpenToolShed\command");
const FAILED: &str = "Windows did not allow changing the right-click menu.";

pub fn is_set() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, COMMAND, None, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

pub fn set(wanted: bool) -> Result<()> {
    if !wanted {
        let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, KEY) };
        return if result == ERROR_FILE_NOT_FOUND { Ok(()) } else { result.ok().or_fail(FAILED) };
    }
    let app = std::env::current_exe()?.with_file_name("open-tool-shed.exe");
    write(KEY, PCWSTR::null(), "Open Tool Shed")?;
    write(KEY, w!("Icon"), &format!("\"{}\"", app.display()))?;
    // Windows starts the app once per selected file. The app that is already open collects them.
    write(KEY, w!("MultiSelectModel"), "Player")?;
    write(COMMAND, PCWSTR::null(), &format!("\"{}\" \"%1\"", app.display()))
}

fn write(key: PCWSTR, name: PCWSTR, text: &str) -> Result<()> {
    let text = HSTRING::from(text);
    let bytes = (text.len() as u32 + 1) * 2;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(text.as_ptr().cast()), bytes) }.ok().or_fail(FAILED)
}

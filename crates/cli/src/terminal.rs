//! Puts the app's folder on the user's PATH, so every terminal knows `ots`.

use ots_core::Result;
use ots_core::error::OrFail;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, LPARAM, WPARAM};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::UI::WindowsAndMessaging::{HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE};
use windows::core::{h, w};

const FAILED: &str = "Windows did not allow changing the list of command folders.";

pub fn is_set() -> bool {
    let (Ok(folder), Ok((path, _))) = (own_folder(), Environment::open().and_then(|e| e.path())) else { return false };
    entries(&path).any(|entry| same(entry, &folder))
}

/// Adds the folder or takes it out. Everything else in the list stays exactly as it is.
pub fn set(wanted: bool) -> Result<()> {
    if is_set() == wanted {
        return Ok(());
    }
    let folder = own_folder()?;
    let environment = Environment::open()?;
    let (path, kind) = environment.path()?;
    environment.set_path(&changed(&path, &folder, wanted), kind)?;
    // Tells Windows Explorer, so terminals opened from now on see the change.
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(h!("Environment").as_ptr() as isize), SMTO_ABORTIFHUNG, 1000, None)
    };
    Ok(())
}

fn own_folder() -> Result<String> {
    let exe = std::env::current_exe()?;
    Ok(exe.parent().or_fail(FAILED)?.to_string_lossy().into_owned())
}

fn entries(path: &str) -> impl Iterator<Item = &str> {
    path.split(';').filter(|entry| !entry.trim().is_empty())
}

fn same(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
    plain(a) == plain(b)
}

fn changed(path: &str, folder: &str, wanted: bool) -> String {
    if !wanted {
        return path.split(';').filter(|entry| !same(entry, folder)).collect::<Vec<_>>().join(";");
    }
    match path {
        "" => folder.into(),
        // Keeps the last semicolon where it was, so taking the folder out gives the same list again.
        path if path.ends_with(';') => format!("{path}{folder};"),
        path => format!("{path};{folder}"),
    }
}

/// The registry key with the user's environment variables.
struct Environment(HKEY);

impl Environment {
    fn open() -> Result<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, w!("Environment"), None, KEY_READ | KEY_WRITE, &mut key) }.ok().or_fail(FAILED)?;
        Ok(Self(key))
    }

    /// The list as stored, with its %VARIABLES% intact, and its registry type.
    fn path(&self) -> Result<(String, REG_VALUE_TYPE)> {
        let (mut kind, mut size) = (REG_EXPAND_SZ, 0);
        let result = unsafe { RegQueryValueExW(self.0, w!("Path"), None, Some(&mut kind), None, Some(&mut size)) };
        if result == ERROR_FILE_NOT_FOUND {
            return Ok((String::new(), REG_EXPAND_SZ));
        }
        result.ok().or_fail(FAILED)?;
        let mut data = vec![0_u8; size as usize];
        unsafe { RegQueryValueExW(self.0, w!("Path"), None, None, Some(data.as_mut_ptr()), Some(&mut size)) }.ok().or_fail(FAILED)?;
        // Writing back something that isn't text would destroy it.
        if kind != REG_SZ && kind != REG_EXPAND_SZ {
            return None.or_fail(FAILED);
        }
        let units: Vec<u16> = data[..size as usize].as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let text = String::from_utf16(&units).or_fail(FAILED)?;
        Ok((text.trim_end_matches('\0').into(), kind))
    }

    fn set_path(&self, path: &str, kind: REG_VALUE_TYPE) -> Result<()> {
        let data: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        unsafe { RegSetValueExW(self.0, w!("Path"), None, kind, Some(&data)) }.ok().or_fail(FAILED)
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_touches_its_own_entry() {
        let path = r"%USERPROFILE%\bin;C:\Tools;;D:\x y\";
        let added = changed(path, r"C:\App", true);
        assert_eq!(added, r"%USERPROFILE%\bin;C:\Tools;;D:\x y\;C:\App");
        assert_eq!(changed(&added, r"c:\app\", false), path);
        assert_eq!(changed("", r"C:\App", true), r"C:\App");
        assert_eq!(changed("A;", r"C:\App", true), r"A;C:\App;");
        assert_eq!(changed(r"A;C:\App;", r"C:\App", false), "A;");
    }
}

//! What the app asks Windows about: running programs, the browser and the
//! language.

use std::collections::BTreeSet;

/// File names of all running programs in lower case. `None` if the system
/// refused to answer.
pub fn running_programs() -> Option<BTreeSet<String>> {
    let programs = platform::processes()?;
    Some(
        programs
            .into_iter()
            .map(|(_, name)| name.to_lowercase())
            .collect(),
    )
}

/// Programs with a window of their own: a short list to choose a game from.
pub fn programs_with_windows() -> Vec<String> {
    let owners = platform::window_owners();
    let own = std::process::id();
    let mut names: Vec<String> = platform::processes()
        .unwrap_or_default()
        .into_iter()
        .filter(|(id, _)| *id != own && owners.contains(id))
        .map(|(_, name)| name)
        .filter(|name| !name.eq_ignore_ascii_case("explorer.exe"))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup_by_key(|name| name.to_lowercase());
    names
}

pub use platform::open_page;

/// The language Windows itself is shown in, like `ru-RU`.
pub fn language() -> Option<String> {
    platform::language()
}

#[cfg(windows)]
mod platform {
    use std::collections::BTreeSet;
    use std::ptr::null;

    use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
    use windows_sys::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL,
    };
    use windows_sys::core::{BOOL, PCWSTR, w};

    /// Only the list of the system is read. No process is opened, so there is
    /// nothing for the protection of a game to object to.
    pub fn processes() -> Option<Vec<(u32, String)>> {
        // SAFETY: no pointers; the handle is closed below.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut processes = Vec::new();
        // SAFETY: the handle is valid and the entry carries its size.
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while more {
            let name = &entry.szExeFile;
            let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
            processes.push((entry.th32ProcessID, String::from_utf16_lossy(&name[..len])));
            // SAFETY: as above.
            more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        // SAFETY: the handle is ours and is not used again.
        unsafe { CloseHandle(snapshot) };
        // There is always at least this process.
        (!processes.is_empty()).then_some(processes)
    }

    pub fn window_owners() -> BTreeSet<u32> {
        unsafe extern "system" fn add(window: HWND, owners: LPARAM) -> BOOL {
            // SAFETY: `owners` is the set below, which outlives the call. The
            // window comes from the system.
            unsafe {
                if IsWindowVisible(window) != 0 && GetWindowTextLengthW(window) > 0 {
                    let mut process = 0;
                    GetWindowThreadProcessId(window, &mut process);
                    (*(owners as *mut BTreeSet<u32>)).insert(process);
                }
            }
            1
        }
        let mut owners = BTreeSet::new();
        // SAFETY: the callback only runs during this call.
        unsafe { EnumWindows(Some(add), &raw mut owners as LPARAM) };
        owners
    }

    /// Opens a page in the browser of the user. Returns whether it worked.
    pub fn open_page(url: &'static str) -> bool {
        let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
        let none: PCWSTR = null();
        // SAFETY: the strings are null-terminated and live through the call.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                w!("open"),
                url.as_ptr(),
                none,
                none,
                SW_SHOWNORMAL,
            )
        };
        // Documented: a value above 32 means success.
        result as usize > 32
    }

    pub fn language() -> Option<String> {
        let mut count = 0;
        let mut names = [0u16; 512];
        let mut len = names.len() as u32;
        // SAFETY: the buffer is as long as `len` says.
        let done = unsafe {
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, names.as_mut_ptr(), &mut len)
        };
        // Several names, each with a zero after it. The first one matters most.
        let end = names.iter().position(|c| *c == 0)?;
        (done != 0 && end > 0).then(|| String::from_utf16_lossy(&names[..end]))
    }
}

/// Enough to try the interface on Linux.
#[cfg(not(windows))]
mod platform {
    use std::collections::BTreeSet;
    use std::fs;

    pub fn processes() -> Option<Vec<(u32, String)>> {
        let entries = fs::read_dir("/proc").ok()?.flatten();
        Some(
            entries
                .filter_map(|entry| {
                    let id = entry.file_name().to_str()?.parse().ok()?;
                    let name = fs::read_to_string(entry.path().join("comm")).ok()?;
                    Some((id, name.trim().to_owned()))
                })
                .collect(),
        )
    }

    pub fn window_owners() -> BTreeSet<u32> {
        processes()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }

    pub fn open_page(_: &'static str) -> bool {
        false
    }

    pub fn language() -> Option<String> {
        std::env::var("LANG").ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_programs_include_this_one() {
        let path = std::env::current_exe().unwrap();
        let name = path.file_name().unwrap().to_str().unwrap().to_lowercase();
        // Linux cuts names to 15 characters.
        let programs = running_programs().unwrap();
        assert!(programs.iter().any(|program| name.starts_with(program)));
    }
}

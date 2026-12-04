//! The Windows calls the installer needs, each wrapped in a small safe function: where things
//! go (known folders), the registry, the Start menu shortcut, and finding / closing a running
//! dock.
//!
//! Rust notes: `unsafe { … }` marks calls into Windows that Rust can't check; each wrapper keeps
//! that inside and hands back plain Rust values (`PathBuf`, `String`, `Result`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, IPersistFile,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, FOLDERID_UserProgramFiles,
    IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, PostMessageW, WM_CLOSE};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR};

use crate::brand;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
/// Apps & features reads this key (per user: no admin rights needed).
pub fn uninstall_key() -> String {
    format!(
        r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{}",
        brand::ID
    )
}

// --- Where things go ---------------------------------------------------------------------

fn known_folder(id: &GUID) -> Result<PathBuf, String> {
    unsafe {
        let p: PWSTR = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None)
            .map_err(|e| format!("Windows didn't say where a folder is ({e})"))?;
        let path = PathBuf::from(p.to_string().unwrap_or_default());
        CoTaskMemFree(Some(p.0 as *const _));
        Ok(path)
    }
}

/// `%LOCALAPPDATA%\Programs\AniDock`: Windows' place for programs installed for one person.
pub fn install_dir() -> Result<PathBuf, String> {
    Ok(known_folder(&FOLDERID_UserProgramFiles)?.join(brand::NAME))
}

/// The Start menu shortcut (the person's own Start menu, no admin rights).
pub fn start_menu_link() -> Result<PathBuf, String> {
    Ok(known_folder(&FOLDERID_Programs)?.join(format!("{}.lnk", brand::NAME)))
}

/// The settings and pins (`%APPDATA%\AniDock`) and the dock's own state, the settings window's
/// browser data and so on (`%LOCALAPPDATA%\AniDock`).
pub fn data_dirs() -> Result<[PathBuf; 2], String> {
    Ok([
        known_folder(&FOLDERID_RoamingAppData)?.join(brand::ID),
        known_folder(&FOLDERID_LocalAppData)?.join(brand::ID),
    ])
}

// --- Registry (all under HKEY_CURRENT_USER) ----------------------------------------------

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Open (or make) `key` for writing; it's closed again after `f`.
fn with_key<T>(key: &str, f: impl FnOnce(HKEY) -> Result<T, String>) -> Result<T, String> {
    let mut handle = HKEY::default();
    let err = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut handle,
            None,
        )
    };
    if err != ERROR_SUCCESS {
        return Err(format!("couldn't open the registry key {key} ({err:?})"));
    }
    let result = f(handle);
    unsafe {
        let _ = RegCloseKey(handle);
    }
    result
}

pub enum Value<'a> {
    Text(&'a str),
    Number(u32),
}

/// Write the values `values` (name, value) into `key`, making the key if needed.
pub fn set_values(key: &str, values: &[(&str, Value)]) -> Result<(), String> {
    with_key(key, |handle| {
        for (name, value) in values {
            let (kind, bytes): (_, Vec<u8>) = match value {
                Value::Text(t) => (
                    REG_SZ,
                    wide(t).iter().flat_map(|c| c.to_le_bytes()).collect(),
                ),
                Value::Number(n) => (REG_DWORD, n.to_le_bytes().to_vec()),
            };
            let err =
                unsafe { RegSetValueExW(handle, &HSTRING::from(*name), None, kind, Some(&bytes)) };
            if err != ERROR_SUCCESS {
                return Err(format!("couldn't write {name} in the registry ({err:?})"));
            }
        }
        Ok(())
    })
}

/// A text value, or `None` if it isn't there.
pub fn get_text(key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &key,
            &name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if err != ERROR_SUCCESS {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]))
}

pub fn delete_value(key: &str, name: &str) {
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name));
    }
}

pub fn delete_key(key: &str) {
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key));
        let _ =
            windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key));
    }
}

// --- The Start menu shortcut ---------------------------------------------------------------

/// Write a shortcut at `link` that starts `target` (in its own folder).
pub fn make_shortcut(link: &Path, target: &Path, description: &str) -> Result<(), String> {
    let fail = |e: windows::core::Error| format!("couldn't make the Start menu shortcut ({e})");
    unsafe {
        // COM (Windows' component system) has to be started on each thread that uses it.
        // Starting it twice is harmless.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let shell_link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
        shell_link
            .SetPath(&HSTRING::from(target.as_os_str()))
            .map_err(fail)?;
        if let Some(dir) = target.parent() {
            shell_link
                .SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))
                .map_err(fail)?;
        }
        shell_link
            .SetDescription(&HSTRING::from(description))
            .map_err(fail)?;
        let file: IPersistFile = shell_link.cast().map_err(fail)?;
        file.Save(&HSTRING::from(link.as_os_str()), true)
            .map_err(fail)?;
    }
    Ok(())
}

// --- The running app -------------------------------------------------------------------------

/// The app's programs (dock, its watchdog, the settings window) running now: (process id, exe
/// path). The path is empty if Windows won't tell (a process of another user).
pub fn running() -> Vec<(u32, PathBuf)> {
    let names = [
        format!("{}.exe", brand::EXE),
        format!("{}.exe", brand::SETTINGS_EXE),
    ];
    let mut found = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            if names.iter().any(|n| n.eq_ignore_ascii_case(&exe)) {
                found.push((entry.th32ProcessID, process_path(entry.th32ProcessID)));
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

fn process_path(pid: u32) -> PathBuf {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return PathBuf::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        if ok {
            PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
        } else {
            PathBuf::new()
        }
    }
}

/// Ask every running dock and settings window to close, the normal way (as Exit in the dock's
/// menu does: the dock puts the Windows taskbar back as it goes), and wait until they're gone.
/// `Err` names what's still running after `patience`.
pub fn close_the_app(patience: Duration) -> Result<(), String> {
    if running().is_empty() {
        return Ok(());
    }
    unsafe {
        let _ = EnumWindows(Some(ask_to_close), LPARAM(0));
    }
    let start = Instant::now();
    loop {
        let left = running();
        if left.is_empty() {
            return Ok(());
        }
        if start.elapsed() > patience {
            return Err(format!(
                "{} is still running ({} process{}). Exit it from its right-click menu, then try again.",
                brand::NAME,
                left.len(),
                if left.len() == 1 { "" } else { "es" }
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// For each top-level window: is it the dock's bar or the settings window? Then close it.
unsafe extern "system" fn ask_to_close(hwnd: HWND, _: LPARAM) -> BOOL {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    let class = String::from_utf16_lossy(&buf[..len]);
    if class == format!("{}Bar", brand::ID) || class == format!("{}Settings", brand::ID) {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    true.into()
}

/// Start `exe` from its own folder and don't wait for it.
pub fn launch(exe: &Path) -> Result<(), String> {
    let mut command = std::process::Command::new(exe);
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("couldn't start {} ({e})", exe.display()))
}

/// Run `exe` with `args`, hidden, and wait up to `patience` for it to finish.
pub fn run_and_wait(exe: &Path, args: &[&str], patience: Duration) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(mut child) = std::process::Command::new(exe)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    else {
        return;
    };
    let start = Instant::now();
    while start.elapsed() < patience {
        if let Ok(Some(_)) = child.try_wait() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Delete `file` once this program has exited (a running exe can't delete itself): a hidden
/// command prompt tries once a second, for up to a minute, until the file is gone. (Not one try
/// after a fixed wait: letting go of the graphics driver can hold up a process's exit for a few
/// seconds — seen in 8.5's test, which left the copy behind.)
pub fn delete_after_exit(file: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let f = file.display();
    let command = format!(
        "for /l %i in (1,1,60) do @(ping -n 2 127.0.0.1 >nul & del /f /q \"{f}\" 2>nul & if not exist \"{f}\" exit)"
    );
    let _ = std::process::Command::new("cmd.exe")
        .args(["/d", "/c"])
        .raw_arg(&command)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

/// Is `path` inside `dir` (same drive and folders, any letter case)?
pub fn is_inside(path: &Path, dir: &Path) -> bool {
    let p = path.to_string_lossy().to_lowercase();
    let d = dir.to_string_lossy().to_lowercase();
    let d = d.trim_end_matches('\\');
    p.starts_with(d) && p[d.len()..].starts_with('\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_means_inside() {
        let dir = Path::new(r"C:\Users\u\AppData\Local\Programs\AniDock");
        assert!(is_inside(
            Path::new(r"c:\users\u\appdata\local\programs\anidock\anidock.exe"),
            dir
        ));
        // A sibling folder that starts the same way is not inside.
        assert!(!is_inside(
            Path::new(r"C:\Users\u\AppData\Local\Programs\AniDockOld\anidock.exe"),
            dir
        ));
        assert!(!is_inside(dir, dir));
    }
}

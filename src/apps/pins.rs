//! First-run import of the user's Windows taskbar pins.
//!
//! Windows keeps a shortcut (.lnk) per pinned app in
//! `%APPDATA%\Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar`. The folder doesn't
//! record their order; the registry value `Taskband\Favorites` (an undocumented binary blob)
//! does — each shortcut's file name appears in it, in taskbar order. We sort by where each
//! name occurs and fall back to alphabetical for anything not found.
//!
//! Each shortcut is copied into our own pins folder, so un-pinning something in Windows later
//! doesn't break the dock.

use std::path::Path;

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, w};

use crate::apps::tracker::aumid_property;
use crate::config::{Pin, pins_dir};

/// File Explorer's pin points into the shell, not at an exe, but its windows are identified
/// by explorer.exe — so we fill that in.
const EXPLORER_AUMID: &str = "Microsoft.Windows.Explorer";

pub fn import_windows_pins() -> Vec<Pin> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let source =
        Path::new(&appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let Some(dest) = pins_dir() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&source) else {
        return Vec::new();
    };
    let _ = std::fs::create_dir_all(&dest);

    let order = taskbar_order_blob();
    let mut found: Vec<(usize, Pin)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let Some(mut pin) = read_shortcut(&path) else {
            continue;
        };
        let file_name = entry.file_name();
        if std::fs::copy(&path, dest.join(&file_name)).is_ok() {
            pin.shortcut = file_name.to_string_lossy().into_owned();
        }
        found.push((position_in(&order, &file_name.to_string_lossy()), pin));
    }
    // Taskbar order first; unknown positions (usize::MAX) keep alphabetical order at the end
    // (`sort_by_key` is stable, and read_dir lists alphabetically on NTFS).
    found.sort_by_key(|(pos, _)| *pos);
    found.into_iter().map(|(_, pin)| pin).collect()
}

/// Is this pin File Explorer? (By its AppUserModelID, or explorer.exe for a pin without one.)
pub fn is_file_explorer(pin: &Pin) -> bool {
    pin.app_id == EXPLORER_AUMID
        || Path::new(&pin.exe)
            .file_name()
            .is_some_and(|f| f.eq_ignore_ascii_case("explorer.exe"))
}

/// A File Explorer pin for a first install whose taskbar didn't have one (8.11). The Start
/// menu's own shortcut is copied into our pins folder when it's there (how Windows launches
/// it); the AppUserModelID and exe are set either way, so its windows are matched to it.
pub fn file_explorer() -> Pin {
    const NAME: &str = "File Explorer";
    let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let mut pin = Pin {
        name: NAME.into(),
        app_id: EXPLORER_AUMID.into(),
        exe: format!(r"{windir}\explorer.exe"),
        ..Default::default()
    };
    let file = format!("{NAME}.lnk");
    if let (Some(appdata), Some(dest)) = (std::env::var_os("APPDATA"), pins_dir()) {
        let start_menu = Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs");
        let _ = std::fs::create_dir_all(&dest);
        if std::fs::copy(start_menu.join(&file), dest.join(&file)).is_ok() {
            pin.shortcut = file;
        }
    }
    pin
}

/// A shortcut left in our pins folder from an earlier pin, for an app that `matches` (2.5:
/// unpinning keeps the .lnk, so dragging the app back in restores the original shortcut, its
/// icon and launch arguments — important for apps like Discord, whose running exe sits in a
/// version folder that changes with every update). Skips shortcuts already in `in_use`.
#[cfg_attr(test, allow(dead_code))] // unit tests skip the real pins folder
pub fn find_shortcut(in_use: &[Pin], matches: impl Fn(&Pin) -> bool) -> Option<Pin> {
    let dir = pins_dir()?;
    for entry in std::fs::read_dir(&dir).ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_lnk = name.to_lowercase().ends_with(".lnk");
        if !is_lnk
            || in_use
                .iter()
                .any(|p| p.shortcut.eq_ignore_ascii_case(&name))
        {
            continue;
        }
        if let Some(mut pin) = read_shortcut(&entry.path())
            && matches(&pin)
        {
            pin.shortcut = name;
            return Some(pin);
        }
    }
    None
}

/// Read what we need from a .lnk: target exe, arguments, AppUserModelID.
fn read_shortcut(path: &Path) -> Option<Pin> {
    unsafe {
        // ShellLink is the shell's .lnk reader/writer, created through COM.
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;

        let mut buf = [0u16; 1024];
        // Shortcuts to Store apps / shell folders have no file path; that's fine.
        let _ = link.GetPath(&mut buf, std::ptr::null_mut(), 0);
        let mut exe = wide_to_string(&buf);
        let mut buf = [0u16; 1024];
        let _ = link.GetArguments(&mut buf);
        let args = wide_to_string(&buf);
        let store: Option<IPropertyStore> = link.cast().ok();
        let app_id = store.and_then(|s| aumid_property(&s)).unwrap_or_default();

        if exe.is_empty() && app_id == EXPLORER_AUMID {
            let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            exe = format!(r"{windir}\explorer.exe");
        }
        let name = path.file_stem()?.to_string_lossy().into_owned();
        Some(Pin {
            name,
            app_id,
            exe,
            args,
            ..Default::default()
        })
    }
}

/// The `Taskband\Favorites` registry blob, or empty if it's missing.
fn taskbar_order_blob() -> Vec<u8> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband");
    let mut size = 0u32;
    unsafe {
        // First call: ask for the size. Second: read into a buffer that big.
        let probe = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            None,
            Some(&mut size),
        );
        if probe.is_err() || size == 0 {
            return Vec::new();
        }
        let mut blob = vec![0u8; size as usize];
        let read = RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            Some(blob.as_mut_ptr() as *mut _),
            Some(&mut size),
        );
        if read.is_err() {
            return Vec::new();
        }
        blob.truncate(size as usize);
        blob
    }
}

/// Byte offset of `name` (as UTF-16) inside the blob, or `usize::MAX` if absent.
fn position_in(blob: &[u8], name: &str) -> usize {
    let needle: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    if needle.is_empty() {
        return usize::MAX;
    }
    blob.windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(&needle))
        .unwrap_or(usize::MAX)
}

fn wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

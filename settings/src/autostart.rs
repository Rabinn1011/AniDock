//! "Start with Windows" (7.2): the same switch as the dock's app menu → Open at boot
//! (the dock's `shell/autostart.rs`): a value under `HKCU\...\CurrentVersion\Run` naming
//! the dock's exe, plus Task Manager's own on/off switch for it, which we read and clear.
//!
//! The registry *is* the setting (not config.toml): it's what Windows acts on, and Task Manager
//! can change it behind our back. The dock reads it fresh every time its menu opens.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
/// Must match the dock's value name.
const NAME: PCWSTR = wide!(crate::brand::ID);

/// Will Windows start the dock at sign-in? (Our value is there, and Task Manager hasn't
/// switched it off.)
pub fn enabled() -> bool {
    let mut size = 0u32;
    let run = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    run == ERROR_SUCCESS && !switched_off_in_task_manager()
}

/// Turn it on (register the the dock's exe next to this program) or off.
pub fn set(on: bool) -> Result<(), String> {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
            return Ok(());
        }
        let dock = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(format!("{}.exe", crate::brand::EXE));
        if !dock.exists() {
            return Err(format!("{} is missing", dock.display()));
        }
        // Quoted, in case the path has spaces. REG_SZ = UTF-16 text ending in a 0.
        let text: Vec<u16> = format!("\"{}\"", dock.display())
            .encode_utf16()
            .chain([0])
            .collect();
        let err = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            REG_SZ.0,
            Some(text.as_ptr() as *const _),
            (text.len() * 2) as u32,
        );
        if err != ERROR_SUCCESS {
            return Err(format!("Couldn't turn on Start with Windows ({err:?})"));
        }
        // Turning it on here also overrides an earlier "Disabled" in Task Manager.
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
    }
    Ok(())
}

/// Task Manager's switch: 12 bytes, the first odd when disabled. Missing = on.
fn switched_off_in_task_manager() -> bool {
    let mut data = [0u8; 12];
    let mut size = data.len() as u32;
    let err = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED,
            NAME,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    err == ERROR_SUCCESS && size > 0 && data[0] & 1 == 1
}

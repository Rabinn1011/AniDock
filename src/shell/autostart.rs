//! "Open at boot" (3.6): start Kiradock when you sign in to Windows.
//!
//! The plain, per-user way: a value under `HKCU\...\CurrentVersion\Run`. No admin rights, and
//! Windows lists it in Task Manager → Startup apps (and Settings → Apps → Startup), where the
//! user can switch it off. Windows remembers *that* switch elsewhere (`...\StartupApproved\Run`)
//! without touching our Run value, so we read it too: otherwise our checkmark would say "on"
//! while Windows no longer starts us.
//!
//! It registers the exe that's running right now (debug or release build — whichever you tick
//! it from).

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::w;

const RUN: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED: windows::core::PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: windows::core::PCWSTR = w!("Kiradock");

/// Will Windows start Kiradock at sign-in?
pub fn enabled() -> bool {
    run_value_exists() && !switched_off_in_task_manager()
}

/// Turn "Open at boot" on (register this exe) or off.
pub fn set(on: bool) {
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            // Quoted, in case the path has spaces. REG_SZ wants UTF-16 text ending in a 0.
            let text: Vec<u16> = format!("\"{}\"", exe.display())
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
                eprintln!("open at boot: couldn't write the Run value ({err:?})");
            }
            // Ticking it in our menu also overrides an earlier "Disabled" in Task Manager.
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, APPROVED, NAME);
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME);
        }
    }
}

/// Is our Run value there? (Size query only: we don't need the text.)
fn run_value_exists() -> bool {
    let mut size = 0u32;
    let err = unsafe {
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
    err == ERROR_SUCCESS
}

/// Task Manager's switch: a 12-byte value whose first byte is even when enabled (2, 6) and odd
/// when disabled (3, 7 — the rest is when it was switched off). Missing = never touched = on.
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
    err == ERROR_SUCCESS && size > 0 && is_disabled_flag(data[0])
}

fn is_disabled_flag(first_byte: u8) -> bool {
    first_byte & 1 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_manager_flags() {
        assert!(!is_disabled_flag(0x02)); // enabled
        assert!(!is_disabled_flag(0x06)); // enabled
        assert!(is_disabled_flag(0x03)); // disabled
        assert!(is_disabled_flag(0x07)); // disabled
    }
}

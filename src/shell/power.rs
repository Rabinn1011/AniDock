//! Is energy saver on? (3.7b: the bar's "energy saver" look; 5.4: the amber battery.)
//!
//! `GetSystemPowerStatus`'s `SystemStatusFlag` only reports the old *battery saver*; Windows 11's
//! Energy Saver leaves it at 0 (found live, 5.4: Energy Saver on, flag 0 — the bar's energy
//! saver look never triggered either). The reliable source is the power-setting notification
//! `GUID_ENERGY_SAVER_STATUS` (registered in ui/status/quick.rs): Windows sends the current
//! state right when we register and again on every switch, with the state *inside* the
//! message. We keep the last one here.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::LPARAM;
use windows::Win32::System::Power::{
    GetSystemPowerStatus, POWERBROADCAST_SETTING, SYSTEM_POWER_STATUS,
};
use windows::core::GUID;

/// Energy saver switched on / off (WinNT.h; Windows 11, battery saver before). Its data: a
/// DWORD, 0 = off, 1 = on ("standard"), 2 = on ("high savings").
pub const GUID_ENERGY_SAVER_STATUS: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);

/// The last energy saver state Windows told us.
static ENERGY_SAVER: AtomicBool = AtomicBool::new(false);

/// A `PBT_POWERSETTINGCHANGE` arrived (`lparam` = its `POWERBROADCAST_SETTING`): note the
/// energy saver state if that's what it's about.
pub fn note_setting(lparam: LPARAM) {
    if lparam.0 == 0 {
        return;
    }
    // Safety: for PBT_POWERSETTINGCHANGE, Windows passes a valid POWERBROADCAST_SETTING for
    // the duration of the message; we read `DataLength` bytes of its `Data`.
    unsafe {
        let setting = &*(lparam.0 as *const POWERBROADCAST_SETTING);
        if setting.PowerSetting != GUID_ENERGY_SAVER_STATUS || setting.DataLength < 4 {
            return;
        }
        let value = std::ptr::read_unaligned(setting.Data.as_ptr() as *const u32);
        ENERGY_SAVER.store(value != 0, Ordering::SeqCst);
        if cfg!(debug_assertions) {
            eprintln!("power: energy saver status {value}");
        }
    }
}

/// Energy saver (or the old battery saver) is on.
pub fn energy_saver_on() -> bool {
    if ENERGY_SAVER.load(Ordering::SeqCst) {
        return true;
    }
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status).is_ok() && status.SystemStatusFlag == 1 }
}

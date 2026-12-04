//! Screen brightness (5.13): a sun in a ring that fills with the brightness, and "80%" beside
//! it (level.rs, like the volume widget). Scroll on it = 5 % brighter / dimmer a notch; click =
//! Display settings; hover = "Brightness 80% · scroll to change". For a laptop's own screen —
//! external monitors mostly can't be dimmed by Windows: then it shows "–".
//!
//! How (decided in a 5.13 spike, measured against WMI):
//!  - Changing it: the display driver's brightness request on the `\\.\LCD` device
//!    (IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS). One call, no COM. WMI's own brightness reading
//!    followed it (100 → 90 → 100), so Windows sees the change; WMI itself would load a whole
//!    service client into the dock for the same thing.
//!  - Noticing changes (brightness keys, Windows' slider, us): Windows' power notification for
//!    the current monitor brightness — it calls us with the new percentage. No polling.

use std::sync::atomic::{AtomicI32, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{
    DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, POWERBROADCAST_SETTING,
    PowerSettingRegisterNotification, PowerSettingUnregisterNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_POWERSETTINGCHANGE};
use windows::core::{GUID, w};

use super::level::WIDTH;
use super::{Canvas, Widget, wake};
use crate::apps::winops::Action;

/// A sun, from Windows' icon font.
const SUN: &str = "\u{E706}";
/// One scroll notch (user, 5.13).
const STEP: i32 = 5;

/// "The current monitor's brightness changed" (power setting GUID from WinNT.h).
const GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS: GUID =
    GUID::from_u128(0x8ffee2c6_2d01_46be_adb9_398addc5b4ff);

/// The display driver's brightness requests (CTL_CODE(FILE_DEVICE_VIDEO, 0x126 / 0x127,
/// METHOD_BUFFERED, FILE_ANY_ACCESS)), and their data: which power source the levels are
/// for (both = 3), then the levels on AC and on battery.
const IOCTL_QUERY: u32 = 0x0023_0498;
const IOCTL_SET: u32 = 0x0023_049C;
const BOTH: u8 = 3;

/// The brightness in percent, as Windows last told us (or we read); -1 = unknown / can't be
/// changed. Written from Windows' notification thread, read on the UI thread.
static LEVEL: AtomicI32 = AtomicI32::new(-1);

#[derive(Default)]
pub struct Brightness {
    /// Started on the first update (making one — or a test — doesn't touch Windows).
    watch: Option<Watch>,
    /// What's drawn (percent); `None` = can't be changed here.
    shown: Option<u32>,
}

/// Our registration for the brightness notification (unregistered when dropped).
struct Watch {
    handle: HPOWERNOTIFY,
    /// Windows keeps a pointer to this while we're registered: boxed so it doesn't move.
    _params: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
}

impl Watch {
    fn start() -> Option<Self> {
        let params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
            Callback: Some(on_change),
            Context: std::ptr::null_mut(),
        });
        let mut handle = std::ptr::null_mut();
        let failed = unsafe {
            PowerSettingRegisterNotification(
                &GUID_VIDEO_CURRENT_MONITOR_BRIGHTNESS,
                DEVICE_NOTIFY_CALLBACK,
                HANDLE(&*params as *const _ as *mut _),
                &mut handle,
            )
        };
        if failed.is_err() {
            eprintln!("brightness: can't watch it ({failed:?})");
            return None;
        }
        Some(Self {
            handle: HPOWERNOTIFY(handle as isize),
            _params: params,
        })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = PowerSettingUnregisterNotification(self.handle);
        }
    }
}

/// Windows calls this (on its own thread) with the new brightness.
unsafe extern "system" fn on_change(
    _context: *const core::ffi::c_void,
    kind: u32,
    setting: *const core::ffi::c_void,
) -> u32 {
    let setting = setting as *const POWERBROADCAST_SETTING;
    if kind == PBT_POWERSETTINGCHANGE && !setting.is_null() {
        unsafe {
            if (*setting).DataLength >= 4 {
                // The data is a u32 percentage, right after the header (maybe unaligned).
                let data = (&raw const (*setting).Data) as *const u32;
                LEVEL.store(data.read_unaligned().min(100) as i32, Ordering::SeqCst);
                wake();
            }
        }
    }
    0
}

/// `\\.\LCD`, the laptop panel's display driver; closed when dropped.
struct Lcd(HANDLE);

impl Lcd {
    fn open() -> Option<Self> {
        unsafe {
            CreateFileW(
                w!(r"\\.\LCD"),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .ok()
        .map(Self)
    }

    /// The current level (percent), if the driver supports brightness.
    fn level(&self) -> Option<u32> {
        let mut data = [0u8; 3];
        unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_QUERY,
                None,
                0,
                Some(data.as_mut_ptr().cast()),
                data.len() as u32,
                None,
                None,
            )
        }
        .ok()?;
        // AC and battery levels; ours sets both alike. Take the brighter (the one in use when
        // they differ is the power source's — rarely worth a power-status read here).
        Some(u32::from(data[1].max(data[2])).min(100))
    }

    fn set(&self, percent: u32) -> bool {
        let level = percent.min(100) as u8;
        let data = [BOTH, level, level];
        unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_SET,
                Some(data.as_ptr().cast()),
                data.len() as u32,
                None,
                0,
                None,
                None,
            )
        }
        .is_ok()
    }
}

impl Drop for Lcd {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// `percent` moved `notches` steps, on the 5 % grid, within 0..=100.
fn stepped(percent: u32, notches: i32) -> u32 {
    let at = (percent as f32 / STEP as f32).round() as i32 + notches;
    (at * STEP).clamp(0, 100) as u32
}

impl Widget for Brightness {
    fn every(&self) -> Duration {
        // Windows tells us about changes (`on_wake`); this is only a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        if self.watch.is_none() {
            self.watch = Watch::start();
            // The first reading, straight from the driver (Windows only calls on changes).
            if let Some(level) = Lcd::open().and_then(|lcd| lcd.level()) {
                LEVEL.store(level as i32, Ordering::SeqCst);
            }
        }
        let now = u32::try_from(LEVEL.load(Ordering::SeqCst)).ok();
        std::mem::replace(&mut self.shown, now) != now
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        canvas.level(SUN, self.shown, false, rect);
    }

    fn scroll(&mut self, notches: i32) -> bool {
        let Some(current) = self.shown else {
            return false; // can't be changed here
        };
        let want = stepped(current, notches);
        if want == current || !Lcd::open().is_some_and(|lcd| lcd.set(want)) {
            return false;
        }
        LEVEL.store(want as i32, Ordering::SeqCst);
        self.update() // show it now, not when Windows' notice arrives
    }

    /// The sun and the number (no level ring in the bar); dim where it can't be changed.
    fn compact(&self) -> Vec<super::Piece> {
        let tone = (
            crate::theme::Role::Ink,
            if self.shown.is_some() { 0.9 } else { 0.35 },
        );
        vec![
            super::Piece::new(SUN, super::Text::Icon, 16.0).tinted(tone),
            super::Piece::new(super::percent(self.shown), super::Text::Value, 32.0).tinted(tone),
        ]
    }

    fn click(&self, _x: f32) -> Option<Action> {
        Some(Action::Launch {
            target: "ms-settings:display".into(),
            args: String::new(),
        })
    }

    fn hover(&self) -> Option<String> {
        Some(match self.shown {
            Some(p) => format!("Brightness {p}%{}", super::SCROLL_HINT),
            None => "Brightness can't be changed on this display".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_5_percent_on_the_grid() {
        assert_eq!(stepped(80, 1), 85);
        assert_eq!(stepped(80, -2), 70);
        assert_eq!(
            stepped(83, 1),
            90,
            "83 is on its way to 85: one notch more = 90"
        );
        assert_eq!(stepped(98, 3), 100);
        assert_eq!(stepped(3, -1), 0);
    }

    #[test]
    fn hover_says_the_level() {
        let b = |shown| Brightness { watch: None, shown }.hover();
        assert_eq!(
            b(Some(80)).as_deref(),
            Some("Brightness 80% · scroll to change")
        );
        assert!(b(None).unwrap().contains("can't be changed"));
    }
}

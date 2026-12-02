//! AppBar: the official Windows API for reserving a screen edge (the real taskbar uses it too).
//!
//! While we're registered, Windows shrinks the "work area" so maximized windows and snapped
//! windows stop at our edge instead of sliding underneath the dock.
//!
//! Rule: every `register` must be matched by `unregister` before the window dies, otherwise the
//! reserved strip can stay stuck until Explorer notices.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_TOP, ABM_ACTIVATE, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABM_WINDOWPOSCHANGED, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// The message Windows sends us when something affects our edge (taskbar moved, another
/// appbar appeared, a fullscreen app started...). `WM_APP + n` is a range reserved for apps.
pub const CALLBACK_MSG: u32 = WM_APP + 1;

/// Start every request with a correctly sized, zeroed APPBARDATA for our window.
fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        ..Default::default()
    }
}

/// Tell Windows this window is an appbar. Returns false if Windows refused.
pub fn register(hwnd: HWND) -> bool {
    let mut abd = data(hwnd);
    abd.uCallbackMessage = CALLBACK_MSG;
    unsafe { SHAppBarMessage(ABM_NEW, &mut abd) != 0 }
}

/// Give the reserved strip back. Safe to call more than once.
pub fn unregister(hwnd: HWND) {
    let mut abd = data(hwnd);
    unsafe { SHAppBarMessage(ABM_REMOVE, &mut abd) };
}

/// The strip `reserve_bottom` asks for, without asking: `height` physical pixels along the
/// bottom of our monitor. For the first frame, before the taskbar has stepped aside (cold
/// start): asking then would get a strip above it, and the dock would jump down once it's gone.
pub fn bottom_strip(hwnd: HWND, height: i32) -> RECT {
    let monitor = monitor_rect(hwnd);
    RECT {
        top: monitor.bottom - height,
        ..monitor
    }
}

/// Reserve a strip `height` physical pixels tall along the bottom of our monitor.
/// Returns the strip Windows actually granted (e.g. it sits above the real taskbar while that
/// is still visible).
pub fn reserve_bottom(hwnd: HWND, height: i32) -> RECT {
    let monitor = monitor_rect(hwnd);
    let mut abd = data(hwnd);
    abd.uEdge = ABE_BOTTOM;
    abd.rc = RECT {
        left: monitor.left,
        right: monitor.right,
        top: monitor.bottom - height,
        bottom: monitor.bottom,
    };
    unsafe {
        // 1) "I'd like this rect" → Windows adjusts it to avoid other appbars.
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        // 2) Keep our height on whatever bottom edge we were given, then claim it.
        abd.rc.top = abd.rc.bottom - height;
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    abd.rc
}

/// The top bar (8.0a): reserve a strip `height` physical pixels tall along the top of the
/// primary monitor (the dock's; per-monitor bars are 8.1). Returns the strip Windows granted.
pub fn reserve_top(hwnd: HWND, height: i32) -> RECT {
    let monitor = primary_rect();
    let mut abd = data(hwnd);
    abd.uEdge = ABE_TOP;
    abd.rc = RECT {
        bottom: monitor.top + height,
        ..monitor
    };
    unsafe {
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        // Keep our height under whatever top edge we were given, then claim it.
        abd.rc.bottom = abd.rc.top + height;
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    abd.rc
}

/// The primary monitor's bounds (the top bar's monitor, before it has a place of its own).
fn primary_rect() -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcMonitor
}

/// Keep being an appbar (for the fullscreen and edge notifications) but reserve nothing, so
/// maximized windows get the whole screen (7.1b: Dodge windows / Auto-hide).
pub fn reserve_nothing(hwnd: HWND) {
    let monitor = monitor_rect(hwnd);
    let mut abd = data(hwnd);
    abd.uEdge = ABE_BOTTOM;
    abd.rc = RECT {
        top: monitor.bottom,
        ..monitor
    };
    unsafe { SHAppBarMessage(ABM_SETPOS, &mut abd) };
}

/// Windows asks appbars to report when they move or get activated.
pub fn notify_moved(hwnd: HWND) {
    unsafe { SHAppBarMessage(ABM_WINDOWPOSCHANGED, &mut data(hwnd)) };
}

pub fn notify_activated(hwnd: HWND) {
    unsafe { SHAppBarMessage(ABM_ACTIVATE, &mut data(hwnd)) };
}

/// Full bounds of the monitor the window is on (primary monitor if unsure).
fn monitor_rect(hwnd: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
        let _ = GetMonitorInfoW(monitor, &mut info);
    }
    info.rcMonitor
}

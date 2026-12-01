//! Fullscreen detection (3.5): when a game, a fullscreen video or a browser in F11 is in front
//! on the dock's monitor, the dock steps aside (the app hides it), like the Windows taskbar.
//!
//! Windows tells appbars about fullscreen apps (`ABN_FULLSCREENAPP`), but we only use that as a
//! *nudge to look*, and decide ourselves with one simple rule: **the focused window covers the
//! whole monitor**. Why not trust the notification: with the taskbar hidden, a dock that wrongly
//! stays hidden would leave the user with no bar at all. Our rule is re-checked on every focus
//! change, so Alt+Tab, the Windows key or closing the game always brings the dock back.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromWindow,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowLongW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, WS_CAPTION,
};

/// Is a fullscreen window in front on the dock's monitor?
pub fn in_front(dock: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() || !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }
        if crate::apps::tracker::is_cloaked(fg) || !counts(fg) {
            return false;
        }
        // A maximized window with a title bar isn't fullscreen. With nothing reserved (7.1b:
        // Dodge windows / Auto-hide) it covers the whole monitor too, but it's a normal app
        // window; games and F11 / video fullscreen have no title bar.
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if IsZoomed(fg).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        // Only the dock's monitor matters (one dock, on the main screen, until 8.1).
        let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if monitor != MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY) {
            return false;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut r = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        covers(&r, &info.rcMonitor)
    }
}

/// Does `window` cover all of `monitor`? A maximized window doesn't: it stops at the work area,
/// above the dock's reserved strip (its invisible resize borders poke out only a few px).
fn covers(window: &RECT, monitor: &RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// Could this window be a fullscreen app? Not ours, and not one of Explorer's own full-screen
/// surfaces: the desktop, Task View, Alt+Tab (the Windows taskbar stays up for those too).
fn counts(hwnd: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }
        let mut shell_pid = 0;
        let shell = GetShellWindow();
        if !shell.is_invalid() {
            GetWindowThreadProcessId(shell, Some(&mut shell_pid));
        }
        if pid == shell_pid {
            return false;
        }
        // Belt and braces, should the desktop ever be hosted outside the shell's process.
        let mut class = [0u16; 32];
        let n = GetClassNameW(hwnd, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        !matches!(class.as_str(), "Progman" | "WorkerW")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn fullscreen_covers_the_monitor_but_maximized_does_not() {
        let monitor = rect(0, 0, 1920, 1080);
        assert!(covers(&rect(0, 0, 1920, 1080), &monitor)); // borderless fullscreen
        assert!(covers(&rect(-8, -8, 1928, 1088), &monitor)); // bigger than the screen
        // Maximized: invisible 8 px borders outside, but its bottom is the work area's (above
        // the dock's 70 px strip at 125 %).
        assert!(!covers(&rect(-8, -8, 1928, 1018), &monitor));
        // Fullscreen on the monitor to the right.
        assert!(!covers(&rect(1920, 0, 3840, 1080), &monitor));
    }
}

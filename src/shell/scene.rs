//! What's on screen, for the dock's look per state (3.7b; the looks themselves are look.rs).
//!
//! Worked out from scratch each time (a few Win32 calls per tracked window, microseconds), on
//! the events that can change it: focus moves, windows open / close / minimize / restore,
//! a window drag ends, and, only while a "Maximized window" look is set, window moves (that
//! event fires a lot, see app/events.rs `watch_locations`).

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextW, IsIconic, IsWindowVisible, IsZoomed,
};

use crate::apps::tracker::{self, Tracker};
use crate::render::look::Scene;

/// Look at the screen. `dock` = our window (its monitor is the one that counts).
pub fn now(tracker: &Tracker, dock: HWND) -> Scene {
    let monitor = unsafe { MonitorFromWindow(dock, MONITOR_DEFAULTTOPRIMARY) };
    let mut scene = Scene {
        start_search: tracker.start_open,
        task_view: task_view_open(),
        ..Default::default()
    };
    for w in &tracker.windows {
        unsafe {
            // Tracked windows were visible and not cloaked at the last scan; check again, the
            // scan may be a moment old.
            if !IsWindowVisible(w.hwnd).as_bool()
                || IsIconic(w.hwnd).as_bool()
                || tracker::is_cloaked(w.hwnd)
                || MonitorFromWindow(w.hwnd, MONITOR_DEFAULTTOPRIMARY) != monitor
            {
                continue;
            }
            scene.window_open = true;
            scene.maximized |= IsZoomed(w.hwnd).as_bool();
        }
    }
    scene
}

/// Task View (Win+Tab) has the focus. On Windows 11 it's one of Explorer's XAML host windows;
/// Alt+Tab is the same kind of window titled differently ("Task Switching"), so check the
/// title too. (The title is translated on non-English Windows: revisit in 8.4's edge-case pass.)
fn task_view_open() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return false;
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(fg, &mut class) as usize;
        if String::from_utf16_lossy(&class[..n]) != "XamlExplorerHostIslandWindow" {
            return false;
        }
        let mut title = [0u16; 64];
        let n = GetWindowTextW(fg, &mut title) as usize;
        String::from_utf16_lossy(&title[..n]) == "Task View"
    }
}

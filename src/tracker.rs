//! Tracks the "real" app windows: the ones a taskbar shows a button for.
//!
//! Events tell us *when* to look, a scan tells us *what* is there:
//!  - `RegisterShellHookWindow` makes Windows send our window a "SHELLHOOK" message whenever a
//!    top-level window is created, destroyed, activated, retitled, flashes, ...
//!  - on each one we re-scan with `EnumWindows` and filter (well under a millisecond for a few
//!    hundred windows). Re-scanning instead of patching the list per event means we can't drift
//!    out of sync when an event is missed or arrives out of order.
//!
//! Nothing runs while idle: no polling, no timers.

use std::ffi::c_void;
use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR, w};

pub struct AppWindow {
    pub hwnd: HWND,
    /// Executable file name, e.g. `notepad.exe` (empty if we may not ask).
    pub exe: String,
    pub title: String,
}

pub struct Tracker {
    /// In first-seen order (new windows go on the end, like taskbar buttons).
    pub windows: Vec<AppWindow>,
    /// The tracked window that has focus, if any.
    pub foreground: Option<HWND>,
}

/// ID of the "SHELLHOOK" message (registered messages get their number at runtime).
pub fn shell_hook_msg() -> u32 {
    unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) }
}

impl Tracker {
    /// Start receiving shell-hook messages on `host` and take the first snapshot.
    pub fn new(host: HWND) -> Self {
        unsafe {
            let _ = RegisterShellHookWindow(host);
        }
        let mut tracker = Self {
            windows: Vec::new(),
            foreground: None,
        };
        tracker.sync();
        tracker
    }

    /// Re-scan. Returns true if anything visible changed (so the caller knows to redraw).
    pub fn sync(&mut self) -> bool {
        let found = scan();
        let mut changed = false;

        // Closed (or now hidden/cloaked) windows drop out; the rest keep their order.
        let before = self.windows.len();
        self.windows.retain(|w| found.contains(&w.hwnd));
        changed |= self.windows.len() != before;

        for hwnd in found {
            let title = title(hwnd);
            // `iter_mut().find` = "give me a mutable reference to the first match, if any".
            match self.windows.iter_mut().find(|w| w.hwnd == hwnd) {
                Some(known) => {
                    if known.title != title {
                        known.title = title;
                        changed = true;
                    }
                }
                None => {
                    self.windows.push(AppWindow {
                        hwnd,
                        exe: exe_name(hwnd),
                        title,
                    });
                    changed = true;
                }
            }
        }

        let foreground = self.find_foreground();
        changed |= foreground != self.foreground;
        self.foreground = foreground;
        changed
    }

    /// The focused window, mapped to its tracked top-level window: when a dialog has focus,
    /// the app that owns it counts as focused (that's how taskbars highlight it).
    fn find_foreground(&self) -> Option<HWND> {
        let tracked = |h: HWND| self.windows.iter().any(|w| w.hwnd == h);
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_invalid() {
                return None;
            }
            if tracked(fg) {
                return Some(fg);
            }
            let root = GetAncestor(fg, GA_ROOTOWNER);
            tracked(root).then_some(root)
        }
    }
}

/// All current top-level windows that pass `is_app_window`, in z-order.
fn scan() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // EnumWindows calls `collect` once per top-level window. We pass a pointer to our Vec
    // through the LPARAM so the callback can fill it.
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut found as *mut Vec<HWND> as isize));
    }
    found
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // Turn the LPARAM back into the `&mut Vec` it came from (valid: `scan` is still running).
    let found = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    if is_app_window(hwnd) {
        found.push(hwnd);
    }
    true.into() // keep enumerating
}

/// Alt+Tab-style rules for "does this window get a taskbar button?".
fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has = |style: WINDOW_EX_STYLE| ex & style.0 != 0;
        // An app can force a button with WS_EX_APPWINDOW, even for owned/tool windows.
        if !has(WS_EX_APPWINDOW) {
            // Owned windows (dialogs, palettes) live under their owner's button.
            let owned = GetWindow(hwnd, GW_OWNER).is_ok();
            if owned || has(WS_EX_TOOLWINDOW) || has(WS_EX_NOACTIVATE) {
                return false;
            }
        }
        // The desktop ("Program Manager") passes every rule above. Untitled windows are
        // almost always invisible helpers.
        class_name(hwnd) != "Progman" && !title(hwnd).is_empty()
    }
}

/// "Cloaked" = DWM keeps the window alive but doesn't show it: windows on other virtual
/// desktops, Store apps that are suspended or still starting up.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        )
    };
    ok.is_ok() && cloaked != 0
}

/// Window title. `InternalGetWindowText` never sends a message to the window, so a frozen
/// app can't freeze us (`GetWindowTextLength` can).
fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { InternalGetWindowText(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

/// The window's executable file name. "Limited information" access works even for most
/// elevated (admin) processes.
fn exe_name(hwnd: HWND) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        if ok.is_err() {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or(path)
    }
}

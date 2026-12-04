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

use std::cell::OnceCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR, w};

#[derive(Clone)]
pub struct AppWindow {
    pub hwnd: HWND,
    /// Full path of the executable (empty if we may not ask).
    pub exe_path: String,
    /// Which app this window belongs to; windows with the same ID share one dock icon.
    /// See `app_id`.
    pub app_id: String,
    pub title: String,
}

impl AppWindow {
    /// Just the file name, e.g. `notepad.exe`.
    pub fn exe_name(&self) -> &str {
        self.exe_path.rsplit('\\').next().unwrap_or(&self.exe_path)
    }
}

pub struct Tracker {
    /// In first-seen order (new windows go on the end, like taskbar buttons).
    pub windows: Vec<AppWindow>,
    /// The tracked window that has focus, if any.
    pub foreground: Option<HWND>,
    /// Windows' Start menu is open (it has the focus). The dock lights up its Start button.
    pub start_open: bool,
    /// The raw foreground window at the last sync, so the Start check (which asks the
    /// window's process for its exe) only runs when focus actually moved.
    last_raw_foreground: HWND,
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
            start_open: false,
            last_raw_foreground: HWND::default(),
        };
        tracker.sync();
        tracker
    }

    /// A tracker with these windows, no focus, nothing scanned (unit tests).
    #[cfg(test)]
    pub fn fake(windows: Vec<AppWindow>) -> Self {
        Self {
            windows,
            foreground: None,
            start_open: false,
            last_raw_foreground: HWND::default(),
        }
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
                    // Re-checked every time: some apps (browsers, Electron) set their ID only
                    // after the window first appears.
                    let id = app_id(hwnd, &known.exe_path);
                    if known.app_id != id {
                        known.app_id = id;
                        changed = true;
                    }
                }
                None => {
                    let exe_path = exe_path(hwnd);
                    self.windows.push(AppWindow {
                        hwnd,
                        app_id: app_id(hwnd, &exe_path),
                        exe_path,
                        title,
                    });
                    changed = true;
                }
            }
        }

        let foreground = self.find_foreground();
        changed |= foreground != self.foreground;
        self.foreground = foreground;

        let raw = unsafe { GetForegroundWindow() };
        if raw != self.last_raw_foreground {
            self.last_raw_foreground = raw;
            let start_open = is_start_menu(raw);
            changed |= start_open != self.start_open;
            self.start_open = start_open;
        }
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
            // One of our own windows (the dock while its right-click menu is open, 2.6):
            // the app that had focus still counts as focused, so its pill doesn't flicker.
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == std::process::id() {
                return self.foreground.filter(|&h| tracked(h));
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
pub fn is_app_window(hwnd: HWND) -> bool {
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
pub fn is_cloaked(hwnd: HWND) -> bool {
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

/// Still alive but out of sight on another virtual desktop (or suspended): it left the dock
/// without closing (6.5: no smoke puff for it, and none when it comes back).
///
/// 8.4: a Store app being closed is cloaked just the same for a moment (Calculator: cloak
/// "by the shell", as for another desktop, ~20 ms before it's hidden and destroyed), so every
/// Store app closed without its puff. It's still on this desktop, though: ask Windows.
pub fn is_parked(hwnd: HWND) -> bool {
    let visible = unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() };
    visible && is_cloaked(hwnd) && on_current_desktop(hwnd) != Some(true)
}

thread_local! {
    /// Windows' virtual desktop manager (documented COM), made on first use; `None` if that
    /// failed. Per thread: COM objects belong to the thread (apartment) that made them.
    static DESKTOPS: OnceCell<Option<IVirtualDesktopManager>> = const { OnceCell::new() };
}

/// Is `hwnd` on the virtual desktop shown now? `None` = can't tell.
fn on_current_desktop(hwnd: HWND) -> Option<bool> {
    DESKTOPS.with(|d| {
        let manager = d
            .get_or_init(|| unsafe {
                CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER).ok()
            })
            .as_ref()?;
        let here = unsafe { manager.IsWindowOnCurrentVirtualDesktop(hwnd) }.ok()?;
        Some(here.as_bool())
    })
}

/// Does the window still exist?
pub fn exists(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

/// Window title. `InternalGetWindowText` never sends a message to the window, so a frozen
/// app can't freeze us (`GetWindowTextLength` can).
pub fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { InternalGetWindowText(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..len])
}

/// Full path of the window's executable. "Limited information" access works even for most
/// elevated (admin) processes.
/// Is `hwnd` Windows' Start menu? It's a `Windows.UI.Core.CoreWindow` — a class shared with
/// notifications and other shell surfaces, so we go by the exe: StartMenuExperienceHost.exe on
/// older Windows 11 builds; on newer ones (found in 3.1 on build 26300) Start and Search are
/// one panel hosted by SearchHost.exe, both titled "Search" — so Search counts as "Start
/// open" too. (Telling them apart is left for 3.7's per-state looks.)
pub fn is_start_menu(hwnd: HWND) -> bool {
    if hwnd.is_invalid() {
        return false;
    }
    let exe = exe_path(hwnd).to_lowercase();
    exe.ends_with(r"\startmenuexperiencehost.exe") || exe.ends_with(r"\searchhost.exe")
}

/// Is the Start menu open right now?
pub fn start_menu_open() -> bool {
    is_start_menu(unsafe { GetForegroundWindow() })
}

fn exe_path(hwnd: HWND) -> String {
    unsafe {
        let Ok(process) = open_process(hwnd) else {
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
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

/// The window's app identity — the same thing Windows uses to group taskbar buttons
/// (AppUserModelID, "AUMID"), checked in the order the shell does:
///  1. set on the window itself (Store apps' frame windows, browsers' per-profile windows...)
///  2. set on the whole process (packaged apps, e.g. the new Notepad)
///  3. otherwise: the exe path, lowercased (that's what Windows derives an implicit ID from)
fn app_id(hwnd: HWND, exe_path: &str) -> String {
    window_aumid(hwnd)
        .or_else(|| process_aumid(hwnd))
        .unwrap_or_else(|| exe_path.to_lowercase())
}

fn window_aumid(hwnd: HWND) -> Option<String> {
    // A property store is the shell's key → value bag; this one is attached to the window.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(hwnd) }.ok()?;
    aumid_property(&store)
}

/// Read the AppUserModelID from a property store (a window's, or a shortcut's).
pub fn aumid_property(store: &IPropertyStore) -> Option<String> {
    unsafe {
        let mut value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        // PROPVARIANT is a raw C "any type" value with no automatic cleanup: convert it to a
        // string, then free both the string and the value ourselves.
        let id = PropVariantToStringAlloc(&value).ok().map(|text| {
            let id = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as *const c_void));
            id
        });
        let _ = PropVariantClear(&mut value);
        id.filter(|id| !id.is_empty())
    }
}

/// True if an app ID is just an exe path (the window had no real AppUserModelID).
pub fn is_path_id(app_id: &str) -> bool {
    app_id.contains('\\')
}

fn process_aumid(hwnd: HWND) -> Option<String> {
    unsafe {
        let process = open_process(hwnd).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let err = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buf.as_mut_ptr())));
        let _ = CloseHandle(process);
        // Win32 error code 0 = success; anything else means "not a packaged app".
        (err.0 == 0 && len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
    }
}

fn open_process(hwnd: HWND) -> windows::core::Result<HANDLE> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
    }
}

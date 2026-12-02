//! The real Windows taskbar: get it out of the way while Kiradock runs, and always put it back.
//!
//! Two modes:
//!  - `Hidden` (default): auto-hide *and* hide the taskbar windows outright. Every exit path
//!    must call `restore`; the panic hook and the watchdog (1.4) cover crashes.
//!  - `AutoHide` (`--auto-hide-taskbar`): only flip on Windows' own "automatically hide the
//!    taskbar" setting. Survives even a total kill (taskbar reachable at the screen edge), but
//!    Windows slides the taskbar up over the dock whenever it gets focus — e.g. after closing
//!    Search or the last window (found in 1.9). Hence not the default.
//!
//! The user's original setting is written to a small file *before* we change anything. If that
//! file still exists when we start, the previous run died without restoring — the file, not the
//! live setting (which is our leftover auto-hide), holds the user's real choice.
//!
//! State lives in atomics so `restore` can be called from any thread (console handler today,
//! panic hook / watchdog in 1.4) and runs at most once.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::{
    ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_SHOW, FindWindowExW, FindWindowW, GetClassNameW, GetWindowThreadProcessId,
    OBJID_WINDOW, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNA, ShowWindow, WINEVENT_OUTOFCONTEXT,
};
use windows::core::w;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    AutoHide,
    Hidden,
}

/// True while we have changed the taskbar and owe the user a restore.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// The user's original ABM_GETSTATE flags (auto-hide / always-on-top bits).
static ORIGINAL: AtomicU32 = AtomicU32::new(0);
/// Whether we also hid the taskbar windows (`Mode::Hidden`).
static HIDE_WINDOWS: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// `Mode::Hidden` only: our "a window in Explorer was shown" hook (see `watch_explorer`).
    /// A hook must be removed by the thread that installed it, hence thread-local.
    static SHOW_HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
}

/// Remember the user's setting, then get the taskbar out of the way.
pub fn take_over(mode: Mode) {
    let original = match read_saved() {
        Some(saved) => {
            println!(
                "Previous run didn't restore the taskbar; using saved setting {:#x}.",
                saved.state
            );
            saved.state
        }
        None => get_state(),
    };
    // (Re)write the file with *our* process ID as owner, so only our watchdog acts on it.
    if let Err(e) = save(original) {
        // Not fatal: we still restore from memory on a normal exit.
        eprintln!("couldn't save taskbar setting ({e}); restore relies on a clean exit");
    }
    ORIGINAL.store(original, Ordering::SeqCst);
    HIDE_WINDOWS.store(mode == Mode::Hidden, Ordering::SeqCst);
    ACTIVE.store(true, Ordering::SeqCst);
    apply();
}

/// (Re-)apply our changes. Also called after Explorer restarts, because a fresh taskbar
/// starts out visible. Call on the UI thread (the hook's events arrive via its message loop).
pub fn apply() {
    if !ACTIVE.load(Ordering::SeqCst) {
        return;
    }
    set_state(ORIGINAL.load(Ordering::SeqCst) | ABS_AUTOHIDE);
    if HIDE_WINDOWS.load(Ordering::SeqCst) {
        show_taskbars(SW_HIDE);
        watch_explorer();
    }
}

/// Have we taken the taskbar over (and not restored it yet)?
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Switch between hiding the taskbar windows and only auto-hiding them, while taken over
/// (7.2: changed in Settings). Auto-hide stays on either way; the user's setting is still saved.
pub fn switch(mode: Mode) {
    let hide = mode == Mode::Hidden;
    if !active() || HIDE_WINDOWS.swap(hide, Ordering::SeqCst) == hide {
        return;
    }
    if hide {
        apply();
    } else {
        if let Some(hook) = SHOW_HOOK.take() {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
        show_taskbars(SW_SHOWNA);
    }
}

/// Put everything back the way the user had it. Safe to call many times, from any thread:
/// `swap` flips ACTIVE to false and tells us whether it was true, atomically, so only the
/// first caller does the work.
pub fn restore() {
    if !ACTIVE.swap(false, Ordering::SeqCst) {
        return;
    }
    // Only finds the hook on the UI thread; elsewhere the hook stays until the process exits,
    // harmlessly: its callback does nothing once ACTIVE is false.
    if let Some(hook) = SHOW_HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(hook);
        }
    }
    if HIDE_WINDOWS.load(Ordering::SeqCst) {
        show_taskbars(SW_SHOWNA);
    }
    set_state(ORIGINAL.load(Ordering::SeqCst));
    // Delete the file only if it's still ours (another Kiradock may have taken it over).
    if read_saved().is_some_and(|s| s.owner == Some(std::process::id())) {
        delete_saved();
    }
}

/// Escape hatch for `kiradock --restore-taskbar`: undo a previous run that died.
/// Returns false if there was nothing saved (taskbar windows are re-shown either way).
pub fn restore_saved() -> bool {
    show_taskbars(SW_SHOWNA);
    restore_leftover(None)
}

/// Restore from the saved-setting file, if there is one — used once a dock has died (a clean
/// exit deletes the file). With `owner`, only a file written by that process counts: a
/// watchdog must never act on a file belonging to a *different*, still-running Kiradock
/// (found in 1.9: a slow-exiting dock's watchdog "restored" the next dock's file mid-run, and
/// when that dock was then killed, its own watchdog found nothing to restore).
/// Returns whether it restored anything.
pub fn restore_leftover(owner: Option<u32>) -> bool {
    let Some(saved) = read_saved() else {
        return false;
    };
    if owner.is_some() && saved.owner != owner {
        return false;
    }
    show_taskbars(SW_SHOWNA); // in case it died in hide-completely mode
    set_state(saved.state);
    delete_saved();
    true
}

// --- Windows calls -------------------------------------------------------------------------

/// The primary taskbar window (absent briefly while Explorer restarts).
fn primary_taskbar() -> Option<HWND> {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), None).ok() }
}

/// Read the taskbar's auto-hide / always-on-top flags.
fn get_state() -> u32 {
    let mut abd = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: primary_taskbar().unwrap_or_default(),
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32 }
}

/// Change the taskbar's flags — same effect as the toggle in Settings → Taskbar behaviors.
fn set_state(state: u32) {
    let mut abd = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: primary_taskbar().unwrap_or_default(),
        lParam: LPARAM(state as isize),
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut abd) };
}

/// Show or hide every taskbar: the primary one plus one per extra monitor.
fn show_taskbars(cmd: SHOW_WINDOW_CMD) {
    unsafe {
        if let Some(hwnd) = primary_taskbar() {
            let _ = ShowWindow(hwnd, cmd);
        }
        // FindWindowExW walks top-level windows of a class, starting after `prev`.
        let mut prev = None;
        while let Ok(hwnd) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), None) {
            let _ = ShowWindow(hwnd, cmd);
            prev = Some(hwnd);
        }
    }
}

// --- Keeping it hidden (Mode::Hidden) ------------------------------------------------------

/// Explorer re-shows the taskbar on its own — e.g. ~300 ms after the auto-hide switch, as it
/// re-lays itself out. A WinEvent hook gets us a callback whenever any window in Explorer's
/// process becomes visible, and we hide it again if it's a taskbar.
///
/// "Out of context" = Windows queues the events to our thread's message loop (no DLL injected
/// into Explorer). Filtered to Explorer's process ID and one event type, so it's quiet: it only
/// fires when Explorer shows a window. Explorer gets a new process ID when it restarts, so
/// `apply` re-installs the hook after TaskbarCreated.
fn watch_explorer() {
    let Some(taskbar) = primary_taskbar() else {
        return;
    };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(taskbar, Some(&mut pid)) };
    if let Some(old) = SHOW_HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(old);
        }
    }
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(on_explorer_show),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    if !hook.is_invalid() {
        SHOW_HOOK.set(Some(hook));
    }
}

unsafe extern "system" fn on_explorer_show(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Events also fire for parts *inside* windows (buttons, menus); we want whole windows.
    if id_object != OBJID_WINDOW.0 || !ACTIVE.load(Ordering::SeqCst) {
        return;
    }
    let mut buf = [0u16; 32];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    let class = String::from_utf16_lossy(&buf[..len]);
    if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

// --- Saved-setting file --------------------------------------------------------------------

/// `%LOCALAPPDATA%\Kiradock\taskbar-state.txt`
fn state_file_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(
        PathBuf::from(base)
            .join("Kiradock")
            .join("taskbar-state.txt"),
    )
}

/// Contents of the saved-setting file: the user's original taskbar flags, and the process ID
/// of the Kiradock that wrote it. Format: `<state> <pid>` (older files: just `<state>`).
struct Saved {
    state: u32,
    owner: Option<u32>,
}

fn read_saved() -> Option<Saved> {
    let text = std::fs::read_to_string(state_file_path()?).ok()?;
    let mut parts = text.split_whitespace();
    let state = parts.next()?.parse().ok()?;
    let owner = parts.next().and_then(|p| p.parse().ok());
    Some(Saved { state, owner })
}

fn save(state: u32) -> std::io::Result<()> {
    let path = state_file_path().ok_or(std::io::ErrorKind::NotFound)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, format!("{state} {}", std::process::id()))
}

fn delete_saved() {
    if let Some(path) = state_file_path() {
        let _ = std::fs::remove_file(path);
    }
}

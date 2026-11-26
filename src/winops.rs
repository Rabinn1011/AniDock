//! Doing things to other apps' windows: focus, restore, minimize.
//!
//! Windows limits who may change the foreground window (so apps can't steal focus). A process
//! may do it when it received the last input event — which we just did: the click on our
//! icon. That's why these are only called straight from a click.
//!
//! `ShowWindowAsync` instead of `ShowWindow`: the plain version waits for the other app to
//! respond, so a frozen app would freeze the dock. The async one just posts the request.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, GW_HWNDNEXT, GetForegroundWindow, GetShellWindow,
    GetWindow, IsIconic, SW_RESTORE, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL, SetForegroundWindow,
    ShowWindowAsync,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::tracker::is_app_window;

/// Something a click asks us to do. The dock decides *what* while it looks at its state;
/// `perform` does it afterwards. Keeping the two apart matters: some of these calls (launching)
/// run a message loop inside, which can deliver new messages to the dock mid-call — so they
/// must never run while the dock's state is borrowed.
#[derive(Debug)]
pub enum Action {
    Activate(HWND),
    Minimize(HWND),
    Launch { target: String, args: String },
}

pub fn perform(action: Action) {
    match action {
        Action::Activate(hwnd) => activate(hwnd),
        Action::Minimize(hwnd) => minimize(hwnd),
        Action::Launch { target, args } => launch(&target, &args),
    }
}

/// Bring `hwnd` to the front, restoring it first if it's minimized.
pub fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if !SetForegroundWindow(hwnd).as_bool() {
            eprintln!("SetForegroundWindow refused for {:?}", hwnd.0);
        }
    }
}

/// Minimize `hwnd` (with the normal minimize animation).
///
/// Who gets focus next: left to itself, Windows activates "the next window" — and when no
/// other app window is open, that's the taskbar. An auto-hidden taskbar that gets activated
/// slides up over the dock (found in the 1.9 tests: the next click hit its Search button).
/// So when minimizing the focused window we pick the successor ourselves — the next app
/// window down the stack, else the desktop — and minimize without changing activation.
pub fn minimize(hwnd: HWND) {
    unsafe {
        if GetForegroundWindow() == hwnd {
            let next = next_app_window(hwnd).unwrap_or_else(|| GetShellWindow());
            let _ = SetForegroundWindow(next);
        }
        let _ = ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
    }
}

/// The first app window below `hwnd` in the z-order (front-to-back stacking) that isn't
/// minimized.
fn next_app_window(hwnd: HWND) -> Option<HWND> {
    let mut h = hwnd;
    loop {
        // GW_HWNDNEXT = the window just below in the z-order; Err once we reach the bottom.
        h = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok()?;
        if is_app_window(h) && !unsafe { IsIconic(h) }.as_bool() {
            return Some(h);
        }
    }
}

/// Start a program, shortcut, or `shell:AppsFolder\<AppUserModelID>` — whatever Explorer's
/// "open" would do with it.
pub fn launch(target: &str, args: &str) {
    unsafe {
        // We just got the click, so we may hand focus on: let the new app's window come to
        // the front instead of opening behind the current one.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let args = (!args.is_empty()).then(|| HSTRING::from(args));
        let result = ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        // ShellExecute's odd convention: values above 32 mean success.
        if result.0 as usize <= 32 {
            eprintln!("launch failed ({}) for {target}", result.0 as usize);
        }
    }
}

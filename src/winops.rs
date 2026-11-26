//! Doing things to other apps' windows: focus, restore, minimize.
//!
//! Windows limits who may change the foreground window (so apps can't steal focus). A process
//! may do it when it received the last input event — which we just did: the click on our
//! icon. That's why these are only called straight from a click.
//!
//! `ShowWindowAsync` instead of `ShowWindow`: the plain version waits for the other app to
//! respond, so a frozen app would freeze the dock. The async one just posts the request.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IsIconic, SW_MINIMIZE, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
};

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
pub fn minimize(hwnd: HWND) {
    unsafe {
        let _ = ShowWindowAsync(hwnd, SW_MINIMIZE);
    }
}

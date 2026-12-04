//! Edge reveal (7.1b): while the dock has slid away (Dodge windows / Auto-hide), an invisible
//! strip along the very bottom of the screen notices the mouse arriving there and tells the
//! dock, which comes back if the mouse is still at the edge a moment later.
//!
//! Like the edge guard: no redirection bitmap and nothing drawn, so it's see-through, but it
//! still catches the mouse (hit-testing uses the window's rectangle, not its pixels). Topmost,
//! so it's above maximized windows. It exists only while the dock is away; it costs nothing
//! while idle (Windows sends it a message only when the mouse moves over it).

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// Posted to the dock when the mouse moves onto the strip.
pub const MOUSE_MSG: u32 = WM_APP + 14;

/// How tall the strip is (physical pixels). Windows' own auto-hide taskbar uses 2.
pub const HEIGHT: i32 = 2;

thread_local! {
    static STRIP: Cell<Option<HWND>> = const { Cell::new(None) };
    static BAR: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// Make the strip if it doesn't exist yet (hidden). `bar` = the dock window, told about the
/// mouse. Call on the UI thread.
fn create(bar: HWND) -> Result<HWND> {
    if let Some(hwnd) = STRIP.get() {
        return Ok(hwnd);
    }
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "EdgeReveal");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class_name,
            wide!(crate::brand::NAME, " edge reveal"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        STRIP.set(Some(hwnd));
        BAR.set(Some(bar));
        Ok(hwnd)
    }
}

/// Show the strip over `rect` (physical px), on top of every other topmost window.
pub fn show(bar: HWND, rect: RECT) {
    match create(bar) {
        Ok(hwnd) => unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        },
        Err(e) => {
            eprintln!("edge reveal strip failed ({e}); the hidden dock can't come back by mouse")
        }
    }
}

/// Take the strip away (the dock is back, or a fullscreen app is in front).
pub fn hide() {
    if let Some(hwnd) = STRIP.get() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                if let Some(bar) = BAR.get() {
                    let _ = PostMessageW(Some(bar), MOUSE_MSG, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            // Asked to close (e.g. .NET's CloseMainWindow picked us): that means "quit the dock",
            // so pass it to the dock, as the edge guard does.
            WM_CLOSE => {
                if let Some(bar) = BAR.get() {
                    let _ = PostMessageW(Some(bar), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

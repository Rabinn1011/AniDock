//! Show-desktop corner (3.1): a thin sliver in the bottom-right corner of the screen, like
//! the one at the end of Windows' own taskbar. Click it to show the desktop; click again to
//! bring the windows back (Windows' own Win+D toggle).
//!
//! Its own tiny window, not part of the dock's: it has to reach the very corner pixel (you
//! fling the mouse into the corner without aiming), and the dock window stops at the bar's
//! bottom edge, a few px above the screen edge.
//!
//! Nearly invisible: a layered window at opacity 1/255 (fully transparent layered windows
//! stop receiving the mouse). On hover it brightens to a faint light strip, so you can see
//! you've found it. No GPU: Windows fills it with the class background colour.

use std::cell::Cell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_D, VK_LWIN,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

use crate::apps::winops;

/// Width of the sliver, logical px (about what Windows' own is).
pub const WIDTH: f32 = 6.0;
/// Opacity at rest (1 = the least that still takes the mouse) and while hovered.
const IDLE_ALPHA: u8 = 1;
const HOVER_ALPHA: u8 = 70;
/// "The mouse left the window" (see app/mod.rs for why it's spelled out).
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static CORNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static BAR: Cell<Option<HWND>> = const { Cell::new(None) };
    static HOVER: Cell<bool> = const { Cell::new(false) };
    /// Hidden while a fullscreen app is in front (3.5); layouts then leave it hidden.
    static ASIDE: Cell<bool> = const { Cell::new(false) };
}

/// Create the (still hidden) corner window. `bar` = the dock window (closing the corner is
/// forwarded to it, as with the edge guard).
pub fn create(bar: HWND) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "Corner");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // A light grey; only visible (faintly) on hover. 0x00BBGGRR.
            hbrBackground: CreateSolidBrush(COLORREF(0x00F0E8E4)),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class_name,
            wide!(crate::brand::NAME, " show desktop"),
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
        SetLayeredWindowAttributes(hwnd, COLORREF(0), IDLE_ALPHA, LWA_ALPHA)?;
        CORNER.set(Some(hwnd));
        BAR.set(Some(bar));
    }
    Ok(())
}

/// Cover `rect` (physical px) and stay on top. Called on every layout.
pub fn place(rect: RECT) {
    if let Some(hwnd) = CORNER.get() {
        let show = if ASIDE.get() {
            SET_WINDOW_POS_FLAGS(0)
        } else {
            SWP_SHOWWINDOW
        };
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | show,
            );
        }
    }
}

/// Hide the corner while a fullscreen app is in front (`true`), show it again after.
pub fn step_aside(aside: bool) {
    ASIDE.set(aside);
    if let Some(hwnd) = CORNER.get() {
        HOVER.set(false);
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), IDLE_ALPHA, LWA_ALPHA);
            if aside {
                let _ = ShowWindow(hwnd, SW_HIDE);
            } else {
                // Back on top: the fullscreen app may have been topmost too.
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
        }
    }
}

fn set_hover(hwnd: HWND, hover: bool) {
    if HOVER.replace(hover) != hover {
        let alpha = if hover { HOVER_ALPHA } else { IDLE_ALPHA };
        unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => {
                if !HOVER.get() {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut tme);
                }
                set_hover(hwnd, true);
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                set_hover(hwnd, false);
                LRESULT(0)
            }
            // On release, like the taskbar's buttons.
            WM_LBUTTONUP => {
                winops::press_keys(&[VK_LWIN, VK_D]);
                LRESULT(0)
            }
            // Asked to close (e.g. .NET's CloseMainWindow picking us): that means "quit
            // the dock", so the taskbar gets restored — pass it to the bar.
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

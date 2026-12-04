//! Edge guard: an invisible strip along the bottom screen edge, used in auto-hide mode
//! (`--auto-hide-taskbar`; not needed in the default hide-completely mode).
//!
//! An auto-hidden taskbar slides up when the mouse touches its 2-3 px sliver at the screen edge,
//! right over our dock (people fling the mouse to the edge when aiming for a dock). Windows only
//! reveals it if the mouse is actually over that sliver, so a topmost window of ours covering
//! the edge blocks the reveal (measured in 1.3).
//!
//! Nice property: if the dock dies, this window dies with it and the edge reveals the taskbar
//! again — exactly the safe failure we chose auto-hide for.
//!
//! Like the bar, it has no redirection bitmap and we never draw into it, so it's fully see-
//! through but still catches the mouse (hit-testing uses the window's rectangle, not pixels).

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

thread_local! {
    static GUARD: Cell<Option<HWND>> = const { Cell::new(None) };
    static BAR: Cell<Option<HWND>> = const { Cell::new(None) };
    /// In use (auto-hide taskbar mode). Switched off in Settings (7.2) → hidden, `place` no-op.
    static ON: Cell<bool> = const { Cell::new(false) };
}

/// Create the (still hidden) guard window. Call once, on the UI thread. `bar` is the dock
/// window: closing the guard is forwarded to it.
///
/// Deliberately *not* owned by the bar: an owned window can only sit just above its owner in
/// the z-order, and then the taskbar's sliver stays on top and still reveals (measured).
pub fn create(bar: HWND) -> Result<()> {
    ON.set(true);
    if GUARD.get().is_some() {
        return Ok(()); // made before (the taskbar mode was switched back and forth, 7.2)
    }
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "EdgeGuard");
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
            wide!(crate::brand::NAME, " edge guard"),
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
        GUARD.set(Some(hwnd));
        BAR.set(Some(bar));
    }
    Ok(())
}

/// Cover `rect` (physical pixels) and move to the top of the topmost band, above the taskbar's
/// sliver. Called on every layout, which also re-raises us if the taskbar pushed itself on top.
/// No-op when there's no guard (hide-completely mode).
pub fn place(rect: RECT) {
    if let Some(hwnd) = GUARD.get().filter(|_| ON.get()) {
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

/// Not needed any more (the taskbar is hidden completely now, 7.2).
pub fn hide() {
    ON.set(false);
    if let Some(hwnd) = GUARD.get() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        // Someone asked the guard to close — e.g. .NET's `CloseMainWindow`, which picks the
        // topmost unowned window, i.e. us. That should mean "quit the dock" (so the taskbar
        // gets restored), not "silently drop the guard". Pass it to the bar.
        // The guard sits on the screen's bottom edge too: tell the dock the mouse is there, as
        // the edge reveal strip would (7.1b; it may be under the guard).
        if msg == WM_MOUSEMOVE {
            if let Some(bar) = BAR.get() {
                let _ = PostMessageW(
                    Some(bar),
                    super::edge_reveal::MOUSE_MSG,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            return LRESULT(0);
        }
        if msg == WM_CLOSE {
            if let Some(bar) = BAR.get() {
                let _ = PostMessageW(Some(bar), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

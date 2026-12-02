//! The tray (3.4): our `^` button opens Windows' own hidden-icons flyout (the notification-area
//! overflow), which keeps working while the taskbar is hidden (spike in 3.4).
//!
//! There's no API to open it, and UI Automation shows nothing inside a hidden taskbar, so we
//! go the keyboard way, carefully:
//!   1. Win+B: Windows moves keyboard focus to the first item of the tray area;
//!   2. ask UI Automation what got focus — only if it's the "Show hidden icons" button
//!      (AutomationId `SystemTrayIcon`; app icons have other IDs) do we press it;
//!   3. otherwise Esc, so we never activate some random tray icon (with all icons shown on
//!      the taskbar there's no `^` and the first item would be an app's icon).
//!
//! Runs on a short-lived thread: waiting for focus to land takes up to a few hundred ms, and
//! UI Automation calls into Explorer — the dock's UI thread must not wait on either.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, UIA_InvokePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_B, VK_ESCAPE, VK_LWIN, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowPos,
};

use crate::apps::winops::press_keys;

/// What Windows calls the `^` button (checked, so we never press anything else).
const CHEVRON_ID: &str = "SystemTrayIcon";
/// The flyout's window class (Windows 11).
const FLYOUT_CLASS: &str = "TopLevelWindowForOverflowXamlIsland";

/// A sequence is running (a second click meanwhile is ignored).
static BUSY: AtomicBool = AtomicBool::new(false);

/// Is the hidden-icons flyout open (it has the focus)?
pub fn flyout_open() -> bool {
    is_flyout(unsafe { GetForegroundWindow() })
}

/// Is this window the hidden-icons flyout?
pub fn is_flyout(hwnd: HWND) -> bool {
    class_of(hwnd) == FLYOUT_CLASS
}

/// Is a tray sequence running right now? (The focus guard in the app leaves it alone.)
pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

fn class_of(hwnd: HWND) -> String {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    String::from_utf16_lossy(&class[..n])
}

/// Where the flyout goes once open (screen px). Windows opens it where the hidden taskbar's `^`
/// would be — right over our island (and our `^`) — so we move it.
#[derive(Clone, Copy, Debug)]
pub enum Place {
    /// Lifted so its bottom edge is at most this y (the bottom-right status island).
    Above(i32),
    /// Its top-right corner at (`right`, `top`): under the top bar's `^` (8.0a).
    Below { top: i32, right: i32 },
}

/// Open the flyout, or close it if it's open (`was_open`: checked when the button went down,
/// before our click could change anything), then move it to `place`.
pub fn toggle(was_open: bool, place: Place) {
    if was_open {
        if flyout_open() {
            press_keys(&[VK_ESCAPE]);
        }
        return;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("tray".into())
        .spawn(move || {
            let opened = open_flyout();
            if opened {
                move_flyout(place);
            }
            if cfg!(debug_assertions) {
                eprintln!("{} tray flyout opened: {opened}", crate::app::log_time());
            }
            BUSY.store(false, Ordering::SeqCst);
        });
    if spawned.is_err() {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// Once the flyout has the focus, move it to `place`.
fn move_flyout(place: Place) {
    for _ in 0..20 {
        if flyout_open() {
            let flyout = unsafe { GetForegroundWindow() };
            let mut r = RECT::default();
            unsafe {
                if GetWindowRect(flyout, &mut r).is_err() {
                    return;
                }
                let to = match place {
                    Place::Above(max_bottom) if r.bottom > max_bottom => {
                        Some((r.left, max_bottom - (r.bottom - r.top)))
                    }
                    Place::Above(_) => None,
                    Place::Below { top, right } => Some((right - (r.right - r.left), top)),
                };
                if let Some((x, y)) = to {
                    let _ = SetWindowPos(
                        flyout,
                        None,
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn open_flyout() -> bool {
    unsafe {
        // UI Automation is COM; this thread sets up its own.
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> Option<bool> {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            press_keys(&[VK_LWIN, VK_B]);
            // Focus lands within ~100–300 ms; give it up to a second.
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                let Ok(focused) = uia.GetFocusedElement() else {
                    continue;
                };
                let id = focused.CurrentAutomationId().map(|b| b.to_string());
                if id.as_deref() != Ok(CHEVRON_ID) {
                    continue;
                }
                // Press it; Enter does the same if the button won't take Invoke.
                let invoked = focused
                    .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .and_then(|p| p.Invoke())
                    .is_ok();
                if !invoked {
                    press_keys(&[VK_RETURN]);
                }
                return Some(true);
            }
            // Not the `^` (or no focus): leave the tray without pressing anything.
            press_keys(&[VK_ESCAPE]);
            Some(false)
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        result.unwrap_or(false)
    }
}

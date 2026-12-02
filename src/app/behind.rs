//! When to look behind the bar (6.2b): the content colour (render/ink.rs) follows how bright
//! the backdrop is, measured by shell/behind.rs.
//!
//! Measured only when the scene may have changed — the focus moved, a window opened / closed /
//! was moved or minimized, the wallpaper or a setting changed, the screen changed, the dock
//! came back after a fullscreen app — and never per frame. A burst of such events costs one
//! measurement: each one restarts a short timer (`BEHIND_TIMER`), which also lets a new window
//! finish its opening animation first.
//!
//! The measurement reads the screen right next to the bar, so it waits while things of ours
//! may be there: the pointer on the dock (magnified icons, previews, labels), a menu open, a
//! drag. It's then due ("pending") and runs once the pointer leaves or the menu closes.
//! Hidden behind a fullscreen app, the dock waits until it's back.

use super::*;
use crate::render::ink;
use crate::shell::behind;

/// Timer ID: the scene changed a moment ago — measure the backdrop now.
pub(super) const BEHIND_TIMER: usize = 10;
/// How long after the (last) change. Windows' open / restore animations take ~200 ms.
const BEHIND_SETTLE_MS: u32 = 300;
/// Message: a measurement is back from its thread (see `measure_backdrop`).
pub(super) const BEHIND_MSG: u32 = WM_APP + 10;

thread_local! {
    /// A measurement is due (it was asked for, and hasn't happened yet).
    static BEHIND_DUE: Cell<bool> = const { Cell::new(false) };
    /// A measurement is running on its thread.
    static MEASURING: Cell<bool> = const { Cell::new(false) };
}

/// The scene may have changed: measure the backdrop soon.
pub(super) fn want_backdrop() {
    BEHIND_DUE.set(true);
    arm();
}

/// The dock is free again (pointer left, menu closed): measure now if one is due.
pub(super) fn backdrop_if_due() {
    if BEHIND_DUE.get() {
        arm();
    }
}

fn arm() {
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    unsafe { SetTimer(Some(main), BEHIND_TIMER, BEHIND_SETTLE_MS, None) };
}

/// `BEHIND_TIMER` fired: measure, unless something of ours may be in the way (then stay due).
///
/// The screen read runs on a short-lived thread: it costs little CPU (~2 M cycles) but
/// *waits* ~30 ms for Windows to copy the pixels back from the GPU — on the UI thread that
/// would freeze a running animation (e.g. a launch bounce) for two frames. The result comes
/// back as `BEHIND_MSG`.
pub(super) fn measure_backdrop(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), BEHIND_TIMER);
    }
    if !BEHIND_DUE.get()
        || MEASURING.get()
        || FULLSCREEN.get()
        || is_gone()
        || DRAGGING.get()
        || MENU_OPEN.get()
        || PRESSED.get().is_some()
        || mouse_over(hwnd)
    {
        return;
    }
    let strips = strips();
    // Mica shows the blurred wallpaper, not what's behind the bar: measure the wallpaper then
    // (with Dodge windows a maximized white page under the dock flipped the ink to dark over
    // Mica's dark wallpaper).
    let mica = look::style().blur == Some(look::Blur::Wallpaper);
    let target = hwnd.0 as isize; // a window handle can't cross threads in Rust's eyes; a number can
    let spawned = std::thread::Builder::new()
        .name("behind".into())
        // It needs next to nothing — the shell's thumbnail maker (Mica) a little more.
        .stack_size(if mica { 512 * 1024 } else { 64 * 1024 })
        .spawn(move || {
            let started = Instant::now();
            let colour = if mica {
                behind::wallpaper_bottom()
            } else {
                behind::average(&strips)
            };
            let us = started.elapsed().as_micros().min(u32::MAX as u128) as usize;
            // No colour (screen unreadable): luminance -1 = "no news".
            let luminance = colour.map_or(-1.0, ink::luminance);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(target as *mut _)),
                    BEHIND_MSG,
                    WPARAM(luminance.to_bits() as usize),
                    LPARAM(us as isize),
                );
            }
        });
    if spawned.is_ok() {
        BEHIND_DUE.set(false);
        MEASURING.set(true);
    }
}

/// `BEHIND_MSG`: the measurement is back (`wparam` = luminance as f32 bits, `lparam` = how
/// long the screen read took, µs).
pub(super) fn backdrop_measured(wparam: WPARAM, lparam: LPARAM) {
    MEASURING.set(false);
    let luminance = f32::from_bits(wparam.0 as u32);
    if luminance >= 0.0 && ink::follow(luminance) {
        request_frame();
    }
    if cfg!(debug_assertions) {
        eprintln!(
            "{} behind: luminance {luminance:.2} → {} ink (read in {} µs{})",
            log_time(),
            if ink::dark() { "dark" } else { "light" },
            lparam.0,
            if look::style().blur == Some(look::Blur::Wallpaper) {
                ", Mica: the wallpaper"
            } else {
                ""
            }
        );
    }
    backdrop_if_due(); // the scene changed again meanwhile
}

/// The reserved strip's gaps just above and below the bar, full width (screen coordinates,
/// physical px): where the screen shows what's behind the bar (see shell/behind.rs).
fn strips() -> [RECT; 2] {
    let (x, y, width, height, dpi) = LAST_PLACEMENT.get();
    let scale = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    let gap = scale(GAP as f32).max(1);
    let bar_bottom = y + height - below_bar(); // (7.1b: the window may reach below the bar)
    let bar_top = bar_bottom - scale(dock::BAR_HEIGHT);
    let strip = |top: i32| RECT {
        left: x,
        top,
        right: x + width,
        bottom: top + gap,
    };
    [strip(bar_top - gap), strip(bar_bottom)]
}

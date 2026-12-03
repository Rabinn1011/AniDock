//! The app switcher (8.0f; the user picked "C" from clickable mockups): click the app name at
//! the top bar's left end and the running apps drop down under it, most recently used first,
//! each app's windows listed under it. The row under the mouse (or picked with the arrow keys)
//! shows a live picture of its window on the right. Click a row or press Enter: switch to it.
//! Esc, a click anywhere else, or the app name again: close.
//!
//! ```text
//!  ┌──────────────────────────────┬──────────────────────┐
//!  │ ▌[VS] Visual Studio Code     │ ┌──────────────────┐ │
//!  │       topbar.rs — project    │ │  live picture of │ │
//!  │       notes.md — ideas       │ │  the row's window│ │
//!  │ ──────────────────────────── │ └──────────────────┘ │
//!  │  [F]  Firefox                │ [F] docs.rs — ...    │
//!  └──────────────────────────────┴──────────────────────┘
//! ```
//!
//! **Built like the window previews** (ui/preview): a layered window drawn on the CPU (it only
//! changes when the highlight moves), with ONE DWM thumbnail for the picture — Windows draws
//! that itself, live; we never touch its pixels. Unlike the previews it takes the keyboard
//! focus while open (arrows, Enter, Esc) and closes itself when it loses it.
//!
//! **Cost:** nothing while closed — no tracking, no timers. The order is read when it opens:
//! Windows' stacking order (the window you used last is on top), which is close to
//! "most recently used" without the dock keeping a history. While open: one small bitmap and
//! the one thumbnail. The window itself is made on first use and only hidden afterwards.

mod layout;
mod paint;
mod popup;
#[cfg(test)]
mod tests;

use layout::*;

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};
use windows_numerics::Vector2;

use crate::apps::icons::Pixels;
use crate::render::rgba;
use crate::ui::preview::Surface;

// Layout, logical px.
/// Panel edge to its contents.
const PAD: f32 = 6.0;
const PANEL_RADIUS: f32 = 10.0;
/// The list's width, and the picture column's.
const LIST_W: f32 = 300.0;
const PREVIEW_W: f32 = 360.0;
/// Between the list and the picture column.
const COLUMN_GAP: f32 = 6.0;
/// An app's row, and a window's row under it.
const APP_ROW: f32 = 34.0;
const WIN_ROW: f32 = 26.0;
/// The gap between apps (with a thin line in it) while windows are listed.
const SEP_GAP: f32 = 7.0;
const ICON: f32 = 22.0;
const SMALL_ICON: f32 = 16.0;
/// Row edge to the icon; window titles start where app names do.
const ROW_PAD: f32 = 10.0;
const TEXT_X: f32 = ROW_PAD + ICON + 10.0;
/// The picture box (16:10) and the caption under it.
const BOX_PAD: f32 = 6.0;
const BOX_H: f32 = (PREVIEW_W - 2.0 * BOX_PAD) * 10.0 / 16.0;
const CAPTION_H: f32 = 24.0;
const PREVIEW_H: f32 = BOX_PAD + BOX_H + 4.0 + CAPTION_H + BOX_PAD;
/// Popup edge to the screen edge, at least.
const SCREEN_MARGIN: f32 = 8.0;

// Colours: the previews' panel (dark in every theme, so titles stay readable).
const PANEL: (u32, f32) = (0x1E1E2A, 0.96);
const OUTLINE: (u32, f32) = (0xFFFFFF, 0.16);
const HIGHLIGHT: (u32, f32) = (0xFFFFFF, 0.10);
const TEXT: (u32, f32) = (0xFFFFFF, 0.92);
const DIM: (u32, f32) = (0xFFFFFF, 0.62);
const TAG: (u32, f32) = (0xFFFFFF, 0.10);
const SEPARATOR: (u32, f32) = (0xFFFFFF, 0.08);
const BOX: (u32, f32) = (0xFFFFFF, 0.04);

/// Posted to the switcher to itself: it lost the focus — close (outside whatever runs now).
const CLOSE_MSG: u32 = WM_APP + 1;
/// A click on the app name this soon after the switcher closed itself (it lost the focus to
/// that very click) doesn't open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(300);

/// One window of an app.
pub struct Window {
    pub hwnd: HWND,
    pub title: String,
    pub minimized: bool,
}

/// One running app, with its windows (most recently used first).
pub struct Entry {
    pub name: String,
    pub pixels: Option<Pixels>,
    pub windows: Vec<Window>,
}

/// What to show and where (from the top bar, app/topbar.rs).
pub struct Request {
    /// Most recently used first.
    pub entries: Vec<Entry>,
    /// The window in front now (its row is marked).
    pub current: Option<HWND>,
    /// The popup's top-left corner (physical px) and the screen's DPI there.
    pub left: i32,
    pub top: i32,
    pub dpi: u32,
}

thread_local! {
    static STATE: RefCell<Option<Popup>> = const { RefCell::new(None) };
    /// Told whenever it closes (the top bar drops the app name's "open" look).
    static ON_CLOSE: Cell<Option<fn()>> = const { Cell::new(None) };
    static CLOSED_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Who to tell when it closes.
pub fn set_on_close(f: fn()) {
    ON_CLOSE.set(Some(f));
}

/// Open it (or show the new facts, if it's open).
pub fn open(request: Request) {
    if request.entries.is_empty() {
        return;
    }
    let made = with_state(|s| {
        if s.is_none() {
            *s = Popup::new()
                .map_err(|e| eprintln!("switcher window failed: {e}"))
                .ok();
        }
        let p = s.as_mut()?;
        Some(p.show(request))
    })
    .flatten();
    match made {
        Some(Ok(hwnd)) => unsafe {
            // Take the focus, for the keys (we may: the click that opened it was ours).
            let _ = SetForegroundWindow(hwnd);
        },
        Some(Err(e)) => {
            eprintln!("switcher failed: {e}");
            close();
        }
        None => {}
    }
}

/// Close it, if open (a click elsewhere on the dock or the bar, a fullscreen app...). Leaves
/// the focus wherever it is.
pub fn close() {
    let closed = with_state(|s| s.as_mut().is_some_and(Popup::hide)) == Some(true);
    if closed {
        CLOSED_AT.set(Some(Instant::now()));
        if let Some(f) = ON_CLOSE.get() {
            f();
        }
    }
}

pub fn is_open() -> bool {
    with_state(|s| s.as_ref().is_some_and(|p| p.open)) == Some(true)
}

/// Did it just close itself (the click now on the app name took its focus)? Then that click
/// shouldn't open it again.
pub fn just_closed() -> bool {
    CLOSED_AT.get().is_some_and(|t| t.elapsed() < REOPEN_GUARD)
}

/// `f` with the state borrowed; `None` if it's busy (we were re-entered).
fn with_state<T>(f: impl FnOnce(&mut Option<Popup>) -> T) -> Option<T> {
    STATE.with(|s| s.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

/// The popup: its window, what it shows, and the one live picture.
struct Popup {
    hwnd: HWND,
    open: bool,
    surface: Option<Surface>,
    fonts: Fonts,
    entries: Vec<Entry>,
    /// The apps' icons on the current surface (made with it).
    icons: Vec<Option<ID2D1Bitmap>>,
    rows: Vec<Row>,
    /// Each window of an app with several has its own row (layout::fit: when they fit).
    listed: bool,
    current: Option<HWND>,
    /// The highlighted row (mouse or keys).
    hl: usize,
    /// The DWM thumbnail (0 = none) and whose window it shows.
    thumb: isize,
    thumb_of: Option<HWND>,
    /// Where the picture goes (logical px in the popup), inside the picture box.
    picture: D2D_RECT_F,
    /// Popup size (logical px), scale (DPI / 96), top-left corner on screen (physical px).
    size: (f32, f32),
    scale: f32,
    dpi: u32,
    at: (i32, i32),
    tracking: bool,
}

struct Fonts {
    dwrite: IDWriteFactory,
    app: IDWriteTextFormat,
    window: IDWriteTextFormat,
    small: IDWriteTextFormat,
}

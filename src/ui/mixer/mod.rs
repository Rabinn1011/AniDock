//! The volume mixer (A.1; the user picked "B · Manga panels" from a canvas of three): click the
//! volume widget, in the dock or the top bar, and a panel opens next to it — the output device
//! in a narration box, the master volume, then one inked panel per app with sound, each with
//! its own slider and mute button, on screentone.
//!
//! ```text
//!   ┌──────────────────────────────────┐
//!   │ [▯ Speakers (Realtek Audio) ˅]   │  click: the devices drop down, click one to switch
//!   │ ┌──────────────────────────────┐ │
//!   │ │ (🔊) VOLUME            45%   │ │  the default device's volume and mute
//!   │ │      [////////|          ]   │ │
//!   │ └──────────────────────────────┘ │
//!  ♪│ ┌──────────────────────────────┐ │
//!   │ │ [F] Firefox  playing     80% │ │  playing apps first (♪), then paused ones
//!   │ │     [/////////////|    ] (🔊)│ │
//!   │ └──────────────────────────────┘ │
//!   └──────────────────────────────────┘
//! ```
//!
//! Sliders: press and drag, or the scroll wheel over a row (2 % a notch). Esc, a click
//! anywhere else, or the volume widget again: close.
//!
//! **Built like the app switcher** (ui/switcher): a layered window drawn on the CPU, which takes
//! the focus while open (for the wheel and Esc) and closes when it loses it.
//!
//! **Cost:** nothing while closed — no window shown, no timer, no audio handles (audio.rs). While
//! open it re-reads the apps once a second (new ones appear, a paused one says so) and redraws
//! only when something it shows changed.

mod audio;
mod layout;
mod paint;
mod popup;
#[cfg(test)]
mod tests;

use layout::*;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

use crate::apps::icons::Pixels;
use crate::render::rgba;
use crate::ui::preview::Surface;

/// Where the panel goes (from the widget that opened it, app/mixer_open).
pub struct Request {
    /// Screen px: the widget's centre x, and the edge the panel sits against — its bottom edge
    /// (the dock: the panel opens above), or its top edge when `below` (the top bar).
    pub x: i32,
    pub edge: i32,
    pub below: bool,
    pub dpi: u32,
}

// Colours: the panel is dark in every theme (like the switcher and the previews), so its text
// stays readable over any wallpaper; the accent and the "muted" red come from the theme.
const PANEL: u32 = 0x14121F;
const ROW: u32 = 0x1C1929;
const ROW_MUTED: u32 = 0x16141F;
const BUTTON: u32 = 0x1C1929;
const BUTTON_HOT: u32 = 0x2A2443;
const TRACK: u32 = 0x0A0912;
const INK: u32 = 0x05040A;
const TEXT: u32 = 0xF4F1FF;
const DIM: u32 = 0xA9A3C4;
/// The narration box: dark text on paper.
const PAPER: u32 = 0xF4F1FF;
const PAPER_HOT: u32 = 0xFFFFFF;
const PAPER_TEXT: u32 = 0x120F1C;
/// A muted app's row is drawn at this strength.
const FADED: f32 = 0.5;

/// Re-read the apps this often while open.
const REFRESH: Duration = Duration::from_secs(1);
const REFRESH_TIMER: usize = 1;
/// Posted to itself: it lost the focus — close (outside whatever runs now).
const CLOSE_MSG: u32 = WM_APP + 1;
/// A click on the widget this soon after the panel closed itself (that very click took its
/// focus) doesn't open it again.
const REOPEN_GUARD: Duration = Duration::from_millis(300);
/// One scroll-wheel notch on a row: 2 %, like the volume widget.
const WHEEL_STEP: f32 = 0.02;
/// The panel's gap from the widget, and at least this far from the screen's edges.
const GAP_FROM_WIDGET: f32 = 8.0;
const SCREEN_MARGIN: f32 = 8.0;

thread_local! {
    static STATE: RefCell<Option<Popup>> = const { RefCell::new(None) };
    static CLOSED_AT: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Open it next to a widget. A second click on the widget closes it (`toggle` decides).
pub fn open(request: Request) {
    let made = with_state(|s| {
        if s.is_none() {
            *s = Popup::new()
                .map_err(|e| eprintln!("mixer window failed: {e}"))
                .ok();
        }
        let p = s.as_mut()?;
        Some(p.show(request))
    })
    .flatten();
    match made {
        Some(Ok(hwnd)) => unsafe {
            // Take the focus, for the wheel and Esc (we may: the click that opened it was ours).
            let _ = SetForegroundWindow(hwnd);
        },
        Some(Err(e)) => {
            eprintln!("mixer failed: {e}");
            close();
        }
        None => {}
    }
}

/// Open it, or close it if it's open (the widget clicked again).
pub fn toggle(request: Request) {
    if is_open() {
        close();
    } else if !just_closed() {
        open(request);
    }
}

/// Close it, if open.
pub fn close() {
    if with_state(|s| s.as_mut().is_some_and(Popup::hide)) == Some(true) {
        CLOSED_AT.set(Some(Instant::now()));
    }
}

pub fn is_open() -> bool {
    with_state(|s| s.as_ref().is_some_and(|p| p.open)) == Some(true)
}

/// Did it just close itself (the click now on the widget took its focus)?
fn just_closed() -> bool {
    CLOSED_AT.get().is_some_and(|t| t.elapsed() < REOPEN_GUARD)
}

/// `f` with the state borrowed; `None` if it's busy (we were re-entered).
fn with_state<T>(f: impl FnOnce(&mut Option<Popup>) -> T) -> Option<T> {
    STATE.with(|s| s.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

/// 0..1 → 0..100, as Windows rounds it.
fn percent(level: f32) -> u32 {
    (level * 100.0).round() as u32
}

/// The panel: its window, what it shows, and where.
struct Popup {
    hwnd: HWND,
    open: bool,
    surface: Option<Surface>,
    fonts: Fonts,
    /// The screentone dots, as a brush (made with the surface).
    tone: Option<ID2D1BitmapBrush>,
    snap: audio::Snapshot,
    /// The master volume (0..1, muted); `None` = no output device.
    master: Option<(f32, bool)>,
    /// Icons by app key: pixels kept while open; bitmaps on the current surface.
    pixels: HashMap<String, Option<Pixels>>,
    icons: HashMap<String, ID2D1Bitmap>,
    /// The device list is dropped down.
    list_open: bool,
    /// The caption box's width (measured: it fits the device's name).
    caption_w: f32,
    layout: Layout,
    /// The slider being dragged, and what's under the mouse (drawn lighter).
    drag: Option<Hit>,
    hot: Option<Hit>,
    tracking: bool,
    request: Request,
    /// Scale (DPI / 96) and the top-left corner on screen (physical px).
    scale: f32,
    at: (i32, i32),
}

struct Fonts {
    dwrite: IDWriteFactory,
    caption: IDWriteTextFormat,
    label: IDWriteTextFormat,
    name: IDWriteTextFormat,
    small: IDWriteTextFormat,
    number: IDWriteTextFormat,
    big_number: IDWriteTextFormat,
    icon: IDWriteTextFormat,
    big_icon: IDWriteTextFormat,
    note: IDWriteTextFormat,
}

//! Window previews (3.8): rest the mouse on a running app's icon and a card per window pops up
//! above it — icon, title, a live picture of the window, × to close it. Click a card to switch
//! to that window; middle-click closes it. A pinned app that isn't running gets a small name
//! label instead. (User decisions: Windows-like cards and timing, name label.)
//!
//! **Live pictures for free:** DWM thumbnails. We tell Windows' compositor "show window X,
//! scaled, at this spot of our popup" (`DwmRegisterThumbnail`) and it draws the picture itself,
//! live, straight into what's on screen. We never touch its pixels: no capture, no copies,
//! nothing to redraw when the window changes.
//!
//! **The popup** is a layered window drawn on the CPU, like the drag ghost (ghost.rs): a small
//! picture that only changes on hover, so no GPU chain. The spike (3.8) showed DWM puts its
//! thumbnails on top of a layered window's pixels, so we paint the card and leave room for the
//! picture. The window exists from the first hover on, hidden when unused; its bitmap only
//! while shown.
//!
//! **Timing** (like the Windows taskbar): shows after resting `SHOW_DELAY_MS` on an icon; once
//! open, moving to another icon switches at once; closes `HIDE_DELAY_MS` after the mouse has
//! left both the icon and the popup (time to travel from one to the other). Labels go at once.
//!
//! The app drives it (`hover`, `hide`, `refresh`) and answers "what's at this icon now?"
//! through `set_source`, so a preview always shows fresh facts.

mod layout;
mod paint;
mod popup;
mod surface;
#[cfg(test)]
mod tests;

// The files call each other's functions; these make them visible in all of them.
use layout::*;
use paint::*;

// Shared with the app switcher (8.0f), which is built the same way.
pub(crate) use layout::{monitor_span, source_size, visible_part};
pub(crate) use paint::font;

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
    DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE, DWMWA_EXTENDED_FRAME_BOUNDS,
    DwmGetWindowAttribute, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};
use windows_numerics::Vector2;

use crate::apps::icons::Pixels;
use crate::render::rgba;

const SHOW_DELAY_MS: u32 = 400;
const HIDE_DELAY_MS: u32 = 300;
const SHOW_TIMER: usize = 1;
/// (Lives in the `Controls` part of the Windows API, which we don't otherwise need.)
const WM_MOUSELEAVE: u32 = 0x02A3;
const HIDE_TIMER: usize = 2;

// Layout, logical px.
/// Popup edge to the cards.
const PANEL_PAD: f32 = 4.0;
const PANEL_RADIUS: f32 = 10.0;
const CARD_W: f32 = 200.0;
const CARD_GAP: f32 = 4.0;
/// Card edge to its contents.
const CARD_PAD: f32 = 6.0;
const TITLE_H: f32 = 22.0;
/// Title row to picture.
const TITLE_GAP: f32 = 4.0;
/// The picture fits in this box (keeping the window's shape), centred.
const PICTURE_H: f32 = 112.0;
const SMALL_ICON: f32 = 16.0;
const CLOSE_SIDE: f32 = 22.0;
const LABEL_H: f32 = 28.0;
const LABEL_PAD: f32 = 12.0;
/// Popup edge to the screen edge, at least.
const SCREEN_MARGIN: f32 = 8.0;
/// Cards shrink to fit the screen, down to this fraction; more windows than that don't fit
/// in one row (rare: they're cut off at the screen edge).
const MIN_SHRINK: f32 = 0.5;

const PANEL: (u32, f32) = (0x1E1E2A, 0.96);
const OUTLINE: (u32, f32) = (0xFFFFFF, 0.16);
const CARD_HOVER: (u32, f32) = (0xFFFFFF, 0.09);
const TEXT: (u32, f32) = (0xFFFFFF, 0.92);
/// The × lights up red when the mouse is on it, as on Windows' own title bars.
const CLOSE_HOT: (u32, f32) = (0xC42B1C, 1.0);

/// What's at one icon, from the dock (app/mouse.rs `preview_facts`).
pub struct Facts {
    pub app_id: String,
    /// For the label (apps that aren't running).
    pub name: String,
    /// Open windows and their titles (empty = not running).
    pub windows: Vec<(HWND, String)>,
    pub pixels: Option<Pixels>,
    /// Screen px: the icon's centre x, and where the popup's bottom edge goes (or its top
    /// edge, when `below`).
    pub x: i32,
    pub bottom: i32,
    pub dpi: u32,
    /// Hang the popup *below* `bottom` instead of above it: labels of the top bar (8.0a).
    pub below: bool,
}

/// The app's answer to "what's at icon `app_id` now?": `None` = it's busy (ask later),
/// `Some(None)` = gone.
pub type Source = fn(&str) -> Option<Option<Facts>>;

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

#[derive(Default)]
struct State {
    source: Option<Source>,
    popup: Option<Popup>,
    /// The app under the mouse on the dock (waiting for the show timer, or shown).
    hovered: Option<String>,
}

/// Where facts come from (the app, at startup).
pub fn set_source(source: Source) {
    STATE.with(|s| s.borrow_mut().source = Some(source));
}

/// The mouse moved onto icon `app_id` (`None` = off the icons, or off the dock).
pub fn hover(app_id: Option<&str>) {
    let Some(source) = with_state(|s| {
        s.hovered = app_id.map(str::to_owned);
        if s.popup.is_none() {
            s.popup = Popup::new()
                .map_err(|e| eprintln!("preview window failed: {e}"))
                .ok();
        }
        s.source
    })
    .flatten() else {
        return;
    };
    let Some(hwnd) = with_state(|s| s.popup.as_ref().map(|p| p.hwnd)).flatten() else {
        return;
    };
    let shown = with_state(|s| s.popup.as_ref().and_then(|p| p.shown.clone())).flatten();
    unsafe {
        match app_id {
            Some(app) => {
                let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                match shown {
                    Some(ref s) if s == app => {}
                    // Already open: switch at once.
                    Some(_) => {
                        let _ = KillTimer(Some(hwnd), SHOW_TIMER);
                        show(source, app);
                    }
                    None => {
                        SetTimer(Some(hwnd), SHOW_TIMER, SHOW_DELAY_MS, None);
                    }
                }
            }
            None => {
                let _ = KillTimer(Some(hwnd), SHOW_TIMER);
                let label = with_state(|s| s.popup.as_ref().is_some_and(|p| p.is_label()));
                if label == Some(true) {
                    hide();
                } else if shown.is_some() {
                    SetTimer(Some(hwnd), HIDE_TIMER, HIDE_DELAY_MS, None);
                }
            }
        }
    }
}

/// Close it now (a click on the dock, a menu, a fullscreen app...).
pub fn hide() {
    with_state(|s| {
        if let Some(p) = &mut s.popup {
            unsafe {
                let _ = KillTimer(Some(p.hwnd), SHOW_TIMER);
                let _ = KillTimer(Some(p.hwnd), HIDE_TIMER);
            }
            p.hide();
        }
    });
}

/// The dock's windows changed: show the current facts (a window opened, closed, retitled).
pub fn refresh() {
    let Some((source, Some(app))) =
        with_state(|s| (s.source, s.popup.as_ref().and_then(|p| p.shown.clone())))
    else {
        return;
    };
    if let Some(source) = source {
        show(source, &app);
    }
}

/// `f` with the state borrowed; `None` if it's busy (we were re-entered).
fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|s| s.try_borrow_mut().ok().map(|mut s| f(&mut s)))
}

/// Ask for `app`'s facts and show them (or hide, if it's gone or has nothing to show).
fn show(source: Source, app: &str) {
    let Some(facts) = source(app) else {
        return; // busy; the next hover / refresh tries again
    };
    with_state(|s| {
        let Some(popup) = &mut s.popup else {
            return;
        };
        let result = match facts {
            Some(f) => popup.show(f),
            None => {
                popup.hide();
                Ok(())
            }
        };
        if let Err(e) = result {
            eprintln!("preview failed: {e}");
            popup.hide();
        }
    });
}

/// One window's card.
struct Card {
    hwnd: HWND,
    title: Vec<u16>,
    /// The DWM thumbnail (0 = none: Windows refused, e.g. a window of an admin app).
    thumb: isize,
    /// The part of the window to show (its pixels, from its top-left corner): the window
    /// minus its invisible resize borders. `None` = all of it.
    source: Option<RECT>,
    /// Card and picture area, logical px in the popup.
    rect: D2D_RECT_F,
    picture: D2D_RECT_F,
}

enum Content {
    Label(Vec<u16>),
    Cards(Vec<Card>),
}

struct Popup {
    hwnd: HWND,
    surface: Option<Surface>,
    dwrite: IDWriteFactory,
    title_font: IDWriteTextFormat,
    label_font: IDWriteTextFormat,
    /// The app shown (None = hidden).
    shown: Option<String>,
    content: Content,
    pixels: Option<Pixels>,
    /// Popup size (logical px), scale (DPI / 96) and top-left corner on screen (physical).
    size: (f32, f32),
    scale: f32,
    at: (i32, i32),
    /// Under the mouse: card index, and whether it's on that card's ×.
    hot: Option<(usize, bool)>,
    tracking: bool,
}

/// The bitmap we draw into and hand to Windows (see ghost.rs for the technique). The app
/// switcher (8.0f) draws on one too.
pub(crate) struct Surface {
    pub(crate) dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    pub(crate) target: ID2D1DCRenderTarget,
    pub(crate) brush: ID2D1SolidColorBrush,
    icon: Option<ID2D1Bitmap>,
    /// Physical px.
    pub(crate) width: i32,
    pub(crate) height: i32,
}

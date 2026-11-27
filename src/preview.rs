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
//! main.rs drives it (`hover`, `hide`, `refresh`) and answers "what's at this icon now?"
//! through `set_source`, so a preview always shows fresh facts.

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

use crate::icons::Pixels;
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

/// What's at one icon, from the dock (main.rs `preview_facts`).
pub struct Facts {
    pub app_id: String,
    /// For the label (apps that aren't running).
    pub name: String,
    /// Open windows and their titles (empty = not running).
    pub windows: Vec<(HWND, String)>,
    pub pixels: Option<Pixels>,
    /// Screen px: the icon's centre x, and where the popup's bottom edge goes.
    pub x: i32,
    pub bottom: i32,
    pub dpi: u32,
}

/// main.rs's answer to "what's at icon `app_id` now?": `None` = it's busy (ask later),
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

/// Where facts come from (main.rs, at startup).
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

/// The bitmap we draw into and hand to Windows (see ghost.rs for the technique).
struct Surface {
    dc: HDC,
    dib: HBITMAP,
    old: HGDIOBJ,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    icon: Option<ID2D1Bitmap>,
    /// Physical px.
    width: i32,
    height: i32,
}

impl Popup {
    fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class_name = w!("KiradockPreview");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(wndproc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Layered (we hand it finished pixels), never activated (clicking it must not take
            // the focus from the app you're about to switch to), on top, no taskbar button.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                w!("Kiradock preview"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let title_font = font(&dwrite, 12.0)?;
            // Long titles end in "…" instead of being cut mid-letter.
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = dwrite.CreateEllipsisTrimmingSign(&title_font)?;
            title_font.SetTrimming(&trimming, &sign)?;
            let label_font = font(&dwrite, 12.5)?;
            label_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            Ok(Self {
                hwnd,
                surface: None,
                dwrite,
                title_font,
                label_font,
                shown: None,
                content: Content::Cards(Vec::new()),
                pixels: None,
                size: (0.0, 0.0),
                scale: 1.0,
                at: (0, 0),
                hot: None,
                tracking: false,
            })
        }
    }

    fn is_label(&self) -> bool {
        self.shown.is_some() && matches!(self.content, Content::Label(_))
    }

    /// Lay out `facts`, register the pictures, draw, put on screen.
    fn show(&mut self, facts: Facts) -> Result<()> {
        let scale = facts.dpi as f32 / 96.0;
        let same_app = self.shown.as_deref() == Some(&facts.app_id);
        if !same_app {
            self.hot = None;
        }
        // Old thumbnails: keep the ones of windows still there (no flicker), drop the rest.
        let mut old = match std::mem::replace(&mut self.content, Content::Cards(Vec::new())) {
            Content::Cards(cards) => cards,
            Content::Label(_) => Vec::new(),
        };
        if !same_app {
            unregister(&mut old);
        }
        let monitor = monitor_width(facts.x, facts.bottom) as f32 / scale;
        let (content, size) = if facts.windows.is_empty() {
            unregister(&mut old);
            let text: Vec<u16> = facts.name.encode_utf16().collect();
            let width = self.text_width(&text, &self.label_font)? + 2.0 * LABEL_PAD;
            (Content::Label(text), (width.ceil(), LABEL_H))
        } else {
            let mut cards: Vec<Card> = facts
                .windows
                .iter()
                .map(|(hwnd, title)| {
                    let reuse = old.iter().position(|c| c.hwnd == *hwnd);
                    let thumb = match reuse {
                        Some(i) => std::mem::replace(&mut old[i].thumb, 0),
                        None => unsafe { DwmRegisterThumbnail(self.hwnd, *hwnd).unwrap_or(0) },
                    };
                    Card {
                        hwnd: *hwnd,
                        title: title.encode_utf16().collect(),
                        thumb,
                        source: visible_part(*hwnd, thumb),
                        rect: D2D_RECT_F::default(),
                        picture: D2D_RECT_F::default(),
                    }
                })
                .collect();
            unregister(&mut old);
            let sources: Vec<Option<(f32, f32)>> = cards
                .iter()
                .map(|c| match c.source {
                    Some(r) => Some(((r.right - r.left) as f32, (r.bottom - r.top) as f32)),
                    None => source_size(c.thumb),
                })
                .collect();
            let (size, rects) = layout(&sources, monitor - 2.0 * SCREEN_MARGIN);
            for (card, (rect, picture)) in cards.iter_mut().zip(rects) {
                card.rect = rect;
                card.picture = picture;
            }
            (Content::Cards(cards), size)
        };
        self.content = content;
        if self.hot.is_some_and(|(i, _)| match &self.content {
            Content::Cards(c) => i >= c.len(),
            Content::Label(_) => true,
        }) {
            self.hot = None;
        }
        // Labels let the mouse through (nothing to click); cards take it.
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            let want = if matches!(self.content, Content::Label(_)) {
                ex | transparent
            } else {
                ex & !transparent
            };
            if want != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, want);
            }
        }

        // Centred over the icon, kept on the screen.
        let (w, h) = (
            (size.0 * scale).ceil() as i32,
            (size.1 * scale).ceil() as i32,
        );
        let (left_edge, right_edge) = monitor_span(facts.x, facts.bottom);
        let margin = (SCREEN_MARGIN * scale) as i32;
        let left =
            (facts.x - w / 2).clamp(left_edge + margin, (right_edge - margin - w).max(left_edge));
        self.at = (left, facts.bottom - h);
        self.size = size;
        let rescale = scale != self.scale;
        self.scale = scale;
        let new_icon = !same_app || rescale;
        self.pixels = facts.pixels;
        self.shown = Some(facts.app_id);
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h)
            || rescale
        {
            self.surface = Some(Surface::new(w, h, facts.dpi)?);
        }
        if new_icon && let Some(s) = &mut self.surface {
            s.icon = None;
        }
        self.place_thumbnails();
        self.paint()
    }

    fn hide(&mut self) {
        if self.shown.take().is_none() {
            return;
        }
        if let Content::Cards(cards) = &mut self.content {
            unregister(cards);
        }
        self.content = Content::Cards(Vec::new());
        self.hot = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        // The bitmap goes too: nothing kept while idle.
        self.surface = None;
    }

    /// Tell DWM where each picture goes (physical px in our window).
    fn place_thumbnails(&self) {
        let Content::Cards(cards) = &self.content else {
            return;
        };
        let k = self.scale;
        for card in cards.iter().filter(|c| c.thumb != 0) {
            let r = card.picture;
            let crop = if card.source.is_some() {
                DWM_TNP_RECTSOURCE
            } else {
                0
            };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: crop
                    | DWM_TNP_RECTDESTINATION
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: (r.left * k).round() as i32,
                    top: (r.top * k).round() as i32,
                    right: (r.right * k).round() as i32,
                    bottom: (r.bottom * k).round() as i32,
                },
                rcSource: card.source.unwrap_or_default(),
                opacity: 255,
                fVisible: BOOL(1),
                // The whole window, title bar included (it's how you recognise it).
                fSourceClientAreaOnly: BOOL(0),
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(card.thumb, &props);
            }
        }
    }

    fn text_width(&self, text: &[u16], font: &IDWriteTextFormat) -> Result<f32> {
        unsafe {
            let layout = self.dwrite.CreateTextLayout(text, font, 1000.0, 100.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(m.widthIncludingTrailingWhitespace)
        }
    }

    /// Draw the popup and hand it to Windows.
    fn paint(&mut self) -> Result<()> {
        let radius = if self.is_label() {
            self.size.1 / 2.0 // a pill
        } else {
            PANEL_RADIUS
        };
        let Some(s) = &mut self.surface else {
            return Ok(());
        };
        if s.icon.is_none() {
            s.icon = self
                .pixels
                .as_ref()
                .and_then(|px| crate::ghost::upload(&s.target, px).ok());
        }
        let (t, brush) = (&s.target, &s.brush);
        let (w, h) = self.size;
        unsafe {
            t.BeginDraw();
            t.Clear(Some(&rgba(0x000000, 0.0)));
            let half = 0.5; // keep the 1 px outline on whole pixels
            let panel = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: half,
                    top: half,
                    right: w - half,
                    bottom: h - half,
                },
                radiusX: radius,
                radiusY: radius,
            };
            brush.SetColor(&rgba(PANEL.0, PANEL.1));
            t.FillRoundedRectangle(&panel, brush);
            brush.SetColor(&rgba(OUTLINE.0, OUTLINE.1));
            t.DrawRoundedRectangle(&panel, brush, 1.0, None);
            brush.SetColor(&rgba(TEXT.0, TEXT.1));
            match &self.content {
                Content::Label(text) => {
                    let rect = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: h,
                    };
                    t.DrawText(
                        text,
                        &self.label_font,
                        &rect,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                Content::Cards(cards) => {
                    for (i, card) in cards.iter().enumerate() {
                        let hot = self.hot.filter(|&(h, _)| h == i);
                        paint_card(t, brush, s.icon.as_ref(), &self.title_font, card, hot);
                    }
                }
            }
            t.EndDraw(None, None)?;

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT {
                    x: self.at.0,
                    y: self.at.1,
                }),
                Some(&SIZE {
                    cx: s.width,
                    cy: s.height,
                }),
                Some(s.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            // Above the dock (both are topmost; the last one raised wins).
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        Ok(())
    }

    /// What's under the mouse (logical px in the popup).
    fn hit(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let Content::Cards(cards) = &self.content else {
            return None;
        };
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let i = cards.iter().position(|c| inside(&c.rect))?;
        Some((i, inside(&close_rect(&cards[i].rect))))
    }

    fn set_hot(&mut self, hot: Option<(usize, bool)>) {
        if self.hot != hot {
            self.hot = hot;
            if let Err(e) = self.paint() {
                eprintln!("preview paint failed: {e}");
            }
        }
    }

    fn card_window(&self, i: usize) -> Option<HWND> {
        match &self.content {
            Content::Cards(cards) => cards.get(i).map(|c| c.hwnd),
            Content::Label(_) => None,
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        if let Content::Cards(cards) = &mut self.content {
            unregister(cards);
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl Surface {
    fn new(width: i32, height: i32, dpi: u32) -> Result<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top row first
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(dib) => dib,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, dib.into());
            // From here on `Drop` cleans up the GDI objects, even if a Direct2D step fails.
            let make = || -> Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: dpi as f32,
                    dpiY: dpi as f32,
                    ..Default::default()
                };
                let target = factory.CreateDCRenderTarget(&props)?;
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                target.BindDC(dc, &rect)?;
                // ClearType needs an opaque background to blend against; we're see-through.
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let brush = target.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;
                Ok((target, brush))
            };
            match make() {
                Ok((target, brush)) => Ok(Self {
                    dc,
                    dib,
                    old,
                    target,
                    brush,
                    icon: None,
                    width,
                    height,
                }),
                Err(e) => {
                    SelectObject(dc, old);
                    let _ = DeleteObject(dib.into());
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn paint_card(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    icon: Option<&ID2D1Bitmap>,
    font: &IDWriteTextFormat,
    card: &Card,
    hot: Option<(usize, bool)>,
) {
    let r = card.rect;
    unsafe {
        if hot.is_some() {
            brush.SetColor(&rgba(CARD_HOVER.0, CARD_HOVER.1));
            let bg = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 6.0,
                radiusY: 6.0,
            };
            t.FillRoundedRectangle(&bg, brush);
        }
        // Title row: icon, title, (×).
        let row_top = r.top + CARD_PAD;
        let mid = row_top + TITLE_H / 2.0;
        let icon_rect = D2D_RECT_F {
            left: r.left + CARD_PAD,
            top: mid - SMALL_ICON / 2.0,
            right: r.left + CARD_PAD + SMALL_ICON,
            bottom: mid + SMALL_ICON / 2.0,
        };
        if let Some(icon) = icon {
            t.DrawBitmap(
                icon,
                Some(&icon_rect),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        let close = close_rect(&r);
        let text = D2D_RECT_F {
            left: icon_rect.right + 6.0,
            top: row_top,
            right: close.left - 2.0,
            bottom: row_top + TITLE_H,
        };
        brush.SetColor(&rgba(TEXT.0, TEXT.1));
        t.DrawText(
            &card.title,
            font,
            &text,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        if let Some((_, on_close)) = hot {
            if on_close {
                brush.SetColor(&rgba(CLOSE_HOT.0, CLOSE_HOT.1));
                let bg = D2D1_ROUNDED_RECT {
                    rect: close,
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                t.FillRoundedRectangle(&bg, brush);
            }
            brush.SetColor(&rgba(TEXT.0, TEXT.1));
            let (cx, cy, a) = (
                (close.left + close.right) / 2.0,
                (close.top + close.bottom) / 2.0,
                4.5,
            );
            let line = |x0: f32, y0: f32, x1: f32, y1: f32| {
                t.DrawLine(
                    Vector2 { X: x0, Y: y0 },
                    Vector2 { X: x1, Y: y1 },
                    brush,
                    1.2,
                    None,
                );
            };
            line(cx - a, cy - a, cx + a, cy + a);
            line(cx - a, cy + a, cx + a, cy - a);
        }
        // No picture (Windows wouldn't give one): the app's icon, big, instead.
        if card.thumb == 0
            && let Some(icon) = icon
        {
            let p = card.picture;
            let side = 48.0_f32.min(p.bottom - p.top);
            let (cx, cy) = ((p.left + p.right) / 2.0, (p.top + p.bottom) / 2.0);
            let rect = D2D_RECT_F {
                left: cx - side / 2.0,
                top: cy - side / 2.0,
                right: cx + side / 2.0,
                bottom: cy + side / 2.0,
            };
            t.DrawBitmap(
                icon,
                Some(&rect),
                0.8,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

/// The × button's spot in a card's title row.
fn close_rect(card: &D2D_RECT_F) -> D2D_RECT_F {
    let top = card.top + CARD_PAD + (TITLE_H - CLOSE_SIDE) / 2.0;
    D2D_RECT_F {
        left: card.right - CARD_PAD - CLOSE_SIDE + 3.0,
        top,
        right: card.right - CARD_PAD + 3.0,
        bottom: top + CLOSE_SIDE,
    }
}

/// Lay out one card per window, side by side. `sources` = each window's size (None = no
/// picture), `max_width` = the most the popup may be (logical px). Returns the popup's size
/// and each card's rect and picture rect.
fn layout(
    sources: &[Option<(f32, f32)>],
    max_width: f32,
) -> ((f32, f32), Vec<(D2D_RECT_F, D2D_RECT_F)>) {
    let n = sources.len().max(1) as f32;
    let full = 2.0 * PANEL_PAD + n * CARD_W + (n - 1.0) * CARD_GAP;
    let shrink = ((max_width - 2.0 * PANEL_PAD - (n - 1.0) * CARD_GAP) / (n * CARD_W))
        .clamp(MIN_SHRINK, 1.0);
    let card_w = (CARD_W * shrink).floor();
    let box_w = card_w - 2.0 * CARD_PAD;
    let box_h = (PICTURE_H * shrink).floor();
    let card_h = CARD_PAD + TITLE_H + TITLE_GAP + box_h + CARD_PAD;
    let width = if shrink < 1.0 {
        2.0 * PANEL_PAD + n * card_w + (n - 1.0) * CARD_GAP
    } else {
        full
    };
    let rects = sources
        .iter()
        .enumerate()
        .map(|(i, src)| {
            let left = PANEL_PAD + i as f32 * (card_w + CARD_GAP);
            let rect = D2D_RECT_F {
                left,
                top: PANEL_PAD,
                right: left + card_w,
                bottom: PANEL_PAD + card_h,
            };
            // Fit the window's shape into the box, centred.
            let (sw, sh) = src.unwrap_or((box_w, box_h));
            let k = (box_w / sw).min(box_h / sh);
            let (pw, ph) = ((sw * k).round(), (sh * k).round());
            let bx = left + CARD_PAD;
            let by = PANEL_PAD + CARD_PAD + TITLE_H + TITLE_GAP;
            let picture = D2D_RECT_F {
                left: bx + ((box_w - pw) / 2.0).round(),
                top: by + ((box_h - ph) / 2.0).round(),
                right: bx + ((box_w - pw) / 2.0).round() + pw,
                bottom: by + ((box_h - ph) / 2.0).round() + ph,
            };
            (rect, picture)
        })
        .collect();
    ((width, card_h + 2.0 * PANEL_PAD), rects)
}

/// The visible part of a window, in its own pixels from its top-left corner. Windows 10/11
/// windows have ~8 px invisible resize borders left, right and below (a maximized window's
/// also hang off the screen on every side); DWM's picture includes them as empty space, which
/// showed as extra padding around the picture (user, 3.8). The visible frame is what
/// `DWMWA_EXTENDED_FRAME_BOUNDS` reports. Minimized windows: their rects say nothing useful,
/// so all of it.
fn visible_part(hwnd: HWND, thumb: isize) -> Option<RECT> {
    unsafe {
        if thumb == 0 || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut window = RECT::default();
        GetWindowRect(hwnd, &mut window).ok()?;
        let mut frame = RECT::default();
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut frame as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .ok()?;
        crop(&window, &frame)
    }
}

/// `frame` (screen px) as a rect inside `window`; `None` if it isn't a sensible part of it.
fn crop(window: &RECT, frame: &RECT) -> Option<RECT> {
    let r = RECT {
        left: (frame.left - window.left).max(0),
        top: (frame.top - window.top).max(0),
        right: (frame.right - window.left).min(window.right - window.left),
        bottom: (frame.bottom - window.top).min(window.bottom - window.top),
    };
    (r.right - r.left > 0 && r.bottom - r.top > 0).then_some(r)
}

/// The window's size as DWM sees it (None: no picture).
fn source_size(thumb: isize) -> Option<(f32, f32)> {
    if thumb == 0 {
        return None;
    }
    let size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.ok()?;
    (size.cx > 0 && size.cy > 0).then_some((size.cx as f32, size.cy as f32))
}

fn unregister(cards: &mut [Card]) {
    for card in cards.iter_mut().filter(|c| c.thumb != 0) {
        unsafe {
            let _ = DwmUnregisterThumbnail(card.thumb);
        }
        card.thumb = 0;
    }
}

/// Left and right edge of the monitor at this point (physical px).
fn monitor_span(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            (info.rcMonitor.left, info.rcMonitor.right)
        } else {
            (0, GetSystemMetrics(SM_CXSCREEN))
        }
    }
}

fn monitor_width(x: i32, y: i32) -> i32 {
    let (l, r) = monitor_span(x, y);
    r - l
}

fn font(dwrite: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    unsafe {
        let font = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(font)
    }
}

/// Mouse position in the popup, logical px.
fn mouse(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Clicking it must not activate it (see `Popup::new`).
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wparam.0 == SHOW_TIMER => {
                let _ = KillTimer(Some(hwnd), SHOW_TIMER);
                let pending = with_state(|s| (s.source, s.hovered.clone()));
                if let Some((Some(source), Some(app))) = pending {
                    show(source, &app);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == HIDE_TIMER => {
                let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                // Back on the popup or an icon in the meantime: stay.
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                let mut r = RECT::default();
                let over = GetWindowRect(hwnd, &mut r).is_ok()
                    && cursor.x >= r.left
                    && cursor.x < r.right
                    && cursor.y >= r.top
                    && cursor.y < r.bottom;
                let on_icon = with_state(|s| s.hovered.is_some()) == Some(true);
                if !over && !on_icon {
                    hide();
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                with_state(|s| {
                    let Some(p) = &mut s.popup else {
                        return;
                    };
                    if !p.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        p.tracking = TrackMouseEvent(&mut tme).is_ok();
                    }
                    let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                    let (x, y) = mouse(lparam, p.scale);
                    let hot = p.hit(x, y);
                    p.set_hot(hot);
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_state(|s| {
                    if let Some(p) = &mut s.popup {
                        p.tracking = false;
                        p.set_hot(None);
                    }
                });
                SetTimer(Some(hwnd), HIDE_TIMER, HIDE_DELAY_MS, None);
                LRESULT(0)
            }
            // Click a card: switch to that window. Its ×: close the window (the card goes
            // once it has closed; the app may ask "save changes?" first).
            WM_LBUTTONUP => {
                let target = with_state(|s| {
                    let p = s.popup.as_ref()?;
                    let (x, y) = mouse(lparam, p.scale);
                    let (i, on_close) = p.hit(x, y)?;
                    Some((p.card_window(i)?, on_close))
                })
                .flatten();
                match target {
                    Some((window, true)) => crate::winops::close(window),
                    Some((window, false)) => {
                        hide();
                        crate::winops::activate(window);
                    }
                    None => {}
                }
                LRESULT(0)
            }
            // Middle-click a card: close that window (as on the Windows taskbar).
            WM_MBUTTONUP => {
                let window = with_state(|s| {
                    let p = s.popup.as_ref()?;
                    let (x, y) = mouse(lparam, p.scale);
                    p.card_window(p.hit(x, y)?.0)
                })
                .flatten();
                if let Some(window) = window {
                    crate::winops::close(window);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_side_by_side_pictures_keep_their_shape() {
        let wide = Some((1920.0, 1080.0));
        let tall = Some((600.0, 900.0));
        let ((w, h), rects) = layout(&[wide, tall], 1900.0);
        assert_eq!(w, 2.0 * PANEL_PAD + 2.0 * CARD_W + CARD_GAP);
        assert_eq!(rects.len(), 2);
        assert!(h > PICTURE_H);
        let (card, pic) = rects[0];
        // 16:9 fills the box's width...
        assert_eq!(pic.right - pic.left, CARD_W - 2.0 * CARD_PAD);
        assert!(pic.left >= card.left && pic.right <= card.right);
        // ...the portrait one its height, centred.
        let (card, pic) = rects[1];
        assert_eq!(pic.bottom - pic.top, PICTURE_H);
        let mid = (pic.left + pic.right) / 2.0;
        assert!((mid - (card.left + card.right) / 2.0).abs() <= 1.0);
        assert_eq!(rects[1].0.left, rects[0].0.right + CARD_GAP);
    }

    #[test]
    fn many_windows_shrink_to_fit_the_screen() {
        let ten = vec![Some((800.0, 600.0)); 10];
        let ((w, _), _) = layout(&ten, 1500.0);
        assert!(w <= 1500.0);
        // ...but not below half size (then they run off the edge instead).
        let lots = vec![None; 40];
        let (_, rects) = layout(&lots, 1500.0);
        assert_eq!(
            rects[0].0.right - rects[0].0.left,
            (CARD_W * MIN_SHRINK).floor()
        );
    }

    #[test]
    fn crop_drops_the_invisible_borders() {
        let rect = |left, top, right, bottom| RECT {
            left,
            top,
            right,
            bottom,
        };
        // Maximized at 1920×1080 with a 70 px dock: the window hangs 9 px off every edge.
        let window = rect(-9, -9, 1929, 1019);
        let frame = rect(0, 0, 1920, 1010);
        assert_eq!(crop(&window, &frame), Some(rect(9, 9, 1929, 1019)));
        // Normal window: 7 px borders left/right/bottom, none on top.
        let window = rect(100, 100, 914, 706);
        let frame = rect(107, 100, 907, 699);
        assert_eq!(crop(&window, &frame), Some(rect(7, 0, 807, 599)));
        // Nonsense (e.g. a frame outside the window): no crop.
        assert_eq!(crop(&window, &rect(2000, 0, 2100, 50)), None);
    }

    #[test]
    fn close_button_sits_in_the_title_row() {
        let card = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: CARD_W,
            bottom: 150.0,
        };
        let c = close_rect(&card);
        assert!(c.right <= card.right && c.top >= card.top);
        assert!(c.bottom <= CARD_PAD + TITLE_H + 2.0);
    }
}

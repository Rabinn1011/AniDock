//! Sizes and places: card layout, cropping thumbnails to the visible window, the
//! monitor the popup sits on.

use super::*;

/// Lay out one card per window, side by side. `sources` = each window's size (None = no
/// picture), `max_width` = the most the popup may be (logical px). Returns the popup's size
/// and each card's rect and picture rect.
pub(super) fn layout(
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
pub(crate) fn visible_part(hwnd: HWND, thumb: isize) -> Option<RECT> {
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
pub(super) fn crop(window: &RECT, frame: &RECT) -> Option<RECT> {
    let r = RECT {
        left: (frame.left - window.left).max(0),
        top: (frame.top - window.top).max(0),
        right: (frame.right - window.left).min(window.right - window.left),
        bottom: (frame.bottom - window.top).min(window.bottom - window.top),
    };
    (r.right - r.left > 0 && r.bottom - r.top > 0).then_some(r)
}

/// The window's size as DWM sees it (None: no picture).
pub(crate) fn source_size(thumb: isize) -> Option<(f32, f32)> {
    if thumb == 0 {
        return None;
    }
    let size = unsafe { DwmQueryThumbnailSourceSize(thumb) }.ok()?;
    (size.cx > 0 && size.cy > 0).then_some((size.cx as f32, size.cy as f32))
}

pub(super) fn unregister(cards: &mut [Card]) {
    for card in cards.iter_mut().filter(|c| c.thumb != 0) {
        unsafe {
            let _ = DwmUnregisterThumbnail(card.thumb);
        }
        card.thumb = 0;
    }
}

/// Left and right edge of the monitor at this point (physical px).
pub(crate) fn monitor_span(x: i32, y: i32) -> (i32, i32) {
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

pub(super) fn monitor_width(x: i32, y: i32) -> i32 {
    let (l, r) = monitor_span(x, y);
    r - l
}

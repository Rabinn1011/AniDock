//! Where the rows go, what's under a point, how the picture fits its box. Plain arithmetic
//! (tested in tests.rs).

use super::*;

/// What a row stands for: an app (`entry`), or one of its windows (`entry`, `window`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    App(usize),
    Window(usize, usize),
}

/// One row of the list: its top edge and height (logical px, from the list's top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Row {
    pub kind: Kind,
    pub top: f32,
    pub height: f32,
    /// A thin line in the gap above it (between two apps, while windows are listed).
    pub line_above: bool,
}

/// The rows for apps with these many windows each. `windows` = list each window under an app
/// that has more than one (the user's pick); otherwise one row per app.
pub(super) fn rows(counts: &[usize], windows: bool) -> Vec<Row> {
    let mut out = Vec::new();
    let mut y = 0.0;
    for (i, &n) in counts.iter().enumerate() {
        let line_above = windows && i > 0;
        if line_above {
            y += SEP_GAP;
        }
        out.push(Row {
            kind: Kind::App(i),
            top: y,
            height: APP_ROW,
            line_above,
        });
        y += APP_ROW;
        if windows && n > 1 {
            for k in 0..n {
                out.push(Row {
                    kind: Kind::Window(i, k),
                    top: y,
                    height: WIN_ROW,
                    line_above: false,
                });
                y += WIN_ROW;
            }
        }
    }
    out
}

/// The rows that fit in `max_h`: with every window listed if that fits, else one row per app
/// (the count shows instead), else as many apps as fit. Returns the rows and whether the
/// windows are listed.
pub(super) fn fit(counts: &[usize], max_h: f32) -> (Vec<Row>, bool) {
    let full = rows(counts, true);
    if height(&full) <= max_h {
        return (full, true);
    }
    let mut short = rows(counts, false);
    short.retain(|r| r.top + r.height <= max_h);
    (short, false)
}

/// The list's height.
pub(super) fn height(rows: &[Row]) -> f32 {
    rows.last().map_or(0.0, |r| r.top + r.height)
}

/// The row at `y` (logical px from the list's top), if any; the gaps between apps count for
/// no row.
pub(super) fn row_at(rows: &[Row], y: f32) -> Option<usize> {
    rows.iter().position(|r| y >= r.top && y < r.top + r.height)
}

/// The popup's size for a list `list_h` tall.
pub(super) fn popup_size(list_h: f32) -> (f32, f32) {
    (
        2.0 * PAD + LIST_W + COLUMN_GAP + PREVIEW_W,
        2.0 * PAD + list_h.max(PREVIEW_H),
    )
}

/// The picture box (logical px in the popup).
pub(super) fn picture_box() -> D2D_RECT_F {
    let left = PAD + LIST_W + COLUMN_GAP + BOX_PAD;
    D2D_RECT_F {
        left,
        top: PAD + BOX_PAD,
        right: left + PREVIEW_W - 2.0 * BOX_PAD,
        bottom: PAD + BOX_PAD + BOX_H,
    }
}

/// A `w` × `h` picture fitted into `bx`, keeping its shape, centred.
pub(super) fn fit_picture(bx: D2D_RECT_F, w: f32, h: f32) -> D2D_RECT_F {
    let (bw, bh) = (bx.right - bx.left, bx.bottom - bx.top);
    if w <= 0.0 || h <= 0.0 {
        return bx;
    }
    let k = (bw / w).min(bh / h);
    let (pw, ph) = (w * k, h * k);
    let (cx, cy) = ((bx.left + bx.right) / 2.0, (bx.top + bx.bottom) / 2.0);
    D2D_RECT_F {
        left: cx - pw / 2.0,
        top: cy - ph / 2.0,
        right: cx + pw / 2.0,
        bottom: cy + ph / 2.0,
    }
}

/// The top and bottom of the work area (no taskbar, no appbars: under our top bar) of the
/// monitor at this point, physical px.
pub(super) fn work_span(x: i32, y: i32) -> (i32, i32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            (info.rcWork.top, info.rcWork.bottom)
        } else {
            (0, GetSystemMetrics(SM_CYSCREEN))
        }
    }
}

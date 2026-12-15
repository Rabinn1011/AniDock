//! Where everything in the panel goes (logical px, the panel's top-left = 0,0), and what's
//! under the mouse. Plain arithmetic, so it's tested (tests.rs).

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

/// The panel's width; its edge to its contents; between boxes.
pub const W: f32 = 340.0;
pub const PAD: f32 = 12.0;
pub const GAP: f32 = 8.0;
/// The panel's ink edge, and the boxes'.
pub const EDGE: f32 = 3.0;
pub const BOX_EDGE: f32 = 2.5;
/// The hard shadow down-right of the panel (the window is this much bigger).
pub const SHADOW: f32 = 6.0;
/// The narration box (device), and a row of the device list under it.
pub const CAPTION_H: f32 = 30.0;
pub const DEVICE_ROW: f32 = 30.0;
/// The master box and its mute button.
pub const MASTER_H: f32 = 64.0;
pub const MASTER_BUTTON: f32 = 40.0;
/// An app's row, its icon and its mute button.
pub const ROW_H: f32 = 54.0;
pub const ICON: f32 = 30.0;
pub const BUTTON: f32 = 34.0;
/// Box edge to its contents.
pub const INSET: f32 = 10.0;
/// A slider's track: height, and room for the percentage beside the master's.
pub const TRACK_H: f32 = 12.0;
pub const MASTER_NUMBER_W: f32 = 52.0;
/// The line shown when no app has sound.
pub const EMPTY_H: f32 = 30.0;
/// A slider takes presses this far around its track.
const GRAB: f32 = 9.0;

/// What's at a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    /// The narration box (opens the device list).
    Caption,
    Device(usize),
    MasterMute,
    MasterSlider,
    AppMute(usize),
    AppSlider(usize),
    /// Anywhere else on app row `i` (the wheel turns its volume).
    AppRow(usize),
    /// Anywhere else on the master box.
    Master,
}

/// One app's row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    pub rect: D2D_RECT_F,
    pub icon: D2D_RECT_F,
    /// The name line (name, "playing", the percentage at its right end).
    pub text: D2D_RECT_F,
    pub track: D2D_RECT_F,
    pub mute: D2D_RECT_F,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub caption: D2D_RECT_F,
    /// The dropped-down list's box, and its rows (empty when closed).
    pub list: Option<D2D_RECT_F>,
    pub devices: Vec<D2D_RECT_F>,
    pub master: D2D_RECT_F,
    pub master_mute: D2D_RECT_F,
    pub master_label: D2D_RECT_F,
    pub master_track: D2D_RECT_F,
    pub master_number: D2D_RECT_F,
    pub rows: Vec<Row>,
    /// "No apps are playing sound", when there are none.
    pub empty: Option<D2D_RECT_F>,
}

pub fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn contains(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

fn grown(r: &D2D_RECT_F, dx: f32, dy: f32) -> D2D_RECT_F {
    rect(r.left - dx, r.top - dy, r.right + dx, r.bottom + dy)
}

/// Lay the panel out: the caption box `caption_w` wide (fits the device's name), `devices`
/// listed under it if `list_open`, then the master box and `apps` rows.
pub fn layout(caption_w: f32, devices: usize, list_open: bool, apps: usize) -> Layout {
    let (left, right) = (PAD, W - PAD);
    let mut y = PAD;
    let caption = rect(left, y, (left + caption_w).min(right), y + CAPTION_H);
    y = caption.bottom + GAP;
    let mut list = None;
    let mut rows_of_list = Vec::new();
    if list_open && devices > 0 {
        let bx = rect(
            left,
            y - GAP / 2.0,
            right,
            y - GAP / 2.0 + devices as f32 * DEVICE_ROW + 2.0 * BOX_EDGE,
        );
        for i in 0..devices {
            let top = bx.top + BOX_EDGE + i as f32 * DEVICE_ROW;
            rows_of_list.push(rect(
                bx.left + BOX_EDGE,
                top,
                bx.right - BOX_EDGE,
                top + DEVICE_ROW,
            ));
        }
        y = bx.bottom + GAP;
        list = Some(bx);
    }

    let master = rect(left, y, right, y + MASTER_H);
    let mid = (master.top + master.bottom) / 2.0;
    let master_mute = rect(
        master.left + INSET,
        mid - MASTER_BUTTON / 2.0,
        master.left + INSET + MASTER_BUTTON,
        mid + MASTER_BUTTON / 2.0,
    );
    let master_number = rect(
        master.right - INSET - MASTER_NUMBER_W,
        master.top,
        master.right - INSET,
        master.bottom,
    );
    let track_left = master_mute.right + INSET;
    let track_right = master_number.left - 6.0;
    let master_label = rect(track_left, master.top + 10.0, track_right, master.top + 28.0);
    let master_track = rect(
        track_left,
        master.top + 36.0,
        track_right,
        master.top + 36.0 + TRACK_H,
    );
    y = master.bottom;

    let mut rows = Vec::with_capacity(apps);
    for _ in 0..apps {
        y += GAP;
        let r = rect(left, y, right, y + ROW_H);
        let mid = (r.top + r.bottom) / 2.0;
        let icon = rect(
            r.left + INSET,
            mid - ICON / 2.0,
            r.left + INSET + ICON,
            mid + ICON / 2.0,
        );
        let mute = rect(
            r.right - INSET - BUTTON,
            mid - BUTTON / 2.0,
            r.right - INSET,
            mid + BUTTON / 2.0,
        );
        let inner = (icon.right + INSET, mute.left - INSET);
        rows.push(Row {
            rect: r,
            icon,
            text: rect(inner.0, r.top + 7.0, inner.1, r.top + 25.0),
            track: rect(inner.0, r.top + 31.0, inner.1, r.top + 31.0 + TRACK_H),
            mute,
        });
        y = r.bottom;
    }
    let empty = (apps == 0).then(|| {
        let r = rect(left, y + GAP, right, y + GAP + EMPTY_H);
        y = r.bottom;
        r
    });
    Layout {
        w: W,
        h: y + PAD,
        caption,
        list,
        devices: rows_of_list,
        master,
        master_mute,
        master_label,
        master_track,
        master_number,
        rows,
        empty,
    }
}

impl Layout {
    /// What's at (`x`, `y`). Sliders take presses a little around their tracks.
    pub fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if contains(&self.caption, x, y) {
            return Some(Hit::Caption);
        }
        if let Some(i) = self.devices.iter().position(|r| contains(r, x, y)) {
            return Some(Hit::Device(i));
        }
        if contains(&self.master, x, y) {
            return Some(if contains(&self.master_mute, x, y) {
                Hit::MasterMute
            } else if contains(&grown(&self.master_track, 6.0, GRAB), x, y) {
                Hit::MasterSlider
            } else {
                Hit::Master
            });
        }
        for (i, r) in self.rows.iter().enumerate() {
            if contains(&r.rect, x, y) {
                return Some(if contains(&r.mute, x, y) {
                    Hit::AppMute(i)
                } else if contains(&grown(&r.track, 6.0, GRAB), x, y) {
                    Hit::AppSlider(i)
                } else {
                    Hit::AppRow(i)
                });
            }
        }
        None
    }

    /// The track of a slider (master or app row `i`).
    pub fn track(&self, slider: Hit) -> Option<D2D_RECT_F> {
        match slider {
            Hit::MasterSlider => Some(self.master_track),
            Hit::AppSlider(i) => self.rows.get(i).map(|r| r.track),
            _ => None,
        }
    }
}

/// The level (0..1) at `x` on `track`, in whole percents.
pub fn level_at(track: &D2D_RECT_F, x: f32) -> f32 {
    let width = (track.right - track.left).max(1.0);
    let level = ((x - track.left) / width).clamp(0.0, 1.0);
    (level * 100.0).round() / 100.0
}

/// A level moved by `notches` wheel notches of `step`, in whole percents, inside 0..1.
pub fn stepped(level: f32, notches: i32, step: f32) -> f32 {
    let percent = ((level + notches as f32 * step) * 100.0).round();
    (percent / 100.0).clamp(0.0, 1.0)
}

//! Where everything in the panel goes (logical px, the panel's top-left = 0,0), and what's
//! under the mouse. Plain arithmetic, so it's tested (tests.rs).
//!
//! Look "A · Mixer list" with B's striped sliders (user, 2026-12-15, after trying B: B's boxed
//! rows were too heavy, and the panel too wide at 340 px).

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

/// The panel's width; its edge to its contents.
pub const W: f32 = 288.0;
pub const PAD: f32 = 12.0;
/// The device row, and a row of the device list under it.
pub const CAPTION_H: f32 = 34.0;
pub const DEVICE_ROW: f32 = 30.0;
/// The master row, and an app's row.
pub const MASTER_H: f32 = 44.0;
pub const ROW_H: f32 = 40.0;
/// Between app rows.
pub const ROW_GAP: f32 = 8.0;
/// App icons and the (round-cornered, borderless) mute buttons.
pub const ICON: f32 = 32.0;
pub const BUTTON: f32 = 32.0;
/// Icon or button to the text and slider beside it.
pub const INSET: f32 = 10.0;
/// A slider's track height (room for the stripes).
pub const TRACK_H: f32 = 8.0;
/// The master's percentage column.
pub const MASTER_NUMBER_W: f32 = 42.0;
/// The "APPS" heading, and the line shown when no app has sound.
pub const HEADING_H: f32 = 14.0;
pub const EMPTY_H: f32 = 28.0;
/// A slider takes presses this far around its track.
const GRAB: f32 = 9.0;

/// What's at a point.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    /// The device row (opens the device list).
    Caption,
    Device(usize),
    MasterMute,
    MasterSlider,
    AppMute(usize),
    AppSlider(usize),
    /// Anywhere else on app row `i` (the wheel turns its volume).
    AppRow(usize),
    /// Anywhere else on the master row.
    Master,
}

/// One app's row.
#[derive(Clone, Copy, Debug, Default)]
pub struct Row {
    pub rect: D2D_RECT_F,
    pub icon: D2D_RECT_F,
    /// The name line (name, a dot while playing, "paused", the percentage at its right end).
    pub text: D2D_RECT_F,
    pub track: D2D_RECT_F,
    pub mute: D2D_RECT_F,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    pub caption: D2D_RECT_F,
    /// The dropped-down list's rows (empty when closed).
    pub devices: Vec<D2D_RECT_F>,
    pub master: D2D_RECT_F,
    pub master_mute: D2D_RECT_F,
    pub master_label: D2D_RECT_F,
    pub master_track: D2D_RECT_F,
    pub master_number: D2D_RECT_F,
    /// The thin line under the master row, and the "APPS" heading.
    pub divider: f32,
    pub heading: D2D_RECT_F,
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

/// A square of `size` at the left (or right) end of `row`, centred on it vertically.
fn square_at(row: &D2D_RECT_F, size: f32, right_end: bool) -> D2D_RECT_F {
    let mid = (row.top + row.bottom) / 2.0;
    let left = if right_end {
        row.right - size
    } else {
        row.left
    };
    rect(left, mid - size / 2.0, left + size, mid + size / 2.0)
}

/// Lay the panel out: the device row, `devices` listed under it if `list_open`, the master
/// row, a line, "APPS", then `apps` rows.
pub fn layout(devices: usize, list_open: bool, apps: usize) -> Layout {
    let (left, right) = (PAD, W - PAD);
    let mut y = PAD;
    let caption = rect(left, y, right, y + CAPTION_H);
    y = caption.bottom + 8.0;
    let mut list = Vec::new();
    if list_open {
        for i in 0..devices {
            let top = y - 4.0 + i as f32 * DEVICE_ROW;
            list.push(rect(left, top, right, top + DEVICE_ROW));
        }
        if devices > 0 {
            y += devices as f32 * DEVICE_ROW + 4.0;
        }
    }

    let master = rect(left, y, right, y + MASTER_H);
    let master_mute = square_at(&master, BUTTON, false);
    let master_number = rect(right - MASTER_NUMBER_W, master.top, right, master.bottom);
    let (inner_left, inner_right) = (master_mute.right + INSET, master_number.left - 8.0);
    let master_label = rect(inner_left, master.top + 3.0, inner_right, master.top + 21.0);
    let master_track = rect(
        inner_left,
        master.top + 27.0,
        inner_right,
        master.top + 27.0 + TRACK_H,
    );
    y = master.bottom + 10.0;
    let divider = y;
    y += 10.0;
    let heading = rect(left, y, right, y + HEADING_H);
    y = heading.bottom + 6.0;

    let mut rows = Vec::with_capacity(apps);
    for i in 0..apps {
        if i > 0 {
            y += ROW_GAP;
        }
        let r = rect(left, y, right, y + ROW_H);
        let icon = square_at(&r, ICON, false);
        let mute = square_at(&r, BUTTON, true);
        let (inner_left, inner_right) = (icon.right + INSET, mute.left - 8.0);
        rows.push(Row {
            rect: r,
            icon,
            text: rect(inner_left, r.top + 1.0, inner_right, r.top + 20.0),
            track: rect(inner_left, r.top + 26.0, inner_right, r.top + 26.0 + TRACK_H),
            mute,
        });
        y = r.bottom;
    }
    let empty = (apps == 0).then(|| {
        let r = rect(left, y, right, y + EMPTY_H);
        y = r.bottom;
        r
    });
    Layout {
        w: W,
        h: y + PAD,
        caption,
        devices: list,
        master,
        master_mute,
        master_label,
        master_track,
        master_number,
        divider,
        heading,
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

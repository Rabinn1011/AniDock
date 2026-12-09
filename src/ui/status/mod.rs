//! The status island (3.2–3.3): a small bar of its own in the bottom-right corner, like the
//! right end of Windows' taskbar:
//!
//!   ╭──────────────────────────────╮
//!   │ (wifi) (volume) (battery 83%) │  1:10 PM  │
//!   │                               │ 11/27/2026│
//!   ╰──────────────────────────────╯
//!     quick group → Quick Settings      clock → notification center + calendar
//!
//! The tray (3.4) joins it on the left later.
//!
//! Drawn on the dock's own surface (our window spans the whole screen width), so it costs no
//! extra window or GPU memory; the app adds its rectangle to the window region.
//!
//! Clock text comes from Windows itself (`GetTimeFormatEx` / `GetDateFormatEx` with the user's
//! locale), so 12/24-hour time and the date order follow the user's own settings. It's
//! refreshed once a minute, just after the minute turns (app/mod.rs `CLOCK_TIMER`). The quick
//! icons are our own shapes (original-art rule; the anime theme can restyle them) and change
//! only when Windows reports a change (quick.rs).

pub mod battery;
pub mod privacy;
pub mod quick;

mod clock;
mod draw;
#[cfg(test)]
mod tests;

// The files call each other's functions; these make them visible in all of them.
pub use clock::ms_to_next_minute;
use clock::*;

use std::cell::RefCell;

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_SSHORTDATE,
    TIME_NOSECONDS,
};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::anim::dust;
use crate::anim::{Squash, Tween, ease_out_cubic};
use crate::render::cache::Cached;
use crate::render::ink::ink;
use crate::theme::{self, Role, Tone};
use crate::ui::dock::BAR_HEIGHT;
use quick::Net;

/// Padding inside the island's ends (logical px).
const PAD: f32 = 12.0;
/// Gap between the island and the show-desktop sliver at the screen's right edge.
const RIGHT_GAP: f32 = 6.0 + crate::ui::corner::WIDTH;
/// Text size and line height (Windows 11's clock uses the same size).
const FONT_SIZE: f32 = 12.0;
const LINE: f32 = 16.0;
/// Hover highlight fade (seconds).
const HOVER_FADE: f32 = 0.12;
/// Quick icons: box size for Wi-Fi and speaker, the battery's width, the gap between icons,
/// between the battery and its percentage, and between the quick group and the clock.
const ICON: f32 = 16.0;
const BATTERY_W: f32 = 20.0;
const ICON_GAP: f32 = 10.0;
const TEXT_GAP: f32 = 4.0;
const GROUP_GAP: f32 = 14.0;
/// The tray's `^` button at the island's left end (3.4): its width.
const CHEVRON_W: f32 = 14.0;

/// Colours: roles the theme fills in (6.1), with how strongly each is painted.
const INK: Tone = (Role::Ink, 0.92);
const DIM: Tone = (Role::Ink, 0.28);
/// Status colours (user request, 3.7): red = critical / disconnected, amber = getting low,
/// green = charging. Soft tones that read on the dark (or blurred) bar.
const RED: Tone = (Role::Bad, 1.0);
const AMBER: Tone = (Role::Warn, 1.0);
const GREEN: Tone = (Role::Good, 1.0);

/// Where the status items live (8.0a).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    /// The island in the dock's bottom-right corner, on its own bar surface; the clock on two
    /// lines (time over date).
    Island,
    /// The right end of the top bar, `height` logical px tall; no surface of its own (the bar
    /// paints the strip), the clock on one line ("Wed 2 Dec  17:59", the date dimmer). With
    /// `centre` (user, 8.0b) the clock sits alone in the middle of the bar instead.
    Bar { height: f32, centre: bool },
}

/// Gap between the top bar's status items and the screen's right edge, and between its date and
/// time (logical px).
const BAR_RIGHT_GAP: f32 = 6.0;
const DATE_GAP: f32 = 6.0;

/// The buttons in the island, left to right.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    /// `^` → Windows' hidden-icons flyout (the tray).
    Tray,
    /// Wi-Fi / volume / battery → Windows' Quick Settings.
    Quick,
    /// Clock → notification center + calendar.
    Clock,
}

pub struct Status {
    dwrite: Option<IDWriteFactory>,
    font: Option<IDWriteTextFormat>,
    form: Form,
    time: String,
    date: String,
    /// The clock's two pieces, laid out (measured) for drawing, and their widths: time and
    /// date (island, two lines), or date and time (bar, side by side).
    lines: Vec<(IDWriteTextLayout, f32)>,
    clock_w: f32,
    quick: quick::State,
    /// "83%" next to the battery, laid out, and its width.
    battery_text: Option<(IDWriteTextLayout, f32)>,
    quick_w: f32,
    surface: (f32, f32),
    /// Hover highlight per part: [Tray, Quick, Clock].
    hover: [Tween; 3],
    /// Squash & stretch per part while pressed / just let go (6.4).
    squash: [Squash; 3],
    /// Hover trail, like the dock's (3.7): on/off, the mouse's x while over the island, and
    /// the island's own dust.
    trail: bool,
    /// The hover trail in the top bar too (its own switch, user: off unless asked).
    bar_trail: bool,
    pointer: Option<f32>,
    sweep: dust::Sweep,
    puffs: dust::Puffs,
    /// The island's content, drawn once per change (6.0a). A `RefCell` because painting only
    /// borrows the island.
    content: RefCell<Cached<ContentKey>>,
}

/// What the cached content was drawn for: time, date, quick state, width, height.
type ContentKey = (String, String, quick::State, f32, f32);

impl Default for Status {
    fn default() -> Self {
        let dwrite: Option<IDWriteFactory> =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
        let font = dwrite.as_ref().and_then(|d| clock_font(d, FONT_SIZE).ok());
        let mut status = Self {
            dwrite,
            font,
            form: Form::Island,
            time: String::new(),
            date: String::new(),
            lines: Vec::new(),
            clock_w: 0.0,
            quick: quick::State::default(),
            battery_text: None,
            quick_w: 0.0,
            surface: (0.0, 0.0),
            hover: [Tween::new(0.0, HOVER_FADE, ease_out_cubic); 3],
            squash: [Squash::default(); 3],
            trail: false,
            bar_trail: false,
            pointer: None,
            sweep: dust::Sweep::default(),
            puffs: dust::Puffs::default(),
            content: RefCell::default(),
        };
        status.measure_quick();
        status
    }
}

impl Status {
    /// Re-read the clock. Returns true if the text changed (needs a frame).
    pub fn refresh(&mut self) -> bool {
        let now = unsafe { GetLocalTime() };
        let time = format_time(&now);
        let date = match self.form {
            Form::Island => format_date(&now),
            Form::Bar { .. } => format_bar_date(&now),
        };
        if time == self.time && date == self.date {
            return false;
        }
        self.time = time;
        self.date = date;
        let order = match self.form {
            Form::Island => [&self.time, &self.date],
            Form::Bar { .. } => [&self.date, &self.time],
        };
        let lines: Vec<_> = order
            .into_iter()
            .filter_map(|text| self.layout(text))
            .collect();
        self.lines = lines;
        let widths = self.lines.iter().map(|(_, w)| *w);
        self.clock_w = match self.form {
            Form::Island => widths.fold(0.0, f32::max),
            Form::Bar { .. } => widths.sum::<f32>() + DATE_GAP,
        }
        .ceil();
        true
    }

    /// Move the status items to the island or the top bar (8.0a). Returns true if that changed
    /// anything (redraw wherever they are now).
    pub fn set_form(&mut self, form: Form) -> bool {
        if form == self.form {
            return false;
        }
        self.form = form;
        self.pointer = None;
        self.puffs.clear();
        self.theme_changed(); // another font size: lay everything out again
        true
    }

    /// Is it in the top bar?
    pub fn on_top(&self) -> bool {
        matches!(self.form, Form::Bar { .. })
    }

    /// The height the items are laid out in: the dock's bar, or the top bar.
    fn height(&self) -> f32 {
        match self.form {
            Form::Island => BAR_HEIGHT,
            Form::Bar { height, .. } => height,
        }
    }

    /// Is the clock on its own in the middle of the top bar?
    fn clock_centred(&self) -> bool {
        matches!(self.form, Form::Bar { centre: true, .. })
    }

    /// The centred clock's own rectangle (surface coordinates), or `None` when it's part of the
    /// group at the right.
    fn clock_rect(&self) -> Option<D2D_RECT_F> {
        if !self.clock_centred() {
            return None;
        }
        let cx = (self.surface.0 / 2.0).round();
        let half = self.clock_w / 2.0 + PAD;
        Some(D2D_RECT_F {
            left: cx - half,
            top: 0.0,
            right: cx + half,
            bottom: self.height(),
        })
    }

    /// The centred clock's right edge, if it's centred (the top bar's widgets stop short of it).
    pub fn centre_clock_right(&self) -> Option<f32> {
        self.clock_rect().map(|c| c.right)
    }

    /// The leftmost edge of anything the status items draw (the top bar's app name stops short
    /// of it).
    pub fn leftmost(&self) -> f32 {
        let r = self.rect().left;
        self.clock_rect().map_or(r, |c| c.left.min(r))
    }

    /// Text size: Windows 11's clock size in the island; in the top bar it grows a little with
    /// the bar (12 at the slimmest, 15 at the roomiest).
    fn font_size(&self) -> f32 {
        match self.form {
            Form::Island => FONT_SIZE,
            Form::Bar { height, .. } => (height * 0.38).clamp(12.0, 15.0),
        }
    }

    /// New network / volume / battery state. Returns true if anything drawn changed.
    pub fn set_quick(&mut self, state: quick::State) -> bool {
        if state == self.quick {
            return false;
        }
        let percent_changed =
            state.battery.map(|b| b.percent) != self.quick.battery.map(|b| b.percent);
        self.quick = state;
        if percent_changed {
            self.battery_text = state
                .battery
                .and_then(|b| self.layout(&format!("{}%", b.percent)));
        }
        self.measure_quick();
        true
    }

    /// Lay out one line of text in the island's font: (layout, width).
    fn layout(&self, text: &str) -> Option<(IDWriteTextLayout, f32)> {
        let (dwrite, font) = (self.dwrite.as_ref()?, self.font.as_ref()?);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { dwrite.CreateTextLayout(&wide, font, 400.0, LINE) }.ok()?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut metrics) }.ok()?;
        Some((layout, metrics.widthIncludingTrailingWhitespace))
    }

    /// Width of the quick group: the privacy icons in use, Wi-Fi, speaker (if there's an output
    /// device), battery and its percentage (if there's a battery).
    fn measure_quick(&mut self) {
        let mut w = self.privacy_w() + ICON;
        if self.quick.volume.is_some() {
            w += ICON_GAP + ICON;
        }
        if self.quick.battery.is_some() {
            w += ICON_GAP + BATTERY_W;
            if let Some((_, text_w)) = &self.battery_text {
                w += TEXT_GAP + text_w;
            }
        }
        self.quick_w = w.ceil();
    }

    /// The drawing surface's size (logical px). Call before `rect` / `paint`.
    pub fn set_surface(&mut self, size: D2D_SIZE_F) {
        self.surface = (size.width, size.height);
    }

    fn width(&self) -> f32 {
        let clock = if self.clock_centred() {
            0.0 // it has its own place in the middle
        } else {
            GROUP_GAP + self.clock_w
        };
        PAD + CHEVRON_W + ICON_GAP + self.quick_w + clock + PAD
    }

    /// Where the island is (surface coordinates, logical px): bottom-right, level with the
    /// dock's bar — or the top bar's right end.
    pub fn rect(&self) -> D2D_RECT_F {
        let (w, h) = self.surface;
        match self.form {
            Form::Island => {
                let right = w - RIGHT_GAP;
                D2D_RECT_F {
                    left: right - self.width(),
                    top: h - BAR_HEIGHT,
                    right,
                    bottom: h,
                }
            }
            Form::Bar { height, .. } => {
                let right = w - BAR_RIGHT_GAP;
                D2D_RECT_F {
                    left: right - self.width(),
                    top: 0.0,
                    right,
                    bottom: height,
                }
            }
        }
    }

    /// Privacy icons in use (privacy.rs): each sensor with its icon's left edge (surface x),
    /// left to right, right after the `^`.
    fn privacy_icons(&self) -> impl Iterator<Item = (privacy::Sensor, f32)> + '_ {
        let left = self.rect().left + PAD + CHEVRON_W + ICON_GAP;
        privacy::Sensor::ALL
            .into_iter()
            .zip(self.quick.privacy)
            .filter(|&(_, on)| on)
            .enumerate()
            .map(move |(i, (sensor, _))| (sensor, left + i as f32 * (ICON + ICON_GAP)))
    }

    /// Room the privacy icons take, gaps included.
    fn privacy_w(&self) -> f32 {
        self.quick.privacy.iter().filter(|&&on| on).count() as f32 * (ICON + ICON_GAP)
    }

    /// The network icon's left edge (surface x): after the `^` and the privacy icons.
    fn net_left(&self) -> f32 {
        self.rect().left + PAD + CHEVRON_W + ICON_GAP + self.privacy_w()
    }

    /// Which privacy icon is at (`x`, `y`) (window coordinates), if any.
    pub fn privacy_at(&self, x: f32, y: f32) -> Option<privacy::Sensor> {
        self.privacy_icons()
            .find(|&(_, left)| self.in_span(Some((left, left + ICON)), x, y))
            .map(|(sensor, _)| sensor)
    }

    /// Where a privacy icon's hover label goes (like the battery's).
    pub fn privacy_label_spot(&self, sensor: privacy::Sensor) -> Option<(f32, f32)> {
        let (_, left) = self.privacy_icons().find(|&(s, _)| s == sensor)?;
        self.label_spot((left, left + ICON))
    }

    /// Where the `^` button ends and the quick group begins (surface x).
    fn tray_end(&self) -> f32 {
        self.rect().left + PAD + CHEVRON_W + ICON_GAP / 2.0
    }

    /// Where the quick group ends and the clock begins (surface x). With the clock centred,
    /// the quick group runs to the right end.
    fn split(&self) -> f32 {
        if self.clock_centred() {
            return self.rect().right;
        }
        self.rect().left + PAD + CHEVRON_W + ICON_GAP + self.quick_w + GROUP_GAP / 2.0
    }

    /// Which part of the island is at (`x`, `y`) (window coordinates), if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if let Some(c) = self.clock_rect()
            && x >= c.left
            && x < c.right
            && y >= c.top
            && y < c.bottom
        {
            return Some(Part::Clock);
        }
        let r = self.rect();
        if x < r.left || x >= r.right || y < r.top || y >= r.bottom {
            return None;
        }
        Some(if x < self.tray_end() {
            Part::Tray
        } else if x < self.split() {
            Part::Quick
        } else {
            Part::Clock
        })
    }

    /// The battery and its percentage (surface x: left, right), if there's a battery. Same
    /// arithmetic as `draw`: ^, gap, network, [gap, speaker], gap, battery, text.
    fn battery_span(&self) -> Option<(f32, f32)> {
        self.quick.battery?;
        let mut x = self.net_left() + ICON;
        if self.quick.volume.is_some() {
            x += ICON_GAP + ICON;
        }
        let left = x + ICON_GAP;
        let text = self
            .battery_text
            .as_ref()
            .map_or(0.0, |(_, w)| TEXT_GAP + w);
        Some((left, left + BATTERY_W + text))
    }

    /// The speaker (surface x: left, right), if there's an output device. Same arithmetic as
    /// `draw`: ^, gap, network, gap, speaker.
    fn speaker_span(&self) -> Option<(f32, f32)> {
        self.quick.volume?;
        let left = self.net_left() + ICON + ICON_GAP;
        Some((left, left + ICON))
    }

    /// Is (`x`, `y`) (window coordinates) within `span`, give or take half the gap on each
    /// side (no dead space between the icons)?
    fn in_span(&self, span: Option<(f32, f32)>, x: f32, y: f32) -> bool {
        let Some((left, right)) = span else {
            return false;
        };
        let r = self.rect();
        x >= left - ICON_GAP / 2.0 && x < right + ICON_GAP / 2.0 && y >= r.top && y < r.bottom
    }

    /// Where a click effect (6.3+, anim/fx) plays for a click at `x` on `part`: the middle of
    /// the `^`, of the quick icon nearest `x` (network, speaker, battery), or of the clock
    /// (surface coordinates).
    pub fn fx_spot(&self, part: Part, x: f32) -> (f32, f32) {
        let r = self.rect();
        let y = r.top + self.height() / 2.0;
        let left = r.left + PAD;
        let cx = match part {
            Part::Tray => left + CHEVRON_W / 2.0,
            Part::Clock => match self.clock_rect() {
                Some(c) => (c.left + c.right) / 2.0,
                None => (self.split() + r.right - PAD) / 2.0,
            },
            Part::Quick => {
                let network = self.net_left() + ICON / 2.0;
                let speaker = self.speaker_span().map(|(l, r)| (l + r) / 2.0);
                let battery = self.battery_span().map(|(l, _)| l + BATTERY_W / 2.0);
                let privacy = self.privacy_icons().map(|(_, l)| Some(l + ICON / 2.0));
                [Some(network), speaker, battery]
                    .into_iter()
                    .chain(privacy)
                    .flatten()
                    .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
                    .unwrap_or(network)
            }
        };
        (cx, y)
    }

    /// Is the mouse at (`x`, `y`) (window coordinates) on the battery (or its percentage)?
    pub fn on_battery(&self, x: f32, y: f32) -> bool {
        self.in_span(self.battery_span(), x, y)
    }

    /// Is the mouse at (`x`, `y`) on the speaker? (5.7: scroll = volume; a click opens Quick Settings.)
    pub fn on_speaker(&self, x: f32, y: f32) -> bool {
        self.in_span(self.speaker_span(), x, y)
    }

    /// Where the battery's hover label goes: its centre x and the label's bottom edge, 8 px
    /// above the island — or, in the top bar, its top edge 8 px below the bar (window
    /// coordinates).
    pub fn battery_label_spot(&self) -> Option<(f32, f32)> {
        self.label_spot(self.battery_span()?)
    }

    /// Where the speaker's hover label goes (like the battery's).
    pub fn speaker_label_spot(&self) -> Option<(f32, f32)> {
        self.label_spot(self.speaker_span()?)
    }

    fn label_spot(&self, (left, right): (f32, f32)) -> Option<(f32, f32)> {
        let r = self.rect();
        let y = match self.form {
            Form::Island => r.top - 8.0,
            Form::Bar { .. } => r.bottom + 8.0,
        };
        Some(((left + right) / 2.0, y))
    }

    /// The mouse is over `part` (or not over the island). Returns true if that needs a redraw.
    pub fn set_hover(&mut self, part: Option<Part>) -> bool {
        let mut changed = false;
        let parts = [Part::Tray, Part::Quick, Part::Clock];
        for (p, tween) in parts.into_iter().zip(&mut self.hover) {
            let target = if part == Some(p) { 1.0 } else { 0.0 };
            if tween.target() != target {
                tween.set_target(target);
                changed = true;
            }
        }
        changed
    }

    /// The mouse button went down on `part`: it squashes (6.4, at the *subtle* effect level
    /// and up). Returns true if that needs a frame.
    pub fn press(&mut self, part: Part) -> bool {
        if !crate::anim::fx::allows(theme::Preset::Subtle) {
            return false;
        }
        self.squash[part as usize].press();
        true
    }

    /// The button came up: the pressed part springs back. True if one was pressed.
    pub fn release(&mut self) -> bool {
        let mut any = false;
        for s in self.squash.iter_mut().filter(|s| s.is_held()) {
            s.release();
            any = true;
        }
        any
    }

    /// The theme changed (6.1): re-make the font with the theme's and lay the text out again
    /// (another font = other widths).
    pub fn theme_changed(&mut self) {
        let size = self.font_size();
        self.font = self.dwrite.as_ref().and_then(|d| clock_font(d, size).ok());
        self.time.clear(); // so `refresh` lays the clock out again
        self.refresh();
        self.battery_text = self
            .quick
            .battery
            .and_then(|b| self.layout(&format!("{}%", b.percent)));
        self.measure_quick();
    }

    /// Switch the hover trail on or off (same setting as the dock's).
    pub fn set_trail(&mut self, on: bool) {
        self.trail = on;
        if !on {
            self.puffs.clear();
        }
    }

    /// The top bar's own trail switch (it also needs the dock's, which carries the effect level).
    pub fn set_bar_trail(&mut self, on: bool) {
        self.bar_trail = on;
        if !on && self.on_top() {
            self.puffs.clear();
        }
    }

    /// Does the trail play where the items are now?
    fn trail_here(&self) -> bool {
        self.trail && (!self.on_top() || self.bar_trail)
    }

    /// The mouse is at (`x`, `y`) (window coordinates, logical px), or gone (`None`). Returns
    /// true if that needs a frame (the trail follows every move over the island).
    pub fn set_pointer(&mut self, at: Option<(f32, f32)>) -> bool {
        // Over the island's items. In the top bar: anywhere along the bar (user, 8.0c: the trail
        // only played over the status items, not the widgets or the clock) — this is the bar's
        // one trail.
        let inside = |r: D2D_RECT_F, (x, y): (f32, f32)| {
            x >= r.left && x <= r.right && y >= r.top && y <= r.bottom
        };
        let r = self.rect();
        let on_top = self.on_top();
        let h = self.height();
        let x = at
            .filter(|&p| inside(r, p) || (on_top && p.1 >= 0.0 && p.1 <= h))
            .map(|(x, _)| x);
        let changed = self.trail_here() && x != self.pointer;
        self.pointer = x;
        changed
    }

    /// Advance animations; true while something still moves.
    pub fn tick(&mut self, dt: f32) -> bool {
        // `|` (not `||`): step them all.
        let mut moving = self
            .hover
            .iter_mut()
            .fold(false, |moving, t| t.step(dt) | moving);
        for s in &mut self.squash {
            moving |= s.step(dt);
        }
        moving |= self.puffs.step(dt);
        // Along the floor: the island's (as on the dock), or just above the top bar's bottom
        // line (the puffs rise ~20 px: they stay inside the 28 px bar).
        let floor = match self.form {
            Form::Island => dust::TRAIL_Y,
            Form::Bar { height, .. } => height - 5.0,
        };
        let y = self.rect().top + floor;
        let pointer = self.pointer.filter(|_| self.trail_here());
        moving |= self.sweep.kick(pointer, dt, y, &mut self.puffs);
        moving
    }
}

// ---- Icons: our own shapes, centred on (cx, cy), about 16 logical px. ----

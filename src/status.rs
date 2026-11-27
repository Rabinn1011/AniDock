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
//! extra window or GPU memory; main.rs adds its rectangle to the window region.
//!
//! Clock text comes from Windows itself (`GetTimeFormatEx` / `GetDateFormatEx` with the user's
//! locale), so 12/24-hour time and the date order follow the user's own settings. It's
//! refreshed once a minute, just after the minute turns (main.rs `CLOCK_TIMER`). The quick
//! icons are our own shapes (original-art rule; the anime theme can restyle them) and change
//! only when Windows reports a change (quick.rs).

use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{
    DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS,
};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::core::{PCWSTR, Result, w};
use windows_numerics::Vector2;

use crate::anim::{Tween, ease_out_cubic};
use crate::dock::BAR_HEIGHT;
use crate::fx;
use crate::quick::{self, Net};
use crate::render::rgba;

/// Padding inside the island's ends (logical px).
const PAD: f32 = 12.0;
/// Gap between the island and the show-desktop sliver at the screen's right edge.
const RIGHT_GAP: f32 = 6.0 + crate::corner::WIDTH;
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

/// Colours (theme engine comes in 6.1).
const INK: (u32, f32) = (0xFFFFFF, 0.92);
const DIM: (u32, f32) = (0xFFFFFF, 0.28);
/// Status colours (user request, 3.7): red = critical / disconnected, amber = getting low,
/// green = charging. Soft tones that read on the dark (or blurred) bar.
const RED: (u32, f32) = (0xFF6B6B, 1.0);
const AMBER: (u32, f32) = (0xFFB84D, 1.0);
const GREEN: (u32, f32) = (0x5BD97A, 1.0);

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
    time: String,
    date: String,
    /// The clock's two lines, laid out (measured) for drawing, and their widths.
    lines: Vec<(IDWriteTextLayout, f32)>,
    clock_w: f32,
    quick: quick::State,
    /// "83%" next to the battery, laid out, and its width.
    battery_text: Option<(IDWriteTextLayout, f32)>,
    quick_w: f32,
    surface: (f32, f32),
    /// Hover highlight per part: [Quick, Clock].
    hover: [Tween; 3],
    /// Hover trail, like the dock's (3.7): on/off, the mouse's x while over the island, and
    /// the island's own dust.
    trail: bool,
    pointer: Option<f32>,
    sweep: fx::Sweep,
    puffs: fx::Puffs,
}

impl Default for Status {
    fn default() -> Self {
        let dwrite: Option<IDWriteFactory> =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
        let font = dwrite.as_ref().and_then(|d| clock_font(d).ok());
        let mut status = Self {
            dwrite,
            font,
            time: String::new(),
            date: String::new(),
            lines: Vec::new(),
            clock_w: 0.0,
            quick: quick::State::default(),
            battery_text: None,
            quick_w: 0.0,
            surface: (0.0, 0.0),
            hover: [Tween::new(0.0, HOVER_FADE, ease_out_cubic); 3],
            trail: false,
            pointer: None,
            sweep: fx::Sweep::default(),
            puffs: fx::Puffs::default(),
        };
        status.measure_quick();
        status
    }
}

impl Status {
    /// Re-read the clock. Returns true if the text changed (needs a frame).
    pub fn refresh(&mut self) -> bool {
        let now = unsafe { GetLocalTime() };
        let (time, date) = (format_time(&now), format_date(&now));
        if time == self.time && date == self.date {
            return false;
        }
        self.time = time;
        self.date = date;
        let lines: Vec<_> = [&self.time, &self.date]
            .into_iter()
            .filter_map(|text| self.layout(text))
            .collect();
        self.lines = lines;
        self.clock_w = self
            .lines
            .iter()
            .map(|(_, w)| *w)
            .fold(0.0, f32::max)
            .ceil();
        true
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

    /// Width of the quick group: Wi-Fi, speaker (if there's an output device), battery and
    /// its percentage (if there's a battery).
    fn measure_quick(&mut self) {
        let mut w = ICON;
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
        PAD + CHEVRON_W + ICON_GAP + self.quick_w + GROUP_GAP + self.clock_w + PAD
    }

    /// Where the island is (surface coordinates, logical px): bottom-right, level with the
    /// dock's bar.
    pub fn rect(&self) -> D2D_RECT_F {
        let (w, h) = self.surface;
        let right = w - RIGHT_GAP;
        D2D_RECT_F {
            left: right - self.width(),
            top: h - BAR_HEIGHT,
            right,
            bottom: h,
        }
    }

    /// Where the `^` button ends and the quick group begins (surface x).
    fn tray_end(&self) -> f32 {
        self.rect().left + PAD + CHEVRON_W + ICON_GAP / 2.0
    }

    /// Where the quick group ends and the clock begins (surface x).
    fn split(&self) -> f32 {
        self.rect().left + PAD + CHEVRON_W + ICON_GAP + self.quick_w + GROUP_GAP / 2.0
    }

    /// Which part of the island is at (`x`, `y`) (window coordinates), if any.
    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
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

    /// Switch the hover trail on or off (same setting as the dock's).
    pub fn set_trail(&mut self, on: bool) {
        self.trail = on;
        if !on {
            self.puffs.clear();
        }
    }

    /// The mouse is at (`x`, `y`) (window coordinates, logical px), or gone (`None`). Returns
    /// true if that needs a frame (the trail follows every move over the island).
    pub fn set_pointer(&mut self, at: Option<(f32, f32)>) -> bool {
        let r = self.rect();
        let x = at
            .filter(|&(x, y)| x >= r.left && x <= r.right && y >= r.top && y <= r.bottom)
            .map(|(x, _)| x);
        let changed = self.trail && x != self.pointer;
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
        moving |= self.puffs.step(dt);
        let y = self.rect().top + fx::TRAIL_Y;
        let pointer = self.pointer.filter(|_| self.trail);
        moving |= self.sweep.kick(pointer, dt, y, &mut self.puffs);
        moving
    }

    pub fn paint(&self, dc: &ID2D1DeviceContext) -> Result<()> {
        if self.lines.is_empty() {
            return Ok(());
        }
        let r = self.rect();
        let mid = r.top + BAR_HEIGHT / 2.0;
        unsafe {
            let brush = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;
            // Same look as the dock's bar (theme engine comes in 6.1).
            let inset = 0.5;
            let island = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: r.left + inset,
                    top: r.top + inset,
                    right: r.right - inset,
                    bottom: r.bottom - inset,
                },
                radiusX: 18.0,
                radiusY: 18.0,
            };
            let look = crate::look::style();
            brush.SetColor(&look.fill);
            dc.FillRoundedRectangle(&island, &brush);
            brush.SetColor(&look.outline);
            dc.DrawRoundedRectangle(&island, &brush, 1.0, None);

            // Hover-trail dust: on the island, behind the highlights and icons (as on the dock).
            self.puffs.paint(dc, &brush);

            // Hover highlights, one per part, inset from the island's edge.
            let (tray_end, split) = (self.tray_end(), self.split());
            let parts = [
                (r.left + 5.0, tray_end),
                (tray_end, split),
                (split, r.right - 5.0),
            ];
            for ((left, right), tween) in parts.into_iter().zip(&self.hover) {
                let hover = tween.value();
                if hover > 0.0 {
                    brush.SetColor(&rgba(0xFFFFFF, 0.09 * hover));
                    let highlight = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left,
                            top: r.top + 6.0,
                            right,
                            bottom: r.bottom - 6.0,
                        },
                        radiusX: 13.0,
                        radiusY: 13.0,
                    };
                    dc.FillRoundedRectangle(&highlight, &brush);
                }
            }

            // The content (not the island itself) gets a readability halo in see-through
            // looks; `finish` below draws it.
            let halo = crate::render::Halo::begin(dc, look.halo())?;

            // The tray's `^`.
            brush.SetColor(&rgba(INK.0, INK.1));
            let cx = r.left + PAD + CHEVRON_W / 2.0;
            dc.DrawLine(
                point(cx - 4.5, mid + 2.5),
                point(cx, mid - 2.5),
                &brush,
                1.5,
                None,
            );
            dc.DrawLine(
                point(cx, mid - 2.5),
                point(cx + 4.5, mid + 2.5),
                &brush,
                1.5,
                None,
            );

            // Quick group, left to right.
            let factory = dc.GetFactory()?;
            let mut x = r.left + PAD + CHEVRON_W + ICON_GAP;
            draw_net(dc, &factory, &brush, self.quick.net, x + ICON / 2.0, mid)?;
            x += ICON;
            if let Some((level, muted)) = self.quick.volume {
                x += ICON_GAP;
                draw_speaker(dc, &factory, &brush, level, muted, x + ICON / 2.0, mid)?;
                x += ICON;
            }
            if let Some(battery) = self.quick.battery {
                x += ICON_GAP;
                draw_battery(dc, &factory, &brush, battery, x, mid)?;
                x += BATTERY_W;
                if let Some((layout, _)) = &self.battery_text {
                    // The percentage turns amber / red with the battery when it's low.
                    let (c, a) = match battery_colour(battery) {
                        RED => RED,
                        AMBER => AMBER,
                        _ => INK,
                    };
                    brush.SetColor(&rgba(c, a));
                    let origin = Vector2 {
                        X: x + TEXT_GAP,
                        Y: mid - LINE / 2.0,
                    };
                    dc.DrawTextLayout(origin, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }

            // Clock: two lines, right-aligned like Windows 11's, centred vertically.
            brush.SetColor(&rgba(INK.0, INK.1));
            let top = r.top + (BAR_HEIGHT - LINE * self.lines.len() as f32) / 2.0;
            for (i, (layout, width)) in self.lines.iter().enumerate() {
                let origin = Vector2 {
                    X: r.right - PAD - width,
                    Y: top + i as f32 * LINE,
                };
                dc.DrawTextLayout(origin, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            if let Some(halo) = halo {
                halo.finish()?;
            }
        }
        Ok(())
    }
}

// ---- Icons: our own shapes, centred on (cx, cy), about 16 logical px. ----

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// A pie slice ("fan") from `apex`, radius `r`, between two angles (degrees; 0 = right,
/// −90 = up). Filled.
fn fan(
    factory: &ID2D1Factory,
    apex: Vector2,
    r: f32,
    from: f32,
    to: f32,
) -> Result<ID2D1PathGeometry> {
    let at = |deg: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        point(apex.X + r * cos, apex.Y + r * sin)
    };
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(apex, D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(at(from));
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: at(to),
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

/// An open arc around `center` (for the speaker's sound waves). Stroked.
fn arc(
    factory: &ID2D1Factory,
    center: Vector2,
    r: f32,
    from: f32,
    to: f32,
) -> Result<ID2D1PathGeometry> {
    let at = |deg: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        point(center.X + r * cos, center.Y + r * sin)
    };
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(at(from), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: at(to),
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geometry)
    }
}

/// A small "×" centred on (x, y), for "not connected" / "muted".
fn cross(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, x: f32, y: f32, size: f32) {
    unsafe {
        dc.DrawLine(
            point(x - size, y - size),
            point(x + size, y + size),
            brush,
            1.4,
            None,
        );
        dc.DrawLine(
            point(x - size, y + size),
            point(x + size, y - size),
            brush,
            1.4,
            None,
        );
    }
}

/// Wi-Fi: a fan whose lit part grows with the signal (4 steps); Ethernet: a small screen with
/// a cable; nothing: an unlit fan with a cross.
fn draw_net(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    net: Net,
    cx: f32,
    cy: f32,
) -> Result<()> {
    unsafe {
        if net == Net::Ethernet {
            brush.SetColor(&rgba(INK.0, INK.1));
            let screen = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 7.0,
                    top: cy - 6.0,
                    right: cx + 7.0,
                    bottom: cy + 3.0,
                },
                radiusX: 1.5,
                radiusY: 1.5,
            };
            dc.DrawRoundedRectangle(&screen, brush, 1.4, None);
            dc.DrawLine(point(cx, cy + 3.0), point(cx, cy + 6.5), brush, 1.4, None);
            dc.DrawLine(
                point(cx - 3.5, cy + 6.5),
                point(cx + 3.5, cy + 6.5),
                brush,
                1.4,
                None,
            );
            return Ok(());
        }
        let apex = point(cx, cy + 6.0);
        let full = 11.0;
        brush.SetColor(&rgba(DIM.0, DIM.1));
        dc.FillGeometry(&fan(factory, apex, full, -135.0, -45.0)?, brush, None);
        match net {
            Net::Wifi(bars) => {
                // 4 steps, like the bars Windows shows.
                let steps = bars.clamp(1, 4) as f32;
                brush.SetColor(&rgba(INK.0, INK.1));
                let lit = fan(factory, apex, full * steps / 4.0, -135.0, -45.0)?;
                dc.FillGeometry(&lit, brush, None);
            }
            _ => {
                // Not connected: the cross in red, so it stands out from a working network.
                brush.SetColor(&rgba(RED.0, RED.1));
                cross(dc, brush, cx + 5.0, cy + 3.5, 2.5);
            }
        }
    }
    Ok(())
}

/// Speaker with 0–3 sound waves by volume, or a cross when muted / at zero.
fn draw_speaker(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    level: f32,
    muted: bool,
    cx: f32,
    cy: f32,
) -> Result<()> {
    unsafe {
        brush.SetColor(&rgba(INK.0, INK.1));
        let left = cx - 7.0;
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(left, cy - 2.5), D2D1_FIGURE_BEGIN_FILLED);
        for p in [
            (left + 3.0, cy - 2.5),
            (left + 7.0, cy - 6.0),
            (left + 7.0, cy + 6.0),
            (left + 3.0, cy + 2.5),
            (left, cy + 2.5),
        ] {
            sink.AddLine(point(p.0, p.1));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        dc.FillGeometry(&geometry, brush, None);

        if muted || level <= 0.0 {
            cross(dc, brush, cx + 4.0, cy, 2.5);
            return Ok(());
        }
        let waves = (level * 3.0).ceil().clamp(1.0, 3.0) as usize;
        let center = point(left + 7.0, cy);
        for (i, r) in [3.0, 5.5, 8.0].into_iter().enumerate() {
            let lit = i < waves;
            let (c, a) = if lit { INK } else { DIM };
            brush.SetColor(&rgba(c, a));
            dc.DrawGeometry(&arc(factory, center, r, -50.0, 50.0)?, brush, 1.4, None);
        }
    }
    Ok(())
}

/// The battery's fill colour: green while plugged in, red at 10 % or less, amber at 20 % or
/// less (on battery), white otherwise.
fn battery_colour(battery: quick::Battery) -> (u32, f32) {
    match battery.percent {
        _ if battery.plugged => GREEN,
        0..=10 => RED,
        11..=20 => AMBER,
        _ => INK,
    }
}

/// Battery outline with a fill for the charge (coloured by `battery_colour`) and a lightning
/// bolt while plugged in. `left` = its left edge.
fn draw_battery(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    battery: quick::Battery,
    left: f32,
    cy: f32,
) -> Result<()> {
    let body_w = BATTERY_W - 2.5;
    unsafe {
        brush.SetColor(&rgba(INK.0, INK.1));
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top: cy - 4.5,
                right: left + body_w,
                bottom: cy + 4.5,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        };
        dc.DrawRoundedRectangle(&body, brush, 1.2, None);
        let nub = D2D_RECT_F {
            left: left + body_w + 0.8,
            top: cy - 2.0,
            right: left + BATTERY_W,
            bottom: cy + 2.0,
        };
        dc.FillRectangle(&nub, brush);

        let (c, a) = battery_colour(battery);
        brush.SetColor(&rgba(c, a));
        let inner = body_w - 4.0;
        let fill = D2D_RECT_F {
            left: left + 2.0,
            top: cy - 2.5,
            right: left + 2.0 + inner * (battery.percent as f32 / 100.0).max(0.06),
            bottom: cy + 2.5,
        };
        dc.FillRectangle(&fill, brush);

        if battery.plugged {
            // A bolt in the bar's colour with a light edge: readable over fill and empty.
            let bx = left + body_w / 2.0;
            let geometry = factory.CreatePathGeometry()?;
            let sink = geometry.Open()?;
            sink.BeginFigure(point(bx + 1.2, cy - 6.0), D2D1_FIGURE_BEGIN_FILLED);
            for p in [
                (bx - 3.0, cy + 0.8),
                (bx - 0.3, cy + 0.8),
                (bx - 1.2, cy + 6.0),
                (bx + 3.0, cy - 0.8),
                (bx + 0.3, cy - 0.8),
            ] {
                sink.AddLine(point(p.0, p.1));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            brush.SetColor(&rgba(0x1E1E2A, 1.0));
            dc.FillGeometry(&geometry, brush, None);
            brush.SetColor(&rgba(INK.0, INK.1));
            dc.DrawGeometry(&geometry, brush, 0.9, None);
        }
    }
    Ok(())
}

/// Milliseconds until just after the next minute starts (when the clock text changes).
pub fn ms_to_next_minute() -> u32 {
    let now = unsafe { GetLocalTime() };
    let into_minute = now.wSecond as u32 * 1000 + now.wMilliseconds as u32;
    // +50 ms so we wake *after* the change, never just before it.
    60_000 - into_minute.min(59_999) + 50
}

/// Time without seconds in the user's format, e.g. "1:10 PM" or "13:10".
fn format_time(t: &SYSTEMTIME) -> String {
    let mut buf = [0u16; 64];
    // A null locale name = the user's own locale.
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    // `n` counts the terminating zero.
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

/// Short date in the user's format, e.g. "11/27/2026" or "27.11.2026".
fn format_date(t: &SYSTEMTIME) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            DATE_SHORTDATE,
            Some(t),
            PCWSTR::null(),
            Some(&mut buf),
            PCWSTR::null(),
        )
    };
    String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
}

fn clock_font(dwrite: &IDWriteFactory) -> Result<IDWriteTextFormat> {
    unsafe {
        let font = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            FONT_SIZE,
            w!(""),
        )?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(font)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_minute_is_within_a_minute() {
        let ms = ms_to_next_minute();
        assert!((50..=60_050).contains(&ms), "{ms}");
    }

    fn island() -> Status {
        let mut s = Status::default();
        assert!(s.refresh(), "first read changes the text");
        s.set_surface(D2D_SIZE_F {
            width: 1536.0,
            height: 80.0,
        });
        s
    }

    #[test]
    fn battery_colours() {
        let b = |percent, plugged| quick::Battery { percent, plugged };
        assert_eq!(battery_colour(b(5, true)), GREEN); // charging beats low
        assert_eq!(battery_colour(b(100, true)), GREEN);
        assert_eq!(battery_colour(b(10, false)), RED);
        assert_eq!(battery_colour(b(11, false)), AMBER);
        assert_eq!(battery_colour(b(20, false)), AMBER);
        assert_eq!(battery_colour(b(21, false)), INK);
    }

    #[test]
    fn island_gets_its_own_hover_trail() {
        let frame = 1.0 / 60.0;
        let mut s = island();
        s.set_trail(true);
        let r = s.rect();
        let y = r.top + 10.0;
        // Fast sweep (15 px per frame = 900 px/s) across the island: dust.
        s.set_pointer(Some((r.left + 10.0, y)));
        s.tick(frame);
        for i in 1..=6 {
            assert!(s.set_pointer(Some((r.left + 10.0 + 15.0 * i as f32, y))));
            s.tick(frame);
        }
        assert!(s.puffs.any(), "no puffs over the island");
        // The same sweep left of the island (over the gap / the dock) is none of its business.
        s.set_trail(false);
        s.set_trail(true);
        s.set_pointer(Some((r.left - 200.0, y)));
        s.tick(frame);
        for i in 1..=6 {
            assert!(!s.set_pointer(Some((r.left - 200.0 + 15.0 * i as f32, y))));
            s.tick(frame);
        }
        assert!(!s.puffs.any());
    }

    #[test]
    fn clock_text_and_island_size() {
        let s = island();
        assert!(!s.time.is_empty() && !s.date.is_empty());
        let r = s.rect();
        assert!(r.right < 1536.0 && r.left < r.right - PAD * 2.0);
        assert_eq!(r.bottom - r.top, BAR_HEIGHT);
        assert_eq!(s.hit(r.left - 1.0, r.top + 1.0), None);
        assert_eq!(s.hit(r.left + 1.0, r.top + 1.0), Some(Part::Tray));
        let quick = r.left + PAD + CHEVRON_W + ICON_GAP + 2.0;
        assert_eq!(s.hit(quick, r.top + 1.0), Some(Part::Quick));
        assert_eq!(s.hit(r.right - 1.0, r.top + 1.0), Some(Part::Clock));
    }

    #[test]
    fn quick_group_grows_with_what_there_is() {
        let mut s = island();
        let bare = s.rect().right - s.rect().left;
        let state = quick::State {
            net: Net::Wifi(4),
            volume: Some((0.5, false)),
            battery: Some(quick::Battery {
                percent: 83,
                plugged: false,
            }),
        };
        assert!(s.set_quick(state));
        assert!(!s.set_quick(state), "same state: nothing to redraw");
        let full = s.rect().right - s.rect().left;
        // Speaker + battery + "83%" make it wider; the right edge stays put.
        assert!(full > bare + ICON + BATTERY_W, "{bare} → {full}");
        assert!(s.battery_text.is_some());
    }
}

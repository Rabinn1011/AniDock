//! The status island (3.2): a small bar of its own in the bottom-right corner, like the right
//! end of Windows' taskbar. For now the clock and date; the Wi-Fi/volume/battery buttons (3.3)
//! and the tray (3.4) join it on the left.
//!
//! Drawn on the dock's own surface (our window spans the whole screen width), so it costs no
//! extra window or GPU memory; main.rs adds its rectangle to the window region.
//!
//! Text comes from Windows itself (`GetTimeFormatEx` / `GetDateFormatEx` with the user's
//! locale), so 12/24-hour time and the date order follow the user's own settings. It's
//! refreshed once a minute, just after the minute turns (main.rs `CLOCK_TIMER`): one frame
//! per minute at most, nothing in between.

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
use crate::render::rgba;

/// Padding left and right of the text (logical px).
const PAD: f32 = 12.0;
/// Gap between the island and the show-desktop sliver at the screen's right edge.
const RIGHT_GAP: f32 = 6.0 + crate::corner::WIDTH;
/// Text size and line height (Windows 11's clock uses the same size).
const FONT_SIZE: f32 = 12.0;
const LINE: f32 = 16.0;
/// Hover highlight fade (seconds).
const HOVER_FADE: f32 = 0.12;

pub struct Status {
    dwrite: Option<IDWriteFactory>,
    font: Option<IDWriteTextFormat>,
    time: String,
    date: String,
    /// The two lines, laid out (measured) for drawing, and their widths.
    lines: Vec<(IDWriteTextLayout, f32)>,
    /// Island width (logical px), from the widest line.
    width: f32,
    surface: (f32, f32),
    hover: Tween,
}

impl Default for Status {
    fn default() -> Self {
        let dwrite: Option<IDWriteFactory> =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok() };
        let font = dwrite.as_ref().and_then(|d| clock_font(d).ok());
        Self {
            dwrite,
            font,
            time: String::new(),
            date: String::new(),
            lines: Vec::new(),
            width: 0.0,
            surface: (0.0, 0.0),
            hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
        }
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
        self.lines.clear();
        if let (Some(dwrite), Some(font)) = (&self.dwrite, &self.font) {
            for text in [&self.time, &self.date] {
                let wide: Vec<u16> = text.encode_utf16().collect();
                if let Ok(layout) = unsafe { dwrite.CreateTextLayout(&wide, font, 400.0, LINE) } {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    let width = match unsafe { layout.GetMetrics(&mut metrics) } {
                        Ok(()) => metrics.widthIncludingTrailingWhitespace,
                        Err(_) => 0.0,
                    };
                    self.lines.push((layout, width));
                }
            }
        }
        let widest = self.lines.iter().map(|(_, w)| *w).fold(0.0, f32::max);
        self.width = (widest + PAD * 2.0).ceil();
        true
    }

    /// The drawing surface's size (logical px). Call before `rect` / `paint`.
    pub fn set_surface(&mut self, size: D2D_SIZE_F) {
        self.surface = (size.width, size.height);
    }

    /// Where the island is (surface coordinates, logical px): bottom-right, level with the
    /// dock's bar.
    pub fn rect(&self) -> D2D_RECT_F {
        let (w, h) = self.surface;
        let right = w - RIGHT_GAP;
        D2D_RECT_F {
            left: right - self.width,
            top: h - BAR_HEIGHT,
            right,
            bottom: h,
        }
    }

    /// Is (`x`, `y`) (window coordinates) on the island?
    pub fn hit(&self, x: f32, y: f32) -> bool {
        let r = self.rect();
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    }

    /// Mouse over the island or not. Returns true if that needs a redraw.
    pub fn set_hover(&mut self, on: bool) -> bool {
        let target = if on { 1.0 } else { 0.0 };
        if self.hover.target() == target {
            return false;
        }
        self.hover.set_target(target);
        true
    }

    /// Advance animations; true while something still moves.
    pub fn tick(&mut self, dt: f32) -> bool {
        self.hover.step(dt)
    }

    pub fn paint(&self, dc: &ID2D1DeviceContext) -> Result<()> {
        if self.lines.is_empty() {
            return Ok(());
        }
        let r = self.rect();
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
            brush.SetColor(&rgba(0x1E1E2A, 0.80));
            dc.FillRoundedRectangle(&island, &brush);
            let hover = self.hover.value();
            if hover > 0.0 {
                brush.SetColor(&rgba(0xFFFFFF, 0.08 * hover));
                dc.FillRoundedRectangle(&island, &brush);
            }
            brush.SetColor(&rgba(0xFFFFFF, 0.16));
            dc.DrawRoundedRectangle(&island, &brush, 1.0, None);

            // Two lines, right-aligned like Windows 11's clock, centred vertically.
            brush.SetColor(&rgba(0xFFFFFF, 0.92));
            let top = r.top + (BAR_HEIGHT - LINE * self.lines.len() as f32) / 2.0;
            for (i, (layout, width)) in self.lines.iter().enumerate() {
                let origin = Vector2 {
                    X: r.right - PAD - width,
                    Y: top + i as f32 * LINE,
                };
                dc.DrawTextLayout(origin, layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
        Ok(())
    }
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

    #[test]
    fn clock_text_and_island_size() {
        let mut s = Status::default();
        assert!(s.refresh(), "first read changes the text");
        assert!(!s.time.is_empty() && !s.date.is_empty());
        s.set_surface(D2D_SIZE_F {
            width: 1536.0,
            height: 80.0,
        });
        let r = s.rect();
        assert!(r.right < 1536.0 && r.left < r.right - PAD * 2.0);
        assert_eq!(r.bottom - r.top, BAR_HEIGHT);
        assert!(s.hit(r.left + 1.0, r.top + 1.0) && !s.hit(r.left - 1.0, r.top + 1.0));
    }
}

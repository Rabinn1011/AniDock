//! The top bar's left end (8.0b): the name of the app in front ("Visual Studio Code"), or
//! "Desktop". Laid out once per change (a new app, a new theme or width); long names end in "…".

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{Result, w};
use windows_numerics::Vector2;

use crate::render::ink::ink;
use crate::theme::{self, Role};

/// Text size and weight: the status items' size in the bar, a little bolder (it names
/// something, like a title).
const FONT_SIZE: f32 = 12.0;
/// Room left of the name (logical px) — and the room the line is laid out in vertically.
pub const LEFT: f32 = 12.0;
const LINE: f32 = 16.0;
/// The plate behind the name while it's under the mouse or its switcher is open (8.0f): this
/// much around the text, and room for the little ⌄ after it.
const PLATE_PAD: f32 = 6.0;
const PLATE_H: f32 = 20.0;
const CHEVRON_ROOM: f32 = 14.0;

#[derive(Default)]
pub struct AppName {
    text: String,
    /// The laid-out text and what it was made for: (theme stamp, max width).
    layout: Option<(IDWriteTextLayout, (u32, f32))>,
    /// How wide the text came out (logical px), from the last layout.
    width: f32,
}

impl AppName {
    /// Show `text` from now on. Returns true if that changed anything (redraw).
    pub fn set(&mut self, text: &str) -> bool {
        if self.text == text {
            return false;
        }
        text.clone_into(&mut self.text);
        self.layout = None;
        true
    }

    /// Draw it with its left edge at `LEFT` and centred on `mid` (surface coordinates), at most
    /// `max_w` wide, with a ⌄ after it (it opens the app switcher, 8.0f). `lit` = on a plate
    /// (under the mouse, or the switcher open).
    pub fn paint(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        mid: f32,
        max_w: f32,
        lit: bool,
    ) -> Result<()> {
        if self.text.is_empty() || max_w < 24.0 {
            self.width = 0.0;
            return Ok(());
        }
        // Keep room for the ⌄ inside the name's room.
        let key = (theme::stamp(), (max_w - CHEVRON_ROOM).max(0.0).floor());
        if self.layout.as_ref().is_none_or(|(_, k)| *k != key) {
            let layout = self.lay_out(key.1)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            unsafe { layout.GetMetrics(&mut m)? };
            self.width = m.width;
            self.layout = Some((layout, key));
        }
        let Some((layout, _)) = &self.layout else {
            return Ok(());
        };
        unsafe {
            if lit {
                brush.SetColor(&ink(Role::Ink, 0.12));
                let plate = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: LEFT - PLATE_PAD,
                        top: mid - PLATE_H / 2.0,
                        right: LEFT + self.width + CHEVRON_ROOM + PLATE_PAD / 2.0,
                        bottom: mid + PLATE_H / 2.0,
                    },
                    radiusX: 5.0,
                    radiusY: 5.0,
                };
                dc.FillRoundedRectangle(&plate, brush);
            }
            // The ⌄, always (user: "this opens something" should show without hovering);
            // a little brighter on the plate.
            brush.SetColor(&ink(Role::Ink, if lit { 0.8 } else { 0.6 }));
            let cx = LEFT + self.width + CHEVRON_ROOM / 2.0 + 1.0;
            let (a, y) = (3.0, mid + 1.5);
            dc.DrawLine(
                Vector2 {
                    X: cx - a,
                    Y: y - a / 1.5,
                },
                Vector2 { X: cx, Y: y },
                brush,
                1.4,
                None,
            );
            dc.DrawLine(
                Vector2 { X: cx, Y: y },
                Vector2 {
                    X: cx + a,
                    Y: y - a / 1.5,
                },
                brush,
                1.4,
                None,
            );
            brush.SetColor(&ink(Role::Ink, 0.92));
            let origin = Vector2 {
                X: LEFT,
                Y: mid - LINE / 2.0,
            };
            dc.DrawTextLayout(origin, layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    /// Is (x, y) on the name (its plate), in a bar `height` tall (logical px)?
    pub fn hit(&self, x: f32, y: f32, height: f32) -> bool {
        let mid = height / 2.0;
        self.width > 0.0
            && x >= LEFT - PLATE_PAD
            && x < LEFT + self.width + CHEVRON_ROOM + PLATE_PAD / 2.0
            && (y - mid).abs() <= height / 2.0
    }

    /// The text in the theme's font, semibold, one line, trimmed with "…" past `max_w`.
    fn lay_out(&self, max_w: f32) -> Result<IDWriteTextLayout> {
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let format = dwrite.CreateTextFormat(
                &theme::font(),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                FONT_SIZE,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let ellipsis = dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            format.SetTrimming(&trimming, &ellipsis)?;
            let wide: Vec<u16> = self.text.encode_utf16().collect();
            dwrite.CreateTextLayout(&wide, &format, max_w, LINE)
        }
    }
}

/// Where the name may draw, for a bar `width` wide whose status items start at `right_limit`
/// (both logical px): up to 16 px short of them, and never past 40% of the bar.
pub fn room(width: f32, right_limit: f32) -> f32 {
    (right_limit - 16.0 - LEFT).min(width * 0.4).max(0.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn room_stops_short_of_the_status_items_and_at_40_percent() {
        assert_eq!(super::room(1536.0, 1200.0), 1536.0 * 0.4);
        assert_eq!(super::room(1536.0, 300.0), 300.0 - 16.0 - super::LEFT);
        assert_eq!(super::room(1536.0, 10.0), 0.0);
    }
}

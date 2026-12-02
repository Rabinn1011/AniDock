//! The top bar's left end (8.0b): the name of the app in front ("Visual Studio Code"), or
//! "Desktop". Laid out once per change (a new app, a new theme or width); long names end in "…".

use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, ID2D1DeviceContext, ID2D1SolidColorBrush,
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

#[derive(Default)]
pub struct AppName {
    text: String,
    /// The laid-out text and what it was made for: (theme stamp, max width).
    layout: Option<(IDWriteTextLayout, (u32, f32))>,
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
    /// `max_w` wide.
    pub fn paint(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        mid: f32,
        max_w: f32,
    ) -> Result<()> {
        if self.text.is_empty() || max_w < 24.0 {
            return Ok(());
        }
        let key = (theme::stamp(), max_w.floor());
        if self.layout.as_ref().is_none_or(|(_, k)| *k != key) {
            self.layout = Some((self.lay_out(key.1)?, key));
        }
        let Some((layout, _)) = &self.layout else {
            return Ok(());
        };
        unsafe {
            brush.SetColor(&ink(Role::Ink, 0.92));
            let origin = Vector2 {
                X: LEFT,
                Y: mid - LINE / 2.0,
            };
            dc.DrawTextLayout(origin, layout, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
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

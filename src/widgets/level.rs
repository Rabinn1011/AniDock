//! The "level" look shared by volume (5.7) and brightness (5.13): an icon and "45%" over a thin
//! line that fills up from 0 to 100 % (user's idea in 5.7). Dim when it's off (muted) or
//! unknown.

use crate::theme::{Role, Tone};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text};

/// Width of a level widget: fits the icon and "100%".
pub const WIDTH: f32 = 52.0;
/// The icon's column, then the number.
const ICON_W: f32 = 16.0;
/// The line: its height, and its gap from the bottom of the widget.
const LINE: f32 = 3.0;
const LINE_BOTTOM: f32 = 4.0;
const INK: Tone = (Role::Ink, 0.9);
const DIM: Tone = (Role::Ink, 0.35);

impl Canvas<'_> {
    /// `icon` and `percent` ("–" when `None`) over the level line, in `rect`; `dim` greys it
    /// all out (muted).
    pub fn level(&self, icon: &str, percent: Option<u32>, dim: bool, rect: D2D_RECT_F) {
        let colour = if dim || percent.is_none() { DIM } else { INK };
        let row = D2D_RECT_F {
            bottom: rect.bottom - LINE_BOTTOM - LINE,
            ..rect
        };
        let icon_at = D2D_RECT_F {
            right: row.left + ICON_W,
            ..row
        };
        self.text_tinted(icon, Text::Icon, colour, icon_at);
        let number = percent.map_or_else(|| "–".to_owned(), |p| format!("{p}%"));
        let number_at = D2D_RECT_F {
            left: icon_at.right,
            ..row
        };
        self.text_tinted(&number, Text::Value, colour, number_at);
        let line = D2D_RECT_F {
            left: rect.left + 3.0,
            right: rect.right - 3.0,
            top: rect.bottom - LINE_BOTTOM - LINE,
            bottom: rect.bottom - LINE_BOTTOM,
        };
        self.meter(percent.unwrap_or(0) as f32 / 100.0, colour, line);
    }
}

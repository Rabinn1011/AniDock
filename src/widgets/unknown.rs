//! Stand-in for a widget name the config has but this version doesn't know: a "?" tile, so the
//! mistake is visible (and the item stays in the file when the dock saves its sections).

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text, Widget};

#[derive(Default)]
pub struct Unknown;

impl Widget for Unknown {
    fn every(&self) -> Duration {
        // Never changes; an hour just keeps it out of the way of the real ones.
        Duration::from_secs(3600)
    }

    fn update(&mut self) -> bool {
        false
    }

    fn width(&self) -> f32 {
        24.0
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        canvas.text("?", Text::Value, rect);
    }
}

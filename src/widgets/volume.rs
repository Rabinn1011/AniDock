//! Volume (5.7): a speaker and "45%" over a thin line that fills up from 0 to 100 % (user's
//! idea). Scroll on it = volume up / down 2 % a notch, click = mute / unmute, hover = "Volume
//! 45%". Muted: a crossed-out speaker, and the number and line go dim.
//!
//! The same volume as the status island's speaker (ui/status/quick.rs owns the device and
//! does the changing); Windows tells us when it changes — from here, the island, the keyboard
//! or any app — and `quick` wakes the widgets. No polling.

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text, Widget};
use crate::apps::winops::Action;
use crate::ui::status::quick;

/// Fits the speaker and "100%".
const WIDTH: f32 = 52.0;
/// The speaker's column, then the number.
const ICON_W: f32 = 16.0;
/// The level line: its height, and its gap from the bottom of the widget.
const LINE: f32 = 3.0;
const LINE_BOTTOM: f32 = 4.0;
const INK: (u32, f32) = (0xFFFFFF, 0.9);
const DIM: (u32, f32) = (0xFFFFFF, 0.35);

/// Speaker icons from Windows' icon font: muted, and by level (0, low, mid, high).
const MUTED: &str = "\u{E74F}";
const LEVELS: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];

#[derive(Default)]
pub struct Volume {
    /// What's drawn: (percent, muted); `None` = no output device (or not read yet).
    shown: Option<(u32, bool)>,
}

/// The speaker icon for a level.
fn icon(percent: u32, muted: bool) -> &'static str {
    match (percent, muted) {
        (_, true) => MUTED,
        (0, _) => LEVELS[0],
        (1..=33, _) => LEVELS[1],
        (34..=66, _) => LEVELS[2],
        _ => LEVELS[3],
    }
}

impl Widget for Volume {
    fn every(&self) -> Duration {
        // Windows tells us about changes (`on_wake`); this is only a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        let now = quick::volume().map(|(level, muted)| (quick::percent(level), muted));
        std::mem::replace(&mut self.shown, now) != now
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let (percent, muted) = self.shown.unwrap_or((0, false));
        let colour = if muted || self.shown.is_none() {
            DIM
        } else {
            INK
        };
        let row = D2D_RECT_F {
            bottom: rect.bottom - LINE_BOTTOM - LINE,
            ..rect
        };
        let speaker = D2D_RECT_F {
            right: row.left + ICON_W,
            ..row
        };
        canvas.text_tinted(icon(percent, muted), Text::Icon, colour, speaker);
        let number = self
            .shown
            .map_or_else(|| "–".to_owned(), |(p, _)| format!("{p}%"));
        let number_at = D2D_RECT_F {
            left: speaker.right,
            ..row
        };
        canvas.text_tinted(&number, Text::Value, colour, number_at);
        let line = D2D_RECT_F {
            left: rect.left + 3.0,
            right: rect.right - 3.0,
            top: rect.bottom - LINE_BOTTOM - LINE,
            bottom: rect.bottom - LINE_BOTTOM,
        };
        canvas.meter(percent as f32 / 100.0, colour, line);
    }

    /// Mutes itself (a call into Windows that returns at once) rather than returning an
    /// `Action`; Windows then reports the change and the widget redraws.
    fn click(&self, _x: f32) -> Option<Action> {
        quick::toggle_mute();
        None
    }

    fn scroll(&mut self, notches: i32) -> bool {
        quick::step_volume(notches);
        self.update() // show it now, not when Windows' notice arrives
    }

    fn hover(&self) -> Option<String> {
        let volume = self.shown.map(|(p, muted)| (p as f32 / 100.0, muted));
        Some(quick::volume_label(volume))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_speaker_shows_the_level() {
        assert_eq!(icon(0, false), LEVELS[0]);
        assert_eq!(icon(20, false), LEVELS[1]);
        assert_eq!(icon(50, false), LEVELS[2]);
        assert_eq!(icon(100, false), LEVELS[3]);
        assert_eq!(icon(80, true), MUTED);
    }

    #[test]
    fn hover_says_the_volume() {
        let v = |shown| Volume { shown }.hover();
        assert_eq!(v(Some((45, false))).as_deref(), Some("Volume 45%"));
        assert_eq!(v(Some((45, true))).as_deref(), Some("Muted (45%)"));
        assert_eq!(v(None).as_deref(), Some("No audio device"));
    }
}

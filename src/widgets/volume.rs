//! Volume (5.7): a speaker in a ring that fills with the volume, and "45%" beside it (level.rs).
//! Scroll on it = volume up / down 2 % a notch, click = the volume mixer (A.1: per-app volume,
//! the output device, mute — ui/mixer), hover = "Volume 45% · click for apps, scroll to change".
//! Muted: a crossed-out speaker, and the number and ring go dim.
//!
//! The same volume as the status island's speaker (ui/status/quick.rs owns the device and
//! does the changing); Windows tells us when it changes — from here, the island, the keyboard
//! or any app — and `quick` wakes the widgets. No polling.

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::level::WIDTH;
use super::{Canvas, Widget};
use crate::apps::winops::Action;
use crate::ui::status::quick;

/// The hover label's hint: what a click and the wheel do.
const HINT: &str = " · click for apps, scroll to change";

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
        let shown = self.shown.map(|(p, _)| p);
        canvas.level(icon(percent, muted), shown, muted, rect);
    }

    /// Opens the mixer (A.1, user: mute moved into it); the caller places it by the widget.
    fn click(&self, _x: f32) -> Option<Action> {
        Some(Action::Mixer)
    }

    /// The speaker and the number, dim while muted (no level ring in the bar).
    fn compact(&self) -> Vec<super::Piece> {
        let (percent, muted) = self.shown.unwrap_or((0, false));
        let dim = muted || self.shown.is_none();
        let tone = (crate::theme::Role::Ink, if dim { 0.35 } else { 0.9 });
        vec![
            super::Piece::new(icon(percent, muted), super::Text::Icon, 16.0).tinted(tone),
            super::Piece::new(
                super::percent(self.shown.map(|(p, _)| p)),
                super::Text::Value,
                32.0,
            )
            .tinted(tone),
        ]
    }

    fn scroll(&mut self, notches: i32) -> bool {
        quick::step_volume(notches);
        self.update() // show it now, not when Windows' notice arrives
    }

    fn hover(&self) -> Option<String> {
        let volume = self.shown.map(|(p, muted)| (p as f32 / 100.0, muted));
        let hint = if self.shown.is_some() {
            HINT
        } else {
            ""
        };
        Some(quick::volume_label(volume) + hint)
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
        assert_eq!(
            v(Some((45, false))).as_deref(),
            Some("Volume 45% · click for apps, scroll to change")
        );
        assert_eq!(
            v(Some((45, true))).as_deref(),
            Some("Muted (45%) · click for apps, scroll to change")
        );
        assert_eq!(v(None).as_deref(), Some("No audio device"));
    }
}

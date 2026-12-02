//! Now playing (5.6): previous / play-pause / next buttons plus the song title, cut off with
//! "…" when it's long (user's picks: buttons + short title, no album art, dim when nothing
//! plays). Hover: title and artist in full. The title never scrolls — scrolling would mean a
//! frame many times a second while music plays.
//!
//! Clicking the title also plays / pauses (it's the biggest target). A button the app doesn't
//! allow right now (no previous track) is dimmed and does nothing.
//!
//! Cost: nothing while nothing changes. Windows tells us about track and playback changes
//! (watch.rs); we redraw only then. No timers.
//!
//! Files: watch.rs talks to Windows; this file is the widget (layout, drawing, clicks).

mod watch;

use std::sync::Arc;
use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text, Widget};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};
use watch::Watch;

/// One button's width, and the gap between the buttons and the title.
const BUTTON: f32 = 22.0;
const GAP: f32 = 4.0;
/// The title's width: room for roughly 16–20 characters before the "…".
const TITLE: f32 = 104.0;
const WIDTH: f32 = 3.0 * BUTTON + GAP + TITLE;
/// A button that can't be pressed right now (or nothing is playing).
const DIM: Tone = (Role::Ink, 0.3);

/// The buttons' icons, from Windows' icon font (Segoe Fluent Icons / MDL2 Assets).
const PREVIOUS: &str = "\u{E892}";
const PLAY: &str = "\u{E768}";
const PAUSE: &str = "\u{E769}";
const NEXT: &str = "\u{E893}";

/// Is anything playing?
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Play {
    /// No media session at all (or it closed).
    #[default]
    Nothing,
    /// A session that's paused or stopped.
    Paused,
    Playing,
}

/// What the widget shows: what Windows told us about the current media session.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Playing {
    pub title: String,
    pub artist: String,
    pub play: Play,
    /// Which of (previous, play/pause, next) the app allows right now.
    pub buttons: [bool; 3],
}

/// A button press, sent to the playing app.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Previous,
    PlayPause,
    Next,
}

#[derive(Default)]
pub struct Media {
    /// Started on the first update (not in `default`, so making one — or a test — doesn't
    /// talk to Windows).
    watch: Option<Arc<Watch>>,
    /// What's drawn.
    shown: Playing,
}

impl Media {
    /// The button under `x` (px from the widget's left edge), if the app allows it now.
    fn command_at(&self, x: f32) -> Option<Command> {
        let (command, slot) = match x {
            x if x < BUTTON => (Command::Previous, 0),
            x if x < 2.0 * BUTTON => (Command::PlayPause, 1),
            x if x < 3.0 * BUTTON => (Command::Next, 2),
            _ => (Command::PlayPause, 1), // the title
        };
        let allowed = self.shown.play != Play::Nothing && self.shown.buttons[slot];
        allowed.then_some(command)
    }
}

impl Widget for Media {
    fn every(&self) -> Duration {
        // Windows tells us about changes (`on_wake`); this is only a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        let watch = self.watch.get_or_insert_with(Watch::shared);
        let now = watch.playing();
        let changed = now != self.shown;
        self.shown = now;
        changed
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let toggle = if self.shown.play == Play::Playing {
            PAUSE
        } else {
            PLAY
        };
        let playing = self.shown.play != Play::Nothing;
        for (slot, icon) in [PREVIOUS, toggle, NEXT].into_iter().enumerate() {
            let left = rect.left + slot as f32 * BUTTON;
            let at = D2D_RECT_F {
                left,
                right: left + BUTTON,
                ..rect
            };
            if playing && self.shown.buttons[slot] {
                canvas.text(icon, Text::Button, at);
            } else {
                canvas.text_tinted(icon, Text::Button, DIM, at);
            }
        }
        if playing && !self.shown.title.is_empty() {
            let at = D2D_RECT_F {
                left: rect.left + 3.0 * BUTTON + GAP,
                ..rect
            };
            canvas.text(&self.shown.title, Text::Line, at);
        }
    }

    /// In the bar (user, 8.0c): play / pause and the title, cut with "…" at ~180 px; previous /
    /// next stay on the dock's version.
    fn compact(&self) -> Vec<super::Piece> {
        let toggle = if self.shown.play == Play::Playing {
            PAUSE
        } else {
            PLAY
        };
        let playing = self.shown.play != Play::Nothing;
        let button = super::Piece::new(toggle, Text::Button, 18.0);
        let button = if playing && self.shown.buttons[1] {
            button
        } else {
            button.tinted(DIM)
        };
        if !playing || self.shown.title.is_empty() {
            return vec![button];
        }
        vec![
            button,
            super::Piece::new(self.shown.title.clone(), Text::Line, 180.0),
        ]
    }

    /// Anywhere on it: play / pause (the dock version's middle button).
    fn compact_click(&self, _x: f32) -> Option<Action> {
        self.click(1.5 * BUTTON)
    }

    /// Sends the command itself rather than returning an `Action`: it's a call into Windows
    /// that returns at once (the app answers later, as an event).
    fn click(&self, x: f32) -> Option<Action> {
        if let (Some(command), Some(watch)) = (self.command_at(x), &self.watch) {
            watch.send(command);
        }
        None
    }

    fn hover(&self) -> Option<String> {
        let p = &self.shown;
        if p.play == Play::Nothing {
            return Some("Nothing playing".into());
        }
        let mut label = match (p.title.is_empty(), p.artist.is_empty()) {
            (true, _) => "Unknown track".to_owned(),
            (false, true) => p.title.clone(),
            (false, false) => format!("{} — {}", p.title, p.artist),
        };
        if p.play == Play::Paused {
            label.push_str("   (paused)");
        }
        Some(label)
    }
}

#[cfg(test)]
mod tests;

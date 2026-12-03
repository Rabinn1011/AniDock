//! Keep dock up (user, 2026-12-03): a pin. Click it to flip the "Keep dock up" setting — in
//! Dodge windows / Auto-hide the dock then never slides away (app/hiding.rs). The same switch
//! as the Kiradock menu → Dock mode → Keep dock up and the Settings card, saved in config.toml.
//! Filled and in the accent colour while on; faded in Reserve space, where it does nothing
//! (a click still flips the setting, as the menu item does).
//!
//! The setting lives in the app (it decides where the dock is); the app tells this file with
//! `show` whenever it or the mode changes, and a click asks the app with `TOGGLE_MSG`. No
//! timers, no cost.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

use super::{Canvas, Text, Widget};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};

const WIDTH: f32 = 28.0;
/// "Pinned" (filled) and "Pin" (outline), from Windows' icon font.
const PINNED: &str = "\u{E840}";
const PIN: &str = "\u{E718}";
const ON: Tone = (Role::Accent, 1.0);
const OFF: Tone = (Role::Ink, 0.45);
/// Reserve space: the setting doesn't apply, on or off.
const IDLE: Tone = (Role::Ink, 0.25);

/// Posted to the dock window by a click: flip "Keep dock up" and save it.
pub const TOGGLE_MSG: u32 = WM_APP + 20;

/// The setting, and whether the mode is one it applies in (Dodge windows / Auto-hide).
static KEEP_UP: AtomicBool = AtomicBool::new(false);
static FLOATING: AtomicBool = AtomicBool::new(false);

/// The app changed the setting or the mode: every pin redraws.
pub fn show(keep_up: bool, floating: bool) {
    let was = (
        KEEP_UP.swap(keep_up, Ordering::SeqCst),
        FLOATING.swap(floating, Ordering::SeqCst),
    );
    if was != (keep_up, floating) {
        super::wake();
    }
}

#[derive(Default)]
pub struct Pin {
    /// What's drawn: (keep up, floating).
    shown: (bool, bool),
}

impl Pin {
    fn look(&self) -> (&'static str, Tone) {
        match self.shown {
            (true, true) => (PINNED, ON),
            (true, false) => (PINNED, IDLE),
            (false, true) => (PIN, OFF),
            (false, false) => (PIN, IDLE),
        }
    }
}

impl Widget for Pin {
    fn every(&self) -> Duration {
        // Only changes through `show` (→ `on_wake`); this is just a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        let now = (
            KEEP_UP.load(Ordering::SeqCst),
            FLOATING.load(Ordering::SeqCst),
        );
        std::mem::replace(&mut self.shown, now) != now
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let (glyph, tone) = self.look();
        canvas.text_tinted(glyph, Text::Button, tone, rect);
    }

    fn click(&self, _x: f32) -> Option<Action> {
        // The app owns the setting: ask it (`widgets::wake`'s window = the dock's).
        let hwnd = HWND(super::TARGET.load(Ordering::SeqCst) as *mut _);
        if !hwnd.is_invalid() {
            unsafe {
                let _ = PostMessageW(Some(hwnd), TOGGLE_MSG, WPARAM(0), LPARAM(0));
            }
        }
        None
    }

    fn compact(&self) -> Vec<super::Piece> {
        let (glyph, tone) = self.look();
        vec![super::Piece::new(glyph, Text::Button, 18.0).tinted(tone)]
    }

    fn hover(&self) -> Option<String> {
        Some(label(self.shown).into())
    }
}

fn label((keep_up, floating): (bool, bool)) -> &'static str {
    match (keep_up, floating) {
        (true, true) => "Keep dock up: on · it stays over maximized windows",
        (false, true) => "Keep dock up: off · it slides away as usual",
        (true, false) => "Keep dock up: on (works in Dodge windows and Auto-hide)",
        (false, false) => "Keep dock up: off (works in Dodge windows and Auto-hide)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_and_glyph_follow_the_setting() {
        let mut pin = Pin::default();
        assert_eq!(pin.look().0, PIN);
        pin.shown = (true, true);
        assert_eq!(pin.look(), (PINNED, ON));
        assert!(label(pin.shown).contains("on"));
        pin.shown = (true, false);
        assert!(label(pin.shown).contains("Dodge windows"));
    }
}

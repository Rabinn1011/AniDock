//! Keep awake (5.11): a coffee cup. Click it and the PC won't go to sleep or turn the screen
//! off by itself until you click it again (user's picks: PC + screen, no timer). Amber while
//! on; hover says which.
//!
//! One Windows call, `SetThreadExecutionState`: "this thread needs the system and the display
//! for now" (`ES_CONTINUOUS` = until told otherwise). Windows forgets it when the thread or the
//! process ends, so a closed or crashed dock can never leave the PC stuck awake — and it always
//! starts off. It doesn't stop you locking, sleeping or shutting down by hand. No timers, no
//! cost.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};

use super::{Canvas, Text, Widget};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};

const WIDTH: f32 = 28.0;
/// A coffee cup, from Windows' icon font.
const CUP: &str = "\u{EC32}";
const ON: Tone = (Role::Warn, 1.0);
const OFF: Tone = (Role::Ink, 0.45);

/// Whether we're keeping the PC awake. One setting for the whole dock (two cups show the
/// same thing); only ever changed on the UI thread — the execution state belongs to the
/// thread that set it.
static AWAKE: AtomicBool = AtomicBool::new(false);

fn set_awake(on: bool) {
    let flags = if on {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED
    } else {
        ES_CONTINUOUS // = back to normal: the system may sleep again
    };
    // Returns the previous state, or 0 if it failed.
    if unsafe { SetThreadExecutionState(flags) }.0 == 0 {
        eprintln!("keep awake: Windows refused");
        return;
    }
    AWAKE.store(on, Ordering::SeqCst);
    super::wake(); // any other cup redraws too
}

#[derive(Default)]
pub struct Awake {
    /// What's drawn.
    shown: bool,
    /// This cup is in the dock: the dock has updated it at least once. Throwaway copies made
    /// only to measure the width (the "Add widget" menu, `widgets::new_width`) never are.
    in_dock: bool,
}

impl Widget for Awake {
    fn every(&self) -> Duration {
        // Only changes when clicked (`on_wake`); this is just a rare safety re-read.
        Duration::from_secs(600)
    }

    fn update(&mut self) -> bool {
        self.in_dock = true;
        let now = AWAKE.load(Ordering::SeqCst);
        std::mem::replace(&mut self.shown, now) != now
    }

    fn on_wake(&self) -> bool {
        true
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let colour = if self.shown { ON } else { OFF };
        canvas.text_tinted(CUP, Text::Button, colour, rect);
    }

    fn click(&self, _x: f32) -> Option<Action> {
        set_awake(!AWAKE.load(Ordering::SeqCst));
        None
    }

    fn compact(&self) -> Vec<super::Piece> {
        let colour = if self.shown { ON } else { OFF };
        vec![super::Piece::new(CUP, Text::Button, 18.0).tinted(colour)]
    }

    fn hover(&self) -> Option<String> {
        Some(label(self.shown).into())
    }
}

impl Drop for Awake {
    /// Removing the cup from the dock turns keep-awake off — otherwise it would stay on with
    /// nothing showing it. Only a cup that was in the dock: every right-click menu measures a
    /// throwaway cup for "Add widget", and dropping that one switched keep-awake off (user,
    /// 2026-12-01: "right-click on the dock and it's disabled").
    fn drop(&mut self) {
        if self.in_dock && AWAKE.load(Ordering::SeqCst) {
            set_awake(false);
        }
    }
}

fn label(on: bool) -> &'static str {
    if on {
        "Keeping awake: the PC won't sleep or turn the screen off"
    } else {
        "Keep awake: off"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throwaway_cup_leaves_keep_awake_alone() {
        AWAKE.store(true, Ordering::SeqCst); // (no Windows call: just the flag)
        drop(Awake::default()); // as `new_width` does when a menu opens
        assert!(AWAKE.load(Ordering::SeqCst));
        AWAKE.store(false, Ordering::SeqCst);
    }

    #[test]
    fn hover_says_whether_it_is_on() {
        assert!(label(true).starts_with("Keeping awake"));
        assert_eq!(Awake::default().hover().as_deref(), Some("Keep awake: off"));
    }
}

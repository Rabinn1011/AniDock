//! Mini graphs (5.1): the last few readings of a widget, drawn as thin bars beside its number
//! — like Task Manager's small graphs. Shared, so RAM / network can use them too.
//!
//! Cheap on purpose: the history is a fixed array (no memory allocated as readings come in),
//! and drawing it is one `FillRectangle` per bar — no shapes built per frame.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::Canvas;
use crate::render::rgba;

/// How many readings a graph shows: at one a second, the last 20 seconds.
pub const SAMPLES: usize = 20;
/// Of each bar's slot, this much is bar (the rest is the gap to the next one).
const BAR_SHARE: f32 = 0.7;

/// The graph's empty track behind the bars (theme token in 6.1). Each widget picks its bars'
/// colour.
const TRACK: (u32, f32) = (0xFFFFFF, 0.07);

/// The last `SAMPLES` readings, 0–100 each. A *ring buffer*: a new reading overwrites the
/// oldest one, so it never grows.
#[derive(Default)]
pub struct History {
    values: [u8; SAMPLES],
    /// How many readings it holds (up to `SAMPLES`).
    len: usize,
    /// Where the next reading goes.
    next: usize,
}

impl History {
    pub fn push(&mut self, percent: u32) {
        self.values[self.next] = percent.min(100) as u8;
        self.next = (self.next + 1) % SAMPLES;
        self.len = (self.len + 1).min(SAMPLES);
    }

    /// The readings, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = u8> + '_ {
        let start = (self.next + SAMPLES - self.len) % SAMPLES;
        (0..self.len).map(move |i| self.values[(start + i) % SAMPLES])
    }

    pub fn len(&self) -> usize {
        self.len
    }
}

impl Canvas<'_> {
    /// `history` as thin bars in `rect`, newest on the right (a young history fills in from
    /// the right, as the readings arrive), over a faint track. `colour` = (RGB, opacity).
    pub fn bars(&self, history: &History, rect: D2D_RECT_F, colour: (u32, f32)) {
        unsafe {
            self.brush.SetColor(&rgba(TRACK.0, TRACK.1));
            self.dc.FillRectangle(&rect, self.brush);
            self.brush.SetColor(&rgba(colour.0, colour.1));
            let slot = (rect.right - rect.left) / SAMPLES as f32;
            let height = rect.bottom - rect.top;
            let empty = SAMPLES - history.len();
            for (i, value) in history.iter().enumerate() {
                if value == 0 {
                    continue;
                }
                let left = rect.left + (empty + i) as f32 * slot;
                let bar = D2D_RECT_F {
                    left,
                    top: rect.bottom - height * f32::from(value) / 100.0,
                    right: left + slot * BAR_SHARE,
                    bottom: rect.bottom,
                };
                self.dc.FillRectangle(&bar, self.brush);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_keeps_the_newest_readings_oldest_first() {
        let mut h = History::default();
        assert_eq!(h.iter().count(), 0);
        h.push(5);
        h.push(250); // clamped
        assert_eq!(h.iter().collect::<Vec<_>>(), [5, 100]);
        for p in 0..30 {
            h.push(p);
        }
        assert_eq!(h.len(), SAMPLES);
        let newest: Vec<u8> = (10..30).collect();
        assert_eq!(h.iter().collect::<Vec<_>>(), newest);
    }
}

//! Mini graphs (5.1): the last few readings of a widget, drawn as thin bars beside its number
//! — like Task Manager's small graphs. Shared, so RAM / network can use them too.
//!
//! Cheap on purpose: the history is a fixed array (no memory allocated as readings come in),
//! and drawing it is one `FillRectangle` per bar — no shapes built per frame.

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text, label_over_value};
use crate::render::ink::ink;
use crate::theme::{Role, Tone};

/// How many readings a graph shows: at one every 2 s (CPU / RAM), the last 40 seconds.
pub const SAMPLES: usize = 20;
/// Of each bar's slot, this much is bar (the rest is the gap to the next one).
const BAR_SHARE: f32 = 0.7;

/// The graph's empty track behind the bars (theme token in 6.1). Each widget picks its bars'
/// colour.
const TRACK: Tone = (Role::Ink, 0.07);
/// Green bars (user, 5.1: CPU; 5.2: RAM too). A theme token in 6.1.
pub const GREEN: Tone = (Role::Good, 0.85);

/// How often CPU and RAM read (user, 5.4): every 2 s rather than every second — each change
/// of the number redraws the dock, and the CPU % changes almost every reading (idle cost
/// 0.05–0.07% at 1 s with graphs hidden). Both read at the same moment: one redraw for both.
pub const READOUT_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// A graphed readout (CPU, RAM): the number's column (fits "100%"), a gap, the graph.
const TEXT_W: f32 = 36.0;
const GAP: f32 = 4.0;
const GRAPH_W: f32 = 40.0;
/// Its whole width (`Widget::width`), with the graph and without.
pub const READOUT_WIDTH: f32 = TEXT_W + GAP + GRAPH_W;
pub const READOUT_NARROW: f32 = TEXT_W;
/// The graph's inset from the top and bottom of the widget's rect (32 px: the icon row plus 4
/// above and below): 20 px tall, about as tall as the two text lines, centred like them.
const GRAPH_INSET: f32 = 6.0;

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
    /// A readout in `rect`: `label` over `percent` ("–" until there's a reading), and with
    /// `graph` (`READOUT_WIDTH` wide; else `READOUT_NARROW`) `history` as `colour` bars beside.
    pub fn readout(
        &self,
        label: &str,
        percent: Option<u32>,
        graph: Option<(&History, Tone)>,
        rect: D2D_RECT_F,
    ) {
        let text = D2D_RECT_F {
            right: rect.left + TEXT_W,
            ..rect
        };
        if let Some((history, colour)) = graph {
            let area = D2D_RECT_F {
                left: text.right + GAP,
                top: rect.top + GRAPH_INSET,
                bottom: rect.bottom - GRAPH_INSET,
                ..rect
            };
            self.bars(history, area, colour);
        }
        let (label_at, value_at) = label_over_value(text);
        self.text(label, Text::Label, label_at);
        let value = percent.map_or_else(|| "–".to_owned(), |p| format!("{p}%"));
        self.text(&value, Text::Value, value_at);
    }

    /// `history` as thin bars in `rect`, newest on the right (a young history fills in from
    /// the right, as the readings arrive), over a faint track. `colour` = (RGB, opacity).
    pub fn bars(&self, history: &History, rect: D2D_RECT_F, colour: Tone) {
        unsafe {
            self.brush.SetColor(&ink(TRACK.0, TRACK.1));
            self.dc.FillRectangle(&rect, self.brush);
            self.brush.SetColor(&ink(colour.0, colour.1));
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

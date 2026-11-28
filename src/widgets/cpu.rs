//! CPU usage: "CPU" over "12%", once a second (4.2), and beside it the last 20 seconds as
//! thin bars (5.1, user's pick). Click → Task Manager.

use std::time::Duration;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::System::Threading::GetSystemTimes;

use super::graph::History;
use super::{Canvas, Text, Widget, label_over_value};
use crate::apps::winops::Action;

#[derive(Default)]
pub struct Cpu {
    /// The previous reading: (idle, total) time of all cores since boot, in 100 ns units.
    last: Option<(u64, u64)>,
    /// Usage between the last two readings, in whole percent (`None` until there are two).
    percent: Option<u32>,
    /// The readings so far, for the graph.
    history: History,
}

/// The number's column (fits "100%"), the gap, and the graph.
const TEXT_W: f32 = 36.0;
const GAP: f32 = 4.0;
const GRAPH_W: f32 = 40.0;
/// The graph's inset from the top and bottom of the widget's rect (32 px: the icon row plus 4
/// above and below): 20 px tall, about as tall as the two text lines, centred like them.
const GRAPH_INSET: f32 = 6.0;
/// The bars: green (user, 5.1). A theme token in 6.1.
const GRAPH_COLOUR: (u32, f32) = (0x4CD964, 0.85);

/// Idle and total (kernel + user) time of all cores since boot. Windows counts idle time as
/// kernel time, so total = kernel + user, and busy = total − idle.
fn times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    // A FILETIME is one 64-bit number stored as two 32-bit halves.
    let n = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some((n(idle), n(kernel) + n(user)))
}

/// Busy share between two readings, in whole percent. `None` if no time passed (two readings
/// in the same clock tick) — no answer rather than a made-up 0%.
fn usage(before: (u64, u64), after: (u64, u64)) -> Option<u32> {
    // `saturating_sub` stops at 0 instead of wrapping around (counters never go backwards,
    // but this can't panic or go wild if they ever did).
    let idle = after.0.saturating_sub(before.0);
    let total = after.1.saturating_sub(before.1);
    if total == 0 {
        return None;
    }
    let busy = total.saturating_sub(idle) as f64 / total as f64;
    Some((busy * 100.0).round().clamp(0.0, 100.0) as u32)
}

impl Widget for Cpu {
    fn every(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn update(&mut self) -> bool {
        let Some(now) = times() else {
            return false;
        };
        let mut changed = false;
        if let Some(last) = self.last
            && let Some(percent) = usage(last, now)
        {
            self.percent = Some(percent);
            // Every reading moves the graph along, even when the number stays the same: a
            // frame a second while the widget is visible.
            self.history.push(percent);
            changed = true;
        }
        self.last = Some(now);
        changed
    }

    fn width(&self) -> f32 {
        TEXT_W + GAP + GRAPH_W
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let text = D2D_RECT_F {
            right: rect.left + TEXT_W,
            ..rect
        };
        let graph = D2D_RECT_F {
            left: text.right + GAP,
            top: rect.top + GRAPH_INSET,
            bottom: rect.bottom - GRAPH_INSET,
            ..rect
        };
        canvas.bars(&self.history, graph, GRAPH_COLOUR);
        let (label, value) = label_over_value(text);
        canvas.text("CPU", Text::Label, label);
        let text = self
            .percent
            .map_or_else(|| "–".to_owned(), |p| format!("{p}%"));
        canvas.text(&text, Text::Value, value);
    }

    fn click(&self) -> Option<Action> {
        Some(Action::Launch {
            target: "taskmgr.exe".into(),
            args: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_is_the_busy_share_of_the_elapsed_time() {
        // 1 s on 4 cores = 40M units of total time; 30M of them idle → 25% busy.
        assert_eq!(usage((100, 1_000), (30_000_100, 40_001_000)), Some(25));
        assert_eq!(usage((0, 0), (0, 10)), Some(100));
        assert_eq!(usage((5, 5), (5, 5)), None, "no time passed");
    }

    #[test]
    fn first_reading_has_no_value_yet() {
        let mut cpu = Cpu::default();
        cpu.update();
        // Two readings in the same instant can't say anything either, so it may still be None;
        // what matters is that it never invents a number from a single reading.
        assert!(cpu.last.is_some());
        assert!(cpu.history.len() <= 1);
    }
}

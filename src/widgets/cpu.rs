//! CPU usage: "CPU" over "12%", every 2 s (`READOUT_EVERY`), and beside it the last 40 s as
//! thin bars (5.1, user's pick). Click → Task Manager.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::System::Threading::GetSystemTimes;

use super::graph::{GREEN, History, READOUT_EVERY, READOUT_NARROW, READOUT_WIDTH};
use super::{Canvas, Widget};
use crate::apps::winops::Action;

#[derive(Default)]
pub struct Cpu {
    /// The previous reading: (idle, total) time of all cores since boot, in 100 ns units.
    last: Option<(u64, u64)>,
    /// Usage between the last two readings, in whole percent (`None` until there are two).
    percent: Option<u32>,
    /// The readings so far, for the graph.
    history: History,
    /// The mini graph is shown (5.3: off unless switched on).
    graph: bool,
    /// The CPU spike alarm (6.7, user's pick): at or above `SPIKE` for `SPIKE_FOR` → one
    /// anger vein, then not again until it has dropped below `CALM`.
    spike: Spike,
}

/// Busy at least this much (percent)...
const SPIKE: u32 = 90;
/// ...for this long → the alarm.
const SPIKE_FOR: Duration = Duration::from_secs(5);
/// Re-armed once it drops below this (a load hovering around 90% doesn't keep firing).
const CALM: u32 = 70;

#[derive(Default)]
struct Spike {
    /// Since when every reading has been ≥ `SPIKE`.
    high_since: Option<Instant>,
    /// Fired this spike already (wait for calm).
    fired: bool,
    /// Fired, not yet taken by `take_alarm`.
    pending: bool,
}

impl Spike {
    /// A new reading of `percent` at `now`.
    fn note(&mut self, percent: u32, now: Instant) {
        if percent >= SPIKE {
            let since = *self.high_since.get_or_insert(now);
            if !self.fired && now.duration_since(since) >= SPIKE_FOR {
                self.fired = true;
                self.pending = true;
            }
        } else {
            self.high_since = None;
            if percent < CALM {
                self.fired = false;
            }
        }
    }
}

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
        READOUT_EVERY
    }

    fn update(&mut self) -> bool {
        let Some(now) = times() else {
            return false;
        };
        let mut changed = false;
        if let Some(last) = self.last
            && let Some(percent) = usage(last, now)
        {
            changed = self.percent != Some(percent);
            self.percent = Some(percent);
            // Kept even while the graph is hidden (switched on, it has its history at once).
            self.history.push(percent);
            self.spike.note(percent, Instant::now());
            // A shown graph moves along with every reading, even when the number stays the
            // same: a frame per reading while it's visible. Hidden: only when the number changes.
            changed |= self.graph;
        }
        self.last = Some(now);
        changed
    }

    fn width(&self) -> f32 {
        if self.graph {
            READOUT_WIDTH
        } else {
            READOUT_NARROW
        }
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let graph = self.graph.then_some((&self.history, GREEN));
        canvas.readout("CPU", self.percent, graph, rect);
    }

    fn compact(&self) -> Vec<super::Piece> {
        vec![
            super::Piece::new("CPU", super::Text::Label, 26.0),
            super::Piece::new(super::percent(self.percent), super::Text::Value, 32.0),
        ]
    }

    fn take_alarm(&mut self) -> bool {
        std::mem::take(&mut self.spike.pending)
    }

    fn graph(&self) -> Option<bool> {
        Some(self.graph)
    }

    fn set_graph(&mut self, on: bool) {
        self.graph = on;
    }

    fn click(&self, _x: f32) -> Option<Action> {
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
    fn a_spike_fires_once_after_five_seconds_until_it_calms_down() {
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        let mut cpu = Cpu::default();
        let mut feed = |percent, s| {
            cpu.spike.note(percent, at(s));
            cpu.take_alarm()
        };
        assert!(!feed(95, 0) && !feed(97, 2) && !feed(92, 4), "not 5 s yet");
        assert!(feed(99, 6), "5 s flat out");
        assert!(
            !feed(99, 8) && !feed(85, 10) && !feed(95, 12),
            "once per spike"
        );
        assert!(!feed(95, 18), "85% wasn't calm: still the same spike");
        assert!(!feed(60, 20), "calm");
        assert!(!feed(95, 22) && !feed(95, 24));
        assert!(feed(95, 28), "a new spike fires again");
        // A dip below 90% restarts the 5 s.
        let mut cpu = Cpu::default();
        let mut feed = |percent, s| {
            cpu.spike.note(percent, at(s));
            cpu.take_alarm()
        };
        assert!(!feed(95, 0) && !feed(80, 4) && !feed(95, 6) && !feed(95, 10));
        assert!(feed(95, 12));
    }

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

//! RAM usage (5.2): "RAM" over "54%" and the last 40 s as green bars, like the CPU
//! widget (user). Hover: how much of how much is in use. Click → Task Manager.
//!
//! Cheap: one `GlobalMemoryStatusEx` call every 2 s — Windows' own "memory load" figure (what
//! Task Manager's Memory % is based on). Updated in the same wake-up as the CPU widget.

use std::time::Duration;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

use super::graph::{GREEN, History, READOUT_EVERY, READOUT_NARROW, READOUT_WIDTH};
use super::{Canvas, Widget};
use crate::apps::winops::Action;

#[derive(Default)]
pub struct Ram {
    /// Memory in use, whole percent (`None` until read).
    percent: Option<u32>,
    /// In use and total, in bytes (for the hover label).
    used: u64,
    total: u64,
    history: History,
    /// The mini graph is shown (5.3: off unless switched on).
    graph: bool,
}

/// (percent in use, bytes in use, bytes in total), or `None` if Windows won't say.
fn read() -> Option<(u32, u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        // Windows checks this to know which version of the struct we mean.
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    let total = status.ullTotalPhys;
    let used = total.saturating_sub(status.ullAvailPhys);
    Some((status.dwMemoryLoad.min(100), used, total))
}

/// Bytes as GB with one decimal, e.g. "9.8".
fn gb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 30) as f64)
}

impl Widget for Ram {
    fn every(&self) -> Duration {
        READOUT_EVERY
    }

    fn update(&mut self) -> bool {
        let Some((percent, used, total)) = read() else {
            return false;
        };
        let changed = self.percent != Some(percent);
        self.percent = Some(percent);
        self.used = used;
        self.total = total;
        self.history.push(percent); // kept while hidden too
        // A shown graph moves along with every reading: a frame per reading while it's visible
        // (shared with the CPU widget's, which updates in the same wake-up).
        changed || self.graph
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
        canvas.readout("RAM", self.percent, graph, rect);
    }

    fn compact(&self) -> Vec<super::Piece> {
        vec![
            super::Piece::new("RAM", super::Text::Label, 28.0),
            super::Piece::new(super::percent(self.percent), super::Text::Value, 32.0),
        ]
    }

    fn hover(&self) -> Option<String> {
        self.percent?;
        Some(format!(
            "Memory: {} of {} GB in use",
            gb(self.used),
            gb(self.total)
        ))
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
    fn a_reading_fills_in_the_number_the_graph_and_the_hover() {
        let mut ram = Ram::default();
        assert!(
            ram.hover().is_none(),
            "nothing to say before the first reading"
        );
        assert!(ram.update());
        let percent = ram.percent.expect("Windows reports memory load");
        assert!(percent <= 100);
        assert!(ram.used <= ram.total && ram.total > 0);
        assert_eq!(ram.history.len(), 1);
        assert!(ram.hover().unwrap().starts_with("Memory: "));
    }

    #[test]
    fn sizes_show_as_gigabytes() {
        assert_eq!(gb(16 * (1 << 30)), "16.0");
        assert_eq!(gb(10_522_669_875), "9.8");
    }
}

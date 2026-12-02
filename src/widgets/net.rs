//! Network speed (5.3): "↑ 12 KB/s" over "↓ 1.2 MB/s" for the active connection — the one
//! Windows routes internet traffic through right now (user's picks: two small numbers, active
//! connection only). Hover: which connection. Click → Task Manager (its per-app network use).
//!
//! Cheap: once a second, a routing-table lookup plus that one adapter's byte counters
//! (`GetIfEntry2`) — no table of every adapter. Speed = bytes since the last reading ÷ the time
//! since then. A frame only when the text changes, so an idle network costs no drawing.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use super::{Canvas, Text, Widget};
use crate::apps::winops::Action;
use crate::shell::network::internet_interface;

/// Fits "↓ 999 KB/s".
const WIDTH: f32 = 62.0;

#[derive(Default)]
pub struct Net {
    /// The last reading: which adapter, its (received, sent) byte counters, and when.
    last: Option<(u32, (u64, u64), Instant)>,
    /// Bytes per second (down, up); `None` until two readings of the same adapter.
    speed: Option<(u64, u64)>,
    /// The connection's name ("Wi-Fi", "Ethernet"); empty = none.
    name: String,
    /// What's drawn (to tell whether it changed).
    shown: (String, String),
}

/// Bytes per second as short text: "0 KB/s", "640 KB/s", "1.2 MB/s", "35 MB/s", "1.1 GB/s".
fn rate(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let b = bytes as f64;
    if b < 1000.0 * K {
        format!("{:.0} KB/s", b / K)
    } else if b < 10.0 * K * K {
        format!("{:.1} MB/s", b / (K * K))
    } else if b < 1000.0 * K * K {
        format!("{:.0} MB/s", b / (K * K))
    } else {
        format!("{:.1} GB/s", b / (K * K * K))
    }
}

/// Bytes per second between two counter readings `secs` apart.
fn per_second(before: u64, after: u64, secs: f64) -> u64 {
    // Counters only go up, unless the adapter was reset: then no answer beats a huge one.
    (after.saturating_sub(before) as f64 / secs.max(0.001)) as u64
}

impl Net {
    fn lines(&self) -> (String, String) {
        match self.speed {
            Some((down, up)) => (format!("↑ {}", rate(up)), format!("↓ {}", rate(down))),
            None => ("↑ –".into(), "↓ –".into()),
        }
    }
}

impl Widget for Net {
    fn every(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn update(&mut self) -> bool {
        let now = Instant::now();
        match internet_interface() {
            Some(row) => {
                let counters = (row.InOctets, row.OutOctets);
                self.speed = match self.last {
                    // The same adapter as last time: bytes since then ÷ time since then.
                    Some((index, before, at)) if index == row.InterfaceIndex => {
                        let secs = now.duration_since(at).as_secs_f64();
                        Some((
                            per_second(before.0, counters.0, secs),
                            per_second(before.1, counters.1, secs),
                        ))
                    }
                    _ => None, // first reading, or the connection changed (Wi-Fi → cable)
                };
                self.last = Some((row.InterfaceIndex, counters, now));
                let alias = &row.Alias;
                let len = alias.iter().position(|&c| c == 0).unwrap_or(alias.len());
                self.name = String::from_utf16_lossy(&alias[..len]);
            }
            None => {
                self.last = None;
                self.speed = None;
                self.name.clear();
            }
        }
        let lines = self.lines();
        let changed = lines != self.shown;
        self.shown = lines;
        changed
    }

    fn width(&self) -> f32 {
        WIDTH
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let mid = (rect.top + rect.bottom) / 2.0;
        let (up, down) = &self.shown;
        // Two lines, a little apart from the middle (the rect is 32 px tall).
        canvas.text(
            up,
            Text::Small,
            D2D_RECT_F {
                top: rect.top + 2.0,
                bottom: mid + 1.0,
                ..rect
            },
        );
        canvas.text(
            down,
            Text::Small,
            D2D_RECT_F {
                top: mid - 1.0,
                bottom: rect.bottom - 2.0,
                ..rect
            },
        );
    }

    /// Side by side in the bar: "↓ 1.2 MB/s  ↑ 12 KB/s" (download first: what you watch).
    fn compact(&self) -> Vec<super::Piece> {
        let (up, down) = &self.shown;
        vec![
            super::Piece::new(down.clone(), Text::Small, 66.0),
            super::Piece::new(up.clone(), Text::Small, 66.0),
        ]
    }

    fn hover(&self) -> Option<String> {
        if self.name.is_empty() {
            return Some("No network connection".into());
        }
        let (up, down) = &self.shown;
        Some(format!("{}   {up}   {down}", self.name))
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
    fn rates_are_short() {
        assert_eq!(rate(0), "0 KB/s");
        assert_eq!(rate(640 * 1024), "640 KB/s");
        assert_eq!(rate(999 * 1024), "999 KB/s");
        assert_eq!(rate(1200 * 1024), "1.2 MB/s");
        assert_eq!(rate(35 * 1024 * 1024), "35 MB/s");
        assert_eq!(rate(1200 * 1024 * 1024), "1.2 GB/s");
    }

    #[test]
    fn speed_is_bytes_since_the_last_reading_per_second() {
        assert_eq!(per_second(1000, 3000, 2.0), 1000);
        assert_eq!(
            per_second(5000, 10, 1.0),
            0,
            "a reset counter is not a huge speed"
        );
    }

    #[test]
    fn nothing_to_show_until_two_readings() {
        let net = Net::default();
        assert_eq!(net.lines(), ("↑ –".to_owned(), "↓ –".to_owned()));
    }
}

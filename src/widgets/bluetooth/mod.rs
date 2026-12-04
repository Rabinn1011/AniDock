//! Bluetooth battery (5.14): the battery of connected Bluetooth devices that report one —
//! earbuds, headsets, mice. One column per device (user): its kind's icon over "99%" (kind.rs);
//! up to `MAX_SHOWN` side by side, hover lists them all. Click → Bluetooth settings.
//!
//! Where it comes from: Windows keeps each paired device's battery level as a *device
//! property* (the one Settings → Bluetooth shows), on the device's entries in the device
//! tree: the classic "BTHENUM" ones and the Bluetooth LE "BTHLE" ones. We read it with
//! cfgmgr32, the plain device-tree functions — no Bluetooth API, nothing loaded besides a
//! small system DLL, microseconds per read. A pair of earbuds has several entries (hands-free,
//! audio, LE, ...), all with the same *container ID* (Windows' "one physical device" tag):
//! we group by that.
//!
//! Only levels from a *live link* count: an entry keeps the last level it ever reported. Found
//! live (user's Galaxy Buds3 Pro, 5.14): the classic hands-free entry followed the buds (83%
//! with both in, 100% with only the right one in), while two LE entries said 99% / 100% all
//! along — stale, from an earlier LE connection. The "connected" flag sits on the device's main
//! entry of each kind (classic BTHENUM, LE BTHLE), not on the hands-free entry. So: a level
//! counts if that device's link *of the same kind* is connected. That shows what Settings
//! shows. Per-bud levels aren't something Windows knows (the buds' own app reads them over
//! Samsung's protocol).
//!
//! Files: mod.rs (the widget, grouping entries into devices), read.rs (reading the device
//! tree), kind.rs (device kinds and their icons), tests.rs.
//!
//! When: every 30 s (batteries drain slowly), and soon after Windows says devices changed
//! (`WM_DEVICECHANGE`, see `Widget::on_device_change`) — so buds appear when you connect them.

use std::time::Duration;

mod kind;
mod read;
#[cfg(test)]
mod tests;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::GUID;

use super::{Canvas, Text, Widget, label_over_value};
use crate::apps::winops::Action;
use crate::theme::{Role, Tone};
use kind::Kind;

/// One device's column (fits "100%"), and at most this many side by side.
const COLUMN: f32 = 34.0;
const MAX_SHOWN: usize = 3;

/// Low battery colours, like the status island's battery (theme tokens in 6.1).
const AMBER: Tone = (Role::Warn, 1.0);
const RED: Tone = (Role::Bad, 1.0);
/// The Bluetooth sign when nothing's connected.
const DIM: Tone = (Role::Ink, 0.35);

/// One entry in the device tree.
struct Node {
    container: Option<GUID>,
    /// A Bluetooth LE entry (BTHLE); else classic (BTHENUM).
    le: bool,
    name: String,
    connected: bool,
    battery: Option<u8>,
    /// Bluetooth "class of device" (classic entries only; see kind.rs).
    class: Option<u32>,
}

/// A connected device with its battery level(s), e.g. one per earbud.
#[derive(PartialEq, Debug)]
struct Device {
    name: String,
    kind: Kind,
    levels: Vec<u8>,
}

impl Device {
    fn lowest(&self) -> u8 {
        self.levels.iter().copied().min().unwrap_or(0)
    }
}

#[derive(Default)]
pub struct Bluetooth {
    devices: Vec<Device>,
    /// Read at least once (until then: "–", not "no devices").
    read: bool,
}

impl Widget for Bluetooth {
    fn every(&self) -> Duration {
        Duration::from_secs(30)
    }

    fn update(&mut self) -> bool {
        let devices = devices(read::read_nodes());
        let changed = !self.read || devices != self.devices;
        if changed && cfg!(debug_assertions) {
            eprintln!("bluetooth: {devices:?}");
        }
        self.devices = devices;
        self.read = true;
        changed
    }

    fn width(&self) -> f32 {
        // Changes only when a device (dis)connects; the dock follows.
        COLUMN * self.devices.len().clamp(1, MAX_SHOWN) as f32
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let column = |i: usize| {
            let left = rect.left + i as f32 * COLUMN;
            label_over_value(D2D_RECT_F {
                left,
                right: left + COLUMN,
                ..rect
            })
        };
        if self.devices.is_empty() {
            // Nothing connected: a dim Bluetooth sign over a dash.
            let (icon, value) = column(0);
            canvas.text_tinted(Kind::Other.glyph(), Text::Icon, DIM, icon);
            canvas.text("–", Text::Label, value);
            return;
        }
        for (i, device) in self.devices.iter().take(MAX_SHOWN).enumerate() {
            let (icon, value) = column(i);
            canvas.text(device.kind.glyph(), Text::Icon, icon);
            let level = device.lowest();
            let text = format!("{level}%");
            match level {
                0..=10 => canvas.text_tinted(&text, Text::Value, RED, value),
                11..=20 => canvas.text_tinted(&text, Text::Value, AMBER, value),
                _ => canvas.text(&text, Text::Value, value),
            }
        }
    }

    /// Each device's sign and its lowest battery, side by side ("🎧 80%"); none: a dim sign.
    fn compact(&self) -> Vec<super::Piece> {
        use super::Piece;
        if self.devices.is_empty() {
            return vec![
                Piece::new(Kind::Other.glyph(), Text::Icon, 15.0).tinted(DIM),
                Piece::new("–", Text::Label, 10.0),
            ];
        }
        let mut pieces = Vec::new();
        for device in self.devices.iter().take(MAX_SHOWN) {
            pieces.push(Piece::new(device.kind.glyph(), Text::Icon, 15.0));
            let level = device.lowest();
            let value = Piece::new(format!("{level}%"), Text::Value, 32.0);
            pieces.push(match level {
                0..=10 => value.tinted(RED),
                11..=20 => value.tinted(AMBER),
                _ => value,
            });
        }
        pieces
    }

    fn hover(&self) -> Option<String> {
        if self.devices.is_empty() {
            return Some("No connected Bluetooth device reports its battery".into());
        }
        let lines: Vec<String> = self
            .devices
            .iter()
            .map(|d| {
                let levels: Vec<String> = d.levels.iter().map(|l| format!("{l}%")).collect();
                format!("{}  {}", d.name, levels.join(" · "))
            })
            .collect();
        Some(lines.join("   |   "))
    }

    fn on_device_change(&self) -> bool {
        true
    }

    fn click(&self, _x: f32) -> Option<Action> {
        Some(Action::Launch {
            target: "ms-settings:bluetooth".into(),
            args: String::new(),
        })
    }
}

/// The connected devices that report a battery, from the device-tree entries: grouped by
/// container, in the order first seen, with the levels from their live links (see the top of
/// this file). Named after the container's shortest entry name (the others add "Hands-Free
/// AG", "Avrcp Transport", ...). Entries without a container ID stand alone.
fn devices(nodes: Vec<Node>) -> Vec<Device> {
    #[derive(Default)]
    struct Group {
        container: Option<GUID>,
        name: String,
        class: Option<u32>,
        /// Connected over classic / LE.
        classic: bool,
        le: bool,
        /// (from an LE entry?, level)
        levels: Vec<(bool, u8)>,
    }
    let mut groups: Vec<Group> = Vec::new();
    for node in nodes {
        let at = node
            .container
            .and_then(|c| groups.iter().position(|g| g.container == Some(c)));
        let group = match at {
            Some(i) => &mut groups[i],
            None => {
                groups.push(Group {
                    container: node.container,
                    ..Default::default()
                });
                groups.last_mut().expect("just pushed")
            }
        };
        if node.le {
            group.le |= node.connected;
        } else {
            group.classic |= node.connected;
        }
        if !node.name.is_empty() && (group.name.is_empty() || node.name.len() < group.name.len()) {
            group.name = node.name;
        }
        group.levels.extend(node.battery.map(|b| (node.le, b)));
        group.class = group.class.or(node.class);
    }
    groups
        .into_iter()
        .map(|g| Device {
            levels: g
                .levels
                .iter()
                .filter(|&&(le, _)| if le { g.le } else { g.classic })
                .map(|&(_, level)| level)
                .collect(),
            name: g.name,
            kind: g.class.map_or(Kind::Other, Kind::from_class),
        })
        .filter(|d| !d.levels.is_empty())
        .collect()
}

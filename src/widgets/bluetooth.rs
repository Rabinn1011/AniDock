//! Bluetooth battery (5.14): the battery of connected Bluetooth devices that report one —
//! earbuds, headsets, mice. "BT" over "99%", the lowest level (the one that runs out first;
//! user's pick); hover for every level. Click → Bluetooth settings.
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
//! When: every 30 s (batteries drain slowly), and soon after Windows says devices changed
//! (`WM_DEVICECHANGE`, see `Widget::on_device_change`) — so buds appear when you connect them.

use std::time::Duration;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_Get_DevNode_PropertyW,
    CM_Get_Device_ID_List_SizeW, CM_Get_Device_ID_ListW, CM_LOCATE_DEVNODE_NORMAL,
    CM_Locate_DevNodeW, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::DEVPROPTYPE;
use windows::Win32::Foundation::DEVPROPKEY;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::{GUID, PCWSTR, w};

use super::{Canvas, Text, Widget, label_over_value};
use crate::apps::winops::Action;

/// The battery level, 0–100 (a byte). Not in the `windows` crate's list: it's the key
/// Settings uses (`{104EA319-...} 2`).
const BATTERY: DEVPROPKEY = key(0x104EA319_6EE2_4701_BD47_8DDBF425BBE5, 2);
/// Whether the device is connected right now (a bool).
const CONNECTED: DEVPROPKEY = key(0x83DA6326_97A6_4088_9453_A1923F573B29, 15);
/// `DEVPKEY_Device_ContainerId` (a GUID) and `DEVPKEY_Device_FriendlyName` (text).
const CONTAINER: DEVPROPKEY = key(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C, 2);
const NAME: DEVPROPKEY = key(0xA45C254E_DF1C_4EFD_8020_67D146A850E0, 14);

const fn key(fmtid: u128, pid: u32) -> DEVPROPKEY {
    DEVPROPKEY {
        fmtid: GUID::from_u128(fmtid),
        pid,
    }
}

/// Low battery colours, like the status island's battery (theme tokens in 6.1).
const AMBER: (u32, f32) = (0xFFB02E, 1.0);
const RED: (u32, f32) = (0xFF5A4F, 1.0);

/// One entry in the device tree.
struct Node {
    container: Option<GUID>,
    /// A Bluetooth LE entry (BTHLE); else classic (BTHENUM).
    le: bool,
    name: String,
    connected: bool,
    battery: Option<u8>,
}

/// A connected device with its battery level(s), e.g. one per earbud.
#[derive(PartialEq, Debug)]
struct Device {
    name: String,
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
        let devices = devices(read_nodes());
        let changed = !self.read || devices != self.devices;
        if changed && cfg!(debug_assertions) {
            eprintln!("bluetooth: {devices:?}");
        }
        self.devices = devices;
        self.read = true;
        changed
    }

    fn width(&self) -> f32 {
        36.0 // fits "100%"
    }

    fn draw(&self, canvas: &Canvas, rect: D2D_RECT_F) {
        let (label, value) = label_over_value(rect);
        canvas.text("BT", Text::Label, label);
        match self.devices.iter().map(Device::lowest).min() {
            Some(level) => {
                let text = format!("{level}%");
                match level {
                    0..=10 => canvas.text_tinted(&text, Text::Value, RED, value),
                    11..=20 => canvas.text_tinted(&text, Text::Value, AMBER, value),
                    _ => canvas.text(&text, Text::Value, value),
                }
            }
            None => canvas.text("–", Text::Label, value),
        }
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

    fn click(&self) -> Option<Action> {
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
        })
        .filter(|d| !d.levels.is_empty())
        .collect()
}

/// Every present Bluetooth entry in the device tree, classic and LE.
fn read_nodes() -> Vec<Node> {
    let mut nodes = Vec::new();
    for (enumerator, le) in [(w!("BTHENUM"), false), (w!("BTHLE"), true)] {
        for id in device_ids(enumerator) {
            let mut devinst = 0u32;
            let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
            let found = unsafe {
                CM_Locate_DevNodeW(&mut devinst, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL)
            };
            if found != CR_SUCCESS {
                continue;
            }
            let mut buf = [0u8; 512];
            let container = property(devinst, &CONTAINER, &mut buf)
                .filter(|b| b.len() == 16)
                .map(guid);
            let name = property(devinst, &NAME, &mut buf).map_or_else(String::new, utf16);
            let connected = property(devinst, &CONNECTED, &mut buf).is_some_and(|b| b[0] != 0);
            let battery = property(devinst, &BATTERY, &mut buf).map(|b| b[0].min(100));
            nodes.push(Node {
                container,
                le,
                name,
                connected,
                battery,
            });
        }
    }
    nodes
}

/// The IDs of the present devices under `enumerator` ("BTHENUM\{...}_VID&...").
fn device_ids(enumerator: PCWSTR) -> Vec<String> {
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, enumerator, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0u16; len as usize];
    if unsafe { CM_Get_Device_ID_ListW(enumerator, &mut list, flags) } != CR_SUCCESS {
        return Vec::new();
    }
    // A "multi-string": IDs separated by a 0, the list ended by an extra 0.
    list.split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

/// One property of a device-tree entry, into `buf`. `None` if it doesn't have it (or it's
/// bigger than `buf`; nothing we read is).
fn property<'a>(devinst: u32, key: &DEVPROPKEY, buf: &'a mut [u8]) -> Option<&'a [u8]> {
    let mut kind = DEVPROPTYPE::default();
    let mut size = buf.len() as u32;
    let read = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            key,
            &mut kind,
            Some(buf.as_mut_ptr()),
            &mut size,
            0,
        )
    };
    (read == CR_SUCCESS && size > 0).then(|| &buf[..size as usize])
}

/// A GUID from its 16 bytes as Windows stores it (the first three fields little-endian).
fn guid(b: &[u8]) -> GUID {
    let tail: [u8; 8] = b[8..16].try_into().unwrap_or_default();
    GUID::from_values(
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        tail,
    )
}

/// Text property (UTF-16, 0-terminated) → String.
fn utf16(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .take_while(|&c| c != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(container: u128, name: &str, connected: bool, battery: Option<u8>) -> Node {
        Node {
            container: Some(GUID::from_u128(container)),
            le: false,
            name: name.into(),
            connected,
            battery,
        }
    }

    #[test]
    fn entries_of_one_device_are_grouped_and_only_live_links_count() {
        let le = |n: Node| Node { le: true, ..n };
        // The user's buds with only the right one in (5.14): the main classic entry says
        // connected, the hands-free entry has the live level, the LE entries are stale.
        let devices = devices(vec![
            node(1, "Buds Avrcp Transport", false, None),
            node(1, "Buds Hands-Free AG", false, Some(100)),
            node(1, "Buds", true, None),
            le(node(1, "Buds", false, Some(99))),
            le(node(1, "Buds", false, Some(100))),
            node(2, "Speaker Hands-Free AG", false, Some(70)), // paired, not here
            node(2, "Speaker", false, None),
            node(3, "Mouse", true, None),       // connected, no battery
            le(node(4, "Pen", true, Some(50))), // a connected LE device counts
        ]);
        assert_eq!(
            devices,
            [
                Device {
                    name: "Buds".into(),
                    levels: vec![100],
                },
                Device {
                    name: "Pen".into(),
                    levels: vec![50],
                },
            ]
        );
    }

    #[test]
    fn the_widget_shows_the_lowest_level_and_lists_all_on_hover() {
        let bt = Bluetooth {
            devices: vec![
                Device {
                    name: "Buds".into(),
                    levels: vec![80, 60],
                },
                Device {
                    name: "Mouse".into(),
                    levels: vec![40],
                },
            ],
            read: true,
        };
        assert_eq!(
            bt.hover().as_deref(),
            Some("Buds  80% · 60%   |   Mouse  40%")
        );
        assert_eq!(bt.devices.iter().map(Device::lowest).min(), Some(40));
    }

    #[test]
    fn guids_read_from_windows_bytes_match_their_text_form() {
        // {8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C} as stored in memory.
        let stored = [
            0x06, 0xD2, 0x7E, 0x8C, 0x8A, 0x3F, 0x27, 0x48, 0xB3, 0xAB, 0xAE, 0x9E, 0x1F, 0xAE,
            0xFC, 0x6C,
        ];
        assert_eq!(
            guid(&stored),
            GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C)
        );
    }
}

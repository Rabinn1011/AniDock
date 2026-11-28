//! Bluetooth widget: grouping entries into devices, kinds, labels.

use super::kind::Kind;
use super::read::guid;
use super::*;

fn node(container: u128, name: &str, connected: bool, battery: Option<u8>) -> Node {
    Node {
        container: Some(GUID::from_u128(container)),
        le: false,
        name: name.into(),
        connected,
        battery,
        class: None,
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
        Node {
            class: Some(0x244404), // the buds' class of device: wearable headset
            ..node(1, "Buds", true, None)
        },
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
                kind: Kind::Headphones,
                levels: vec![100],
            },
            Device {
                name: "Pen".into(),
                kind: Kind::Other,
                levels: vec![50],
            },
        ]
    );
}

#[test]
fn hover_lists_every_device_and_level() {
    let bt = Bluetooth {
        devices: vec![
            Device {
                name: "Buds".into(),
                kind: Kind::Headphones,
                levels: vec![80, 60],
            },
            Device {
                name: "Mouse".into(),
                kind: Kind::Mouse,
                levels: vec![40],
            },
        ],
        read: true,
    };
    assert_eq!(
        bt.hover().as_deref(),
        Some("Buds  80% · 60%   |   Mouse  40%")
    );
    assert_eq!(bt.width(), 2.0 * COLUMN, "a column per device");
}

#[test]
fn guids_read_from_windows_bytes_match_their_text_form() {
    // {8C7ED206-3F8A-4827-B3AB-AE9E1FAEFC6C} as stored in memory.
    let stored = [
        0x06, 0xD2, 0x7E, 0x8C, 0x8A, 0x3F, 0x27, 0x48, 0xB3, 0xAB, 0xAE, 0x9E, 0x1F, 0xAE, 0xFC,
        0x6C,
    ];
    assert_eq!(
        guid(&stored),
        GUID::from_u128(0x8C7ED206_3F8A_4827_B3AB_AE9E1FAEFC6C)
    );
}

#[test]
fn the_width_follows_the_devices_up_to_three() {
    let device = |level| Device {
        name: "x".into(),
        kind: Kind::Other,
        levels: vec![level],
    };
    let mut bt = Bluetooth::default();
    assert_eq!(bt.width(), COLUMN, "nothing connected: one column");
    bt.devices = (0..5).map(device).collect();
    assert_eq!(bt.width(), MAX_SHOWN as f32 * COLUMN);
}

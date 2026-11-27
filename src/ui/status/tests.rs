//! Unit tests for the status island.

use super::draw::battery_colour;
use super::*;

#[test]
fn next_minute_is_within_a_minute() {
    let ms = ms_to_next_minute();
    assert!((50..=60_050).contains(&ms), "{ms}");
}

fn island() -> Status {
    let mut s = Status::default();
    assert!(s.refresh(), "first read changes the text");
    s.set_surface(D2D_SIZE_F {
        width: 1536.0,
        height: 80.0,
    });
    s
}

#[test]
fn battery_colours() {
    let b = |percent, plugged| quick::Battery { percent, plugged };
    assert_eq!(battery_colour(b(5, true)), GREEN); // charging beats low
    assert_eq!(battery_colour(b(100, true)), GREEN);
    assert_eq!(battery_colour(b(10, false)), RED);
    assert_eq!(battery_colour(b(11, false)), AMBER);
    assert_eq!(battery_colour(b(20, false)), AMBER);
    assert_eq!(battery_colour(b(21, false)), INK);
}

#[test]
fn island_gets_its_own_hover_trail() {
    let frame = 1.0 / 60.0;
    let mut s = island();
    s.set_trail(true);
    let r = s.rect();
    let y = r.top + 10.0;
    // Fast sweep (15 px per frame = 900 px/s) across the island: dust.
    s.set_pointer(Some((r.left + 10.0, y)));
    s.tick(frame);
    for i in 1..=6 {
        assert!(s.set_pointer(Some((r.left + 10.0 + 15.0 * i as f32, y))));
        s.tick(frame);
    }
    assert!(s.puffs.any(), "no puffs over the island");
    // The same sweep left of the island (over the gap / the dock) is none of its business.
    s.set_trail(false);
    s.set_trail(true);
    s.set_pointer(Some((r.left - 200.0, y)));
    s.tick(frame);
    for i in 1..=6 {
        assert!(!s.set_pointer(Some((r.left - 200.0 + 15.0 * i as f32, y))));
        s.tick(frame);
    }
    assert!(!s.puffs.any());
}

#[test]
fn clock_text_and_island_size() {
    let s = island();
    assert!(!s.time.is_empty() && !s.date.is_empty());
    let r = s.rect();
    assert!(r.right < 1536.0 && r.left < r.right - PAD * 2.0);
    assert_eq!(r.bottom - r.top, BAR_HEIGHT);
    assert_eq!(s.hit(r.left - 1.0, r.top + 1.0), None);
    assert_eq!(s.hit(r.left + 1.0, r.top + 1.0), Some(Part::Tray));
    let quick = r.left + PAD + CHEVRON_W + ICON_GAP + 2.0;
    assert_eq!(s.hit(quick, r.top + 1.0), Some(Part::Quick));
    assert_eq!(s.hit(r.right - 1.0, r.top + 1.0), Some(Part::Clock));
}

#[test]
fn quick_group_grows_with_what_there_is() {
    let mut s = island();
    let bare = s.rect().right - s.rect().left;
    let state = quick::State {
        net: Net::Wifi(4),
        volume: Some((0.5, false)),
        battery: Some(quick::Battery {
            percent: 83,
            plugged: false,
        }),
    };
    assert!(s.set_quick(state));
    assert!(!s.set_quick(state), "same state: nothing to redraw");
    let full = s.rect().right - s.rect().left;
    // Speaker + battery + "83%" make it wider; the right edge stays put.
    assert!(full > bare + ICON + BATTERY_W, "{bare} → {full}");
    assert!(s.battery_text.is_some());
}

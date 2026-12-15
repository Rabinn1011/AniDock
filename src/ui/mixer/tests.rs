use super::audio::{App, sort};
use super::layout::*;

#[test]
fn the_panel_grows_with_its_rows() {
    let none = layout(200.0, 2, false, 0);
    let two = layout(200.0, 2, false, 2);
    // No apps: the "no sound" line instead of rows.
    assert!(none.empty.is_some() && none.rows.is_empty());
    assert!(two.empty.is_none());
    assert_eq!(two.h, PAD + CAPTION_H + GAP + MASTER_H + 2.0 * (GAP + ROW_H) + PAD);
    // The device list pushes everything under it down.
    let listed = layout(200.0, 3, true, 2);
    assert_eq!(listed.devices.len(), 3);
    assert!(listed.master.top > two.master.top + 3.0 * DEVICE_ROW);
    assert!(listed.h > two.h);
}

#[test]
fn a_long_device_name_stays_inside() {
    let l = layout(900.0, 1, false, 0);
    assert_eq!(l.caption.right, W - PAD);
}

#[test]
fn clicks_find_the_right_part() {
    let l = layout(200.0, 2, false, 2);
    let mid = |r: &windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F| {
        ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0)
    };
    let (x, y) = mid(&l.caption);
    assert_eq!(l.hit(x, y), Some(Hit::Caption));
    let (x, y) = mid(&l.master_mute);
    assert_eq!(l.hit(x, y), Some(Hit::MasterMute));
    let (x, y) = mid(&l.master_track);
    assert_eq!(l.hit(x, y), Some(Hit::MasterSlider));
    let (x, y) = mid(&l.rows[1].mute);
    assert_eq!(l.hit(x, y), Some(Hit::AppMute(1)));
    // A slider takes a press a few px above its track.
    let t = l.rows[0].track;
    assert_eq!(l.hit(t.left + 5.0, t.top - 5.0), Some(Hit::AppSlider(0)));
    // The icon isn't a slider, but it's on the row (the wheel works there).
    let (x, y) = mid(&l.rows[0].icon);
    assert_eq!(l.hit(x, y), Some(Hit::AppRow(0)));
    // The gap between rows is nothing.
    assert_eq!(l.hit(100.0, l.rows[0].rect.bottom + GAP / 2.0), None);
}

#[test]
fn sliders_read_whole_percents_inside_the_track() {
    let t = rect(100.0, 0.0, 300.0, 12.0);
    assert_eq!(level_at(&t, 100.0), 0.0);
    assert_eq!(level_at(&t, 200.0), 0.5);
    assert_eq!(level_at(&t, 50.0), 0.0);
    assert_eq!(level_at(&t, 400.0), 1.0);
    assert_eq!(level_at(&t, 100.0 + 200.0 * 0.333), 0.33);
}

#[test]
fn the_wheel_steps_two_percent_and_stops_at_the_ends() {
    assert_eq!(stepped(0.37, 1, 0.02), 0.39);
    assert_eq!(stepped(0.99, 3, 0.02), 1.0);
    assert_eq!(stepped(0.01, -1, 0.02), 0.0);
}

#[test]
fn playing_apps_come_first_then_by_name() {
    let app = |name: &str, playing| App {
        key: name.to_lowercase(),
        exe: String::new(),
        name: name.into(),
        level: 1.0,
        muted: false,
        playing,
        volumes: Vec::new(),
    };
    let mut apps = vec![
        app("zoom", false),
        app("Firefox", true),
        app("discord", true),
        app("Audacity", false),
    ];
    sort(&mut apps);
    let names: Vec<_> = apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["discord", "Firefox", "Audacity", "zoom"]);
}

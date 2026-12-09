//! Unit tests for the status island.

use super::draw::battery_colour;
use super::*;

#[test]
fn next_minute_is_within_a_minute() {
    let ms = ms_to_next_minute();
    assert!((50..=60_050).contains(&ms), "{ms}");
}

#[test]
fn day_or_month_first() {
    assert!(!day_first("M/d/yyyy")); // US
    assert!(day_first("dd.MM.yyyy")); // Turkish, German
    assert!(day_first("dd/MM/yyyy")); // UK
    assert!(!day_first("yyyy-MM-dd")); // ISO: month before day
    assert!(day_first("'d'yyyy d MMMM")); // quoted text doesn't count... the first real one does
    assert!(day_first("yyyy")); // neither: day first
}

#[test]
fn top_bar_form() {
    let mut s = island();
    let island_rect = s.rect();
    let bar = Form::Bar {
        height: 28.0,
        centre: false,
    };
    assert!(s.set_form(bar));
    assert!(!s.set_form(bar), "no change, no redraw");
    s.set_surface(D2D_SIZE_F {
        width: 1536.0,
        height: 84.0, // the strip and the effects' room under it
    });
    let r = s.rect();
    // The right end of the bar, its full height.
    assert_eq!((r.top, r.bottom), (0.0, 28.0));
    assert_eq!(r.right, 1536.0 - BAR_RIGHT_GAP);
    // The clock is one line: date and time side by side, so the items are wider than the island.
    assert!(r.right - r.left > island_rect.right - island_rect.left);
    // Clicks: the clock at the right end, the `^` at the left.
    assert_eq!(s.hit(r.right - 10.0, 14.0), Some(Part::Clock));
    assert_eq!(s.hit(r.left + 12.0, 14.0), Some(Part::Tray));
    assert_eq!(s.hit(r.right - 10.0, 40.0), None, "below the bar");
    assert_eq!(s.leftmost(), r.left);
    // Labels hang below the bar.
    if let Some((_, y)) = s.speaker_label_spot() {
        assert_eq!(y, 28.0 + 8.0);
    }
    // And back.
    assert!(s.set_form(Form::Island));
    assert!(!s.on_top());
}

#[test]
fn top_bar_clock_in_the_centre() {
    let mut s = island();
    s.set_form(Form::Bar {
        height: 28.0,
        centre: false,
    });
    s.set_surface(D2D_SIZE_F {
        width: 1536.0,
        height: 84.0,
    });
    let with_clock = s.rect();
    assert!(s.set_form(Form::Bar {
        height: 28.0,
        centre: true,
    }));
    let r = s.rect();
    // The group at the right is narrower by the clock, and still ends at the right.
    assert_eq!(r.right, with_clock.right);
    assert!(r.right - r.left < with_clock.right - with_clock.left);
    // Its right end is Quick Settings now; the middle of the bar is the clock.
    assert_eq!(s.hit(r.right - 3.0, 14.0), Some(Part::Quick));
    assert_eq!(s.hit(768.0, 14.0), Some(Part::Clock));
    assert_eq!(s.hit(500.0, 14.0), None);
    // The app name stops short of the clock, not the group at the right.
    assert!(s.leftmost() < 768.0);
    let (fx_x, _) = s.fx_spot(Part::Clock, 0.0);
    assert!((fx_x - 768.0).abs() < 1.0);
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
    use battery::Power::*;
    let b = |percent, power| quick::Battery {
        percent,
        power,
        saver: false,
    };
    let saver = |percent, power| quick::Battery {
        saver: true,
        ..b(percent, power)
    };
    assert_eq!(battery_colour(b(5, Charging)), GREEN); // charging beats low
    assert_eq!(battery_colour(b(100, Holding)), GREEN);
    assert_eq!(battery_colour(b(10, OnBattery)), RED);
    assert_eq!(battery_colour(b(11, OnBattery)), AMBER);
    assert_eq!(battery_colour(b(20, OnBattery)), AMBER);
    assert_eq!(battery_colour(b(21, OnBattery)), INK);
    // Energy saver: amber, even plugged in; a critical battery still shows red.
    assert_eq!(battery_colour(saver(80, OnBattery)), AMBER);
    assert_eq!(battery_colour(saver(80, Charging)), AMBER);
    assert_eq!(battery_colour(saver(8, OnBattery)), RED);
    // Plugged in but draining: red, whatever else is going on.
    assert_eq!(battery_colour(b(87, Draining)), RED);
    assert_eq!(battery_colour(saver(87, Draining)), RED);
}

#[test]
fn plugged_in_is_not_charging() {
    use battery::Power::*;
    use battery::classify;
    // (ac, charging, discharging, rate mW, settling)
    assert_eq!(
        classify(false, false, true, Some(-12_000), false),
        OnBattery
    );
    assert_eq!(classify(true, true, false, Some(20_800), false), Charging);
    // Full, or Lenovo holding it at 95–100%: nothing flows.
    assert_eq!(classify(true, false, false, Some(0), false), Holding);
    // The fault seen on 2026-12-05: "plugged in", battery draining at 23 W.
    assert_eq!(classify(true, false, true, Some(-23_000), false), Draining);
    // ...but not in the first seconds after plugging in, while the flow settles.
    assert_eq!(classify(true, false, true, Some(-23_000), true), Holding);
    // A trickle (a full battery on AC) or an unknown rate isn't a fault.
    assert_eq!(classify(true, false, true, Some(-800), false), Holding);
    assert_eq!(classify(true, false, true, None, false), Holding);
}

#[test]
fn battery_hover_says_whats_left() {
    use battery::Power::*;
    let b = |percent, power, saver| quick::Battery {
        percent,
        power,
        saver,
    };
    let label = battery::label;
    assert_eq!(
        label(b(76, OnBattery, false), Some(11_520), None),
        "Battery 76% · 3 h 12 min left"
    );
    assert_eq!(
        label(b(9, OnBattery, false), Some(45 * 60 + 30), None),
        "Battery 9% · 45 min left"
    );
    assert_eq!(label(b(76, OnBattery, false), None, None), "Battery 76%");
    assert_eq!(
        label(b(76, OnBattery, false), Some(11_520), Some(-12_340)),
        "Battery 76% · 3 h 12 min left · using 12.3 W"
    );
    assert_eq!(
        label(b(76, Charging, false), None, None),
        "Battery 76% · Charging"
    );
    assert_eq!(
        label(b(87, Charging, false), None, Some(20_784)),
        "Battery 87% · Charging 20.8 W"
    );
    assert_eq!(
        label(b(100, Holding, false), None, Some(0)),
        "Battery 100% · Fully charged"
    );
    assert_eq!(
        label(b(97, Holding, false), None, Some(0)),
        "Battery 97% · Plugged in, not charging"
    );
    assert_eq!(
        label(b(87, Draining, false), None, Some(-23_596)),
        "Battery 87% · Plugged in but draining 23.6 W · reseat the charger"
    );
    assert_eq!(
        label(b(50, OnBattery, true), Some(3600), None),
        "Battery 50% · 1 h 0 min left · Energy saver on"
    );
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
        privacy: [false; 2],
        net: Net::Wifi(4),
        volume: Some((0.5, false)),
        battery: Some(quick::Battery {
            percent: 83,
            power: battery::Power::OnBattery,
            saver: false,
        }),
    };
    assert!(s.set_quick(state));
    assert!(!s.set_quick(state), "same state: nothing to redraw");
    let full = s.rect().right - s.rect().left;
    // Speaker + battery + "83%" make it wider; the right edge stays put.
    assert!(full > bare + ICON + BATTERY_W, "{bare} → {full}");
    assert!(s.battery_text.is_some());
}

#[test]
fn the_battery_has_a_hover_spot_only_with_a_battery() {
    let mut s = island();
    let mid = s.rect().top + 10.0;
    let state = quick::State {
        privacy: [false; 2],
        net: Net::Wifi(4),
        volume: Some((0.5, false)),
        battery: None,
    };
    s.set_quick(state);
    assert!(s.battery_label_spot().is_none());
    s.set_quick(quick::State {
        battery: Some(quick::Battery {
            percent: 83,
            power: battery::Power::OnBattery,
            saver: false,
        }),
        ..state
    });
    let (x, bottom) = s.battery_label_spot().expect("a battery");
    assert!(bottom < s.rect().top, "above the island");
    assert!(s.on_battery(x, mid));
    assert!(
        !s.on_battery(s.rect().right - 5.0, mid),
        "the clock isn't the battery"
    );
    assert!(!s.on_battery(x, s.rect().top - 5.0), "above the island");
}

#[test]
fn volume_steps_are_2_percent_in_whole_percents() {
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert!(close(quick::stepped(0.50, 1), 0.52));
    assert!(close(quick::stepped(0.50, -3), 0.44));
    assert!(close(quick::stepped(0.37, 1), 0.39));
    assert!(
        close(quick::stepped(0.4449, 1), 0.46),
        "rounded to a whole percent"
    );
    assert!(close(quick::stepped(0.99, 2), 1.0), "never above 100 %");
    assert!(close(quick::stepped(0.01, -5), 0.0), "never below 0");
}

#[test]
fn volume_labels() {
    assert_eq!(quick::volume_label(Some((0.45, false))), "Volume 45%");
    assert_eq!(quick::volume_label(Some((0.45, true))), "Muted (45%)");
    assert_eq!(quick::volume_label(None), "No audio device");
}

#[test]
fn privacy_icons_sit_after_the_chevron_only_while_in_use() {
    let mut s = island();
    let mut state = quick::State {
        net: Net::Wifi(4),
        ..Default::default()
    };
    s.set_quick(state);
    let (net_before, width_before) = (s.net_left(), s.rect().right - s.rect().left);
    let mid = s.rect().top + BAR_HEIGHT / 2.0;
    assert!(
        s.privacy_at(net_before - ICON, mid).is_none(),
        "none in use: no icons"
    );
    // The microphone and the camera in use.
    state.privacy = [true, true];
    assert!(s.set_quick(state));
    let icons: Vec<_> = s.privacy_icons().collect();
    assert_eq!(icons.len(), 2);
    let (mic, mic_left) = icons[0];
    let (camera, camera_left) = icons[1];
    assert_eq!(
        (mic, camera),
        (privacy::Sensor::Mic, privacy::Sensor::Camera)
    );
    assert!(mic_left > s.tray_end() && camera_left > mic_left);
    // The network moves over for them, the island grows by as much, and both are found.
    let grown = s.rect().right - s.rect().left;
    assert_eq!(grown - width_before, 2.0 * (ICON + ICON_GAP));
    assert!(s.net_left() > camera_left + ICON);
    assert_eq!(
        s.privacy_at(mic_left + ICON / 2.0, mid),
        Some(privacy::Sensor::Mic)
    );
    assert_eq!(
        s.privacy_at(camera_left + 1.0, mid),
        Some(privacy::Sensor::Camera)
    );
    assert_eq!(s.hit(mic_left + 1.0, mid), Some(Part::Quick));
    // The camera stops: only the microphone's icon is left.
    state.privacy = [true, false];
    assert!(s.set_quick(state));
    assert!(s.privacy_label_spot(privacy::Sensor::Camera).is_none());
    assert!(s.privacy_label_spot(privacy::Sensor::Mic).is_some());
    assert_eq!(
        s.rect().right - s.rect().left - width_before,
        ICON + ICON_GAP
    );
}

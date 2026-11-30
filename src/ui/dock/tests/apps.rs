//! Icons coming and going, the launch bounce, pin matching.

use super::*;

#[test]
fn closed_apps_shrink_away_in_place_then_go() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b", "c"]));
    settle(&mut dock);
    let c_before = dock.shown[2].left;

    dock.update(&tracker(&["a", "c"])); // b closed
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe", r"c:\c.exe"]);
    assert!(dock.tiles[1].leaving);
    assert_eq!(
        dock.hit_test(dock.bar_origin().0 + dock.shown[1].left + 1.0),
        None
    );
    dock.tick(0.1);
    assert!(dock.tiles[1].presence() < 1.0, "shrinking");
    assert!(dock.shown[2].left < c_before, "c slides into the gap");
    settle(&mut dock);
    assert_eq!(dock.tiles[1].presence(), 0.0);
    assert_eq!(dock.tiles[1].pill_width.value(), 0.0, "no pill left behind");

    dock.update(&tracker(&["a", "c"])); // next update drops it
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\c.exe"]);
}

#[test]
fn new_apps_grow_in_and_reopened_ones_grow_back() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b"]));
    assert_eq!(
        dock.tiles[1].presence(),
        1.0,
        "first update: no intro animation"
    );
    settle(&mut dock);

    dock.update(&tracker(&["a", "b", "c"]));
    assert_eq!(dock.tiles[2].presence(), 0.0, "starts invisible");
    let width_before = dock.rest_width;
    settle(&mut dock);
    assert_eq!(dock.tiles[2].presence(), 1.0);
    assert!(dock.rest_width > width_before);

    dock.update(&tracker(&["a", "c"])); // b closes...
    dock.tick(0.05);
    dock.update(&tracker(&["a", "b", "c"])); // ...and reopens mid-shrink
    assert!(!dock.tiles.iter().any(|g| g.leaving));
    settle(&mut dock);
    assert_eq!(dock.tiles[1].presence(), 1.0);
}

#[test]
fn new_icons_pop_in_visibly() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a"]));
    dock.update(&tracker(&["a", "b"]));
    let (mut peak, mut frames_to_full): (f32, Option<i32>) = (0.0, None);
    for frame in 1..=60 {
        dock.tick(1.0 / 60.0);
        let pop = dock.shown[1].pop;
        peak = peak.max(pop);
        if frames_to_full.is_none() && pop >= 1.0 {
            frames_to_full = Some(frame);
        }
    }
    // Long enough to see (the first version was done in ~0.25 s, unnoticed)...
    assert!(frames_to_full.unwrap() >= 10, "{frames_to_full:?}");
    // ...with a visible overshoot, and settled after a second.
    assert!(peak > 1.1 && peak < 1.25, "peak {peak}");
    settle(&mut dock);
    assert_eq!(dock.shown[1].pop, 1.0);
}

#[test]
fn launch_bounce_hops_until_the_window_appears() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a"]));
    assert!(dock.launching(0));
    let mut highest: f32 = 0.0;
    for _ in 0..60 {
        dock.tick(1.0 / 60.0); // one second: still waiting for the app
        highest = highest.max(dock.shown[0].lift);
    }
    assert!(dock.tiles[0].bounce.is_some());
    assert!(highest > BOUNCE_HEIGHT * 0.95 && highest <= BOUNCE_HEIGHT);
    // The bounce reaches above the bar, so the hot rect must too.
    assert!(dock.hot_rect().top < dock.bar_origin().1);

    dock.update(&tracker(&["a", "a2"])); // unrelated app: still bouncing
    assert!(!dock.tiles[0].bounce.as_ref().unwrap().done);
    let mut t = tracker(&["a", "a"]); // a second "a" window: launched
    t.windows[1].hwnd = HWND(9 as *mut _);
    dock.update(&t);
    // Finishes the current hop (lands), then stops — within one hop.
    let mut frames = 0;
    while dock.tiles[0].bounce.is_some() {
        dock.tick(1.0 / 60.0);
        frames += 1;
        assert!(frames <= (BOUNCE_PERIOD * 60.0) as i32 + 1, "didn't land");
    }
    assert!(dock.tiles[0].lift() == 0.0);
}

#[test]
fn growing_and_bouncing_icons_stay_inside_the_hot_rect() {
    for presence in [0.15, 0.5, 0.85] {
        let mut dock = magnified_dock(7, 0.0);
        for i in [2, 3, 5] {
            dock.tiles[i].presence.snap(presence);
        }
        dock.launching(4);
        let (ox, oy) = dock.bar_origin();
        let mut x = ox - 100.0;
        while x < ox + 500.0 {
            dock.pointer = x;
            dock.tick(1.0 / 60.0); // advances the bounce, re-places
            let hot = dock.hot_rect();
            let (ox, oy2) = dock.bar_origin();
            assert_eq!(oy, oy2);
            let eps = 0.01;
            for p in &dock.shown {
                assert!(ox + p.left >= hot.left - eps, "p={presence} x={x}");
                assert!(
                    ox + p.left + p.size <= hot.right + eps,
                    "p={presence} x={x}"
                );
                assert!(oy + p.top() >= hot.top - eps, "p={presence} x={x}");
            }
            x += 0.5;
        }
    }
}

#[test]
fn bounce_gives_up_after_the_timeout() {
    let mut b = Bounce {
        t: 0.0,
        done: false,
        windows_at_start: 0,
        focused_at_start: false,
        answered: false,
        failed: false,
    };
    let mut frames = 0;
    while b.step(1.0 / 60.0) {
        frames += 1;
        assert!(frames < 60 * 10);
    }
    assert!(b.t >= BOUNCE_TIMEOUT && b.t < BOUNCE_TIMEOUT + BOUNCE_PERIOD + 0.02);
}

#[test]
fn squirrel_pins_match_their_versioned_app() {
    let discord = Pin {
        name: "Discord".into(),
        exe: r"C:\Users\u\AppData\Local\Discord\Update.exe".into(),
        args: "--processStart Discord.exe".into(),
        ..Default::default()
    };
    let local = r"c:\users\u\appdata\local";
    assert!(pin_runs(
        &discord,
        &format!(r"{local}\discord\app-1.0.9270\discord.exe")
    ));
    assert!(pin_runs(&discord, &format!(r"{local}\discord\update.exe")));
    // Not: another program, another app's folder, or outside a version folder.
    assert!(!pin_runs(
        &discord,
        &format!(r"{local}\discord\app-1.0.9270\other.exe")
    ));
    assert!(!pin_runs(
        &discord,
        &format!(r"{local}\slack\app-4.0\discord.exe")
    ));
    assert!(!pin_runs(
        &discord,
        &format!(r"{local}\discord\discord.exe")
    ));
    assert_eq!(
        squirrel_target(r#"--processStart "Slack.exe""#).as_deref(),
        Some("slack.exe")
    );
    assert_eq!(
        squirrel_target("--processStart=Teams.exe").as_deref(),
        Some("teams.exe")
    );
    assert_eq!(squirrel_target("--other x"), None);
    // An ordinary pin still matches only its own exe.
    let explorer = Pin {
        exe: r"C:\WINDOWS\explorer.exe".into(),
        ..Default::default()
    };
    assert!(pin_runs(&explorer, r"c:\windows\explorer.exe"));
    assert!(!pin_runs(&explorer, r"c:\windows\system32\notepad.exe"));
}

#[test]
fn magnification_setting_is_clamped() {
    let mut dock = Dock::default();
    dock.set_magnification(9.0);
    assert_eq!(dock.magnification, 2.5);
    dock.set_magnification(f32::NAN);
    assert_eq!(dock.magnification, 1.0);
}

// ---- Dragging (2.5) ----

#[test]
fn click_effects_go_where_the_clicked_thing_is() {
    let mut dock = magnified_dock(3, 0.0);
    let (ox, oy) = dock.bar_origin();
    // An app icon: its middle, full size; and found again by its anchor as it moves.
    let (anchor, at, scale) = dock.fx_spot(1).expect("spot");
    let (l, t, r, b) = dock.shown[1].drawn();
    assert_eq!(at, (ox + (l + r) / 2.0, oy + (t + b) / 2.0));
    assert_eq!(scale, 1.0);
    dock.pointer = at.0; // magnify around it: it grows and moves
    dock.place();
    let (l, t, r, b) = dock.shown[1].drawn();
    assert_eq!(
        dock.locate_fx(anchor),
        Some((ox + (l + r) / 2.0, oy + (t + b) / 2.0))
    );
    // Start and Search: smaller, over the button.
    let (start, at, scale) = dock.shell_fx_spot(true).unwrap();
    assert!(scale < 1.0 && at.0 < dock.locate_fx(anchor).unwrap().0);
    let (search, s_at, _) = dock.shell_fx_spot(false).unwrap();
    assert!(start != search && s_at.0 > at.0);
    // Nothing for a tile that isn't there; an unknown anchor isn't found.
    assert!(dock.fx_spot(9).is_none());
    assert!(dock.locate_fx(0).is_none());
}

#[test]
fn windows_opening_and_closing_puff_on_their_icons() {
    crate::anim::fx::set_level(crate::theme::Preset::Subtle);
    let kinds = |dock: &mut Dock| -> Vec<(usize, DockFx)> {
        let spots = dock.take_fx();
        spots
            .into_iter()
            .map(|((anchor, ..), _, kind)| {
                let i = dock
                    .tiles
                    .iter()
                    .position(|t| super::super::effects::anchor_of(&t.app_id) == anchor);
                (i.unwrap(), kind)
            })
            .collect()
    };
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b", "b"]));
    settle(&mut dock);
    assert!(
        kinds(&mut dock).is_empty(),
        "already open at start: no puffs"
    );
    // One of b's two windows closes (b stays): smoke on b; nothing else changed, but a frame.
    assert_eq!(dock.update(&tracker(&["a", "b"])), Change::Repaint);
    assert_eq!(kinds(&mut dock), [(1, DockFx::Closed)]);
    // c starts: dust on its (new) icon, which lands with a squash.
    dock.update(&tracker(&["a", "b", "c"]));
    assert_eq!(kinds(&mut dock), [(2, DockFx::Opened)]);
    assert!(dock.tiles[2].squash.is_moving());
    settle(&mut dock);
    // c quits: smoke where its icon shrinks away, at its middle. (The fake windows are
    // numbered by list position: quitting the last app keeps the others' numbers.)
    dock.update(&tracker(&["a", "b"]));
    assert!(dock.tiles[2].leaving);
    let (ox, oy) = dock.bar_origin();
    let (l, t, r, b) = dock.shown[2].drawn();
    let spots = dock.take_fx();
    assert_eq!(spots.len(), 1);
    let ((_, at, _), _, kind) = spots[0];
    assert_eq!(kind, DockFx::Closed);
    assert_eq!(at, (ox + (l + r) / 2.0, oy + (t + b) / 2.0));
    assert!(dock.take_fx().is_empty(), "each only once");
    settle(&mut dock);
    dock.update(&tracker(&["a", "b"]));
    dock.take_fx();

    // Launched from the dock: no "opened elsewhere" effect while it bounces; once the window
    // is there and it lands, the landing dust only.
    assert!(dock.launching(0));
    dock.update(&tracker(&["a", "b", "a"]));
    assert!(dock.take_fx().is_empty(), "still in the air");
    settle(&mut dock);
    assert_eq!(kinds(&mut dock), [(0, DockFx::Launched)]);
}

#[test]
fn a_minimized_windows_effect_plays_on_its_apps_icon() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b"]));
    settle(&mut dock);
    // b's window (hwnd 2): b's icon, the same spot as a click on it.
    let spot = dock.window_fx_spot(HWND(2 as *mut _));
    assert_eq!(spot, dock.fx_spot(1));
    assert!(spot.is_some());
    assert!(
        dock.window_fx_spot(HWND(9 as *mut _)).is_none(),
        "not one of ours"
    );
}

#[test]
fn a_pressed_icon_squashes_on_the_bar_and_springs_back() {
    crate::anim::fx::set_level(crate::theme::Preset::Subtle);
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b"]));
    settle(&mut dock);
    let rest = dock.shown[1].drawn();
    assert!(dock.press(Press::Tile(1)));
    for _ in 0..12 {
        dock.tick(1.0 / 60.0);
    }
    let (l, t, r, b) = dock.shown[1].squashed();
    assert!(
        r - l > rest.2 - rest.0 && b - t < rest.3 - rest.1,
        "wider, shorter"
    );
    assert_eq!(b, rest.3, "still standing on the bar");
    assert_eq!((l + r) / 2.0, (rest.0 + rest.2) / 2.0, "same middle");
    assert_eq!(
        dock.shown[1].drawn(),
        rest,
        "hit-testing goes by the icon at rest"
    );
    assert_eq!(
        dock.shown[0].squashed(),
        dock.shown[0].drawn(),
        "only the pressed one"
    );
    assert!(dock.release());
    assert!(!dock.release(), "nothing pressed any more");
    let mut frames = 0;
    while dock.tick(1.0 / 60.0) {
        frames += 1;
        assert!(frames < 60, "never rested");
    }
    assert_eq!(dock.shown[1].squashed(), rest);
    // Effects off: no squash.
    crate::anim::fx::set_level(crate::theme::Preset::None);
    assert!(!dock.press(Press::Start));
    crate::anim::fx::set_level(crate::theme::Preset::Subtle);
}

#[test]
fn launches_land_happy_or_sweating() {
    let kinds = |dock: &mut Dock| -> Vec<DockFx> {
        dock.take_fx().into_iter().map(|(.., kind)| kind).collect()
    };
    let land = |dock: &mut Dock| {
        let mut frames = 0;
        while dock.tiles[0].bounce.is_some() {
            dock.tick(1.0 / 60.0);
            frames += 1;
            assert!(frames < 60 * 10, "didn't land");
        }
    };
    // Its window came: the launch's dust.
    let mut dock = Dock::default();
    dock.update(&tracker(&["a"]));
    dock.take_fx();
    dock.launching(0);
    let mut t = tracker(&["a", "a"]);
    t.windows[1].hwnd = HWND(9 as *mut _);
    dock.update(&t);
    land(&mut dock);
    assert!(kinds(&mut dock).contains(&DockFx::Launched));

    // No window by the time the bounce gives up: a sweat drop (6.7).
    let mut dock = Dock::default();
    dock.update(&tracker(&["a"]));
    dock.take_fx();
    dock.launching(0);
    land(&mut dock);
    assert_eq!(kinds(&mut dock), [DockFx::GaveUp]);

    // Windows refused it: lands within a hop, sweating.
    let mut dock = Dock::default();
    dock.update(&tracker(&["a"]));
    dock.take_fx();
    dock.launching(0);
    dock.tick(0.1);
    dock.launch_failed();
    let mut frames = 0;
    while dock.tiles[0].bounce.is_some() {
        dock.tick(1.0 / 60.0);
        frames += 1;
        assert!(
            frames <= (BOUNCE_PERIOD * 60.0) as i32 + 1,
            "didn't land at once"
        );
    }
    assert_eq!(kinds(&mut dock), [DockFx::GaveUp]);
}

//! Attention (3.10).

use super::*;

#[test]
fn flashing_window_glows_until_it_gets_the_focus() {
    let mut dock = Dock::default();
    let mut t = tracker(&["a", "b"]);
    dock.update(&t);
    settle(&mut dock);
    let b = HWND(2 as *mut _);

    assert!(dock.flash(b));
    dock.tick(ALERT_PULSE_PERIOD / 2.0); // top of the first pulse
    assert!(dock.tiles[1].glow() > ALERT_STEADY);
    assert_eq!(dock.tiles[0].glow(), 0.0, "only the flashing app");
    settle(&mut dock); // pulses end: the frames stop...
    assert!(
        (dock.tiles[1].glow() - ALERT_STEADY).abs() < 1e-4,
        "...but it stays lit"
    );
    assert_eq!(dock.tiles[1].pill_width.value(), PILL_FOCUSED_WIDTH);
    // It keeps blinking (an app flashing until it's looked at): no new pulse, no frames.
    assert!(!dock.flash(b));
    assert!(!dock.tick(1.0 / 60.0));

    t.foreground = Some(b);
    dock.update(&t);
    settle(&mut dock);
    assert_eq!(dock.tiles[1].glow(), 0.0, "focus ends it");
    assert!(dock.attention.is_empty());

    // The focused window flashing doesn't light anything.
    assert!(!dock.flash(b));
}

#[test]
fn flash_stops_on_a_redraw_but_not_on_a_retitle() {
    let mut dock = Dock::default();
    let mut t = tracker(&["a"]);
    dock.update(&t);
    let a = t.windows[0].hwnd;
    dock.flash(a);

    // Blinking: "off", then "on" again before it settles → still lit.
    assert!(dock.flash_maybe_off(a, "a"));
    dock.flash(a);
    assert!(!dock.settle_flash_off());
    assert_eq!(dock.attention, [a]);

    // A new title isn't a flash stopping.
    assert!(!dock.flash_maybe_off(a, "(1) a"));
    t.windows[0].title = "(1) a".into();
    dock.update(&t);
    assert_eq!(dock.attention, [a]);

    // "Off" with nothing after it: FLASHW_STOP.
    assert!(dock.flash_maybe_off(a, "(1) a"));
    assert!(dock.settle_flash_off());
    assert!(dock.attention.is_empty());
    settle(&mut dock);
    assert_eq!(dock.tiles[0].glow(), 0.0);
}

#[test]
fn clicking_brings_the_window_that_wants_attention() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "a"])); // one app, two windows (handles 1 and 2)
    assert!(matches!(dock.click(0, false), Some(Action::Activate(h)) if h.0 as usize == 1));
    dock.flash(HWND(2 as *mut _));
    assert!(matches!(dock.click(0, false), Some(Action::Activate(h)) if h.0 as usize == 2));
}

#[test]
fn closing_the_last_used_window_brings_the_other_one() {
    let mut dock = Dock::default();
    let mut t = tracker(&["a", "a"]); // one app, two windows (handles 1 and 2)
    let two = HWND(2 as *mut _);
    t.foreground = Some(two);
    dock.update(&t); // window 2 used last
    t.windows.remove(1); // ...then closed; nothing has the focus
    t.foreground = None;
    dock.update(&t);
    assert!(matches!(dock.click(0, false), Some(Action::Activate(h)) if h.0 as usize == 1));
}

#[test]
fn a_new_flash_asks_for_the_alert_mark_once() {
    let mut dock = Dock::default();
    dock.update(&tracker(&["a", "b"]));
    dock.take_fx();
    let b = HWND(2 as *mut _);
    assert!(dock.flash(b));
    let fx: Vec<_> = dock.take_fx().into_iter().map(|(.., k)| k).collect();
    assert_eq!(fx, [DockFx::Attention]);
    // Still blinking: no second "!".
    dock.flash(b);
    assert!(dock.take_fx().is_empty());
}

// ---- Sections (4.1) ----

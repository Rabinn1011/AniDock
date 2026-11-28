//! Dragging (2.5).

use super::*;

#[test]
fn dragging_a_pin_reorders_and_saves() {
    let mut dock = dock_with(&["a", "b", "c"], &[]);
    let (cx, cy) = icon_center(&dock, 2);
    let saved = drag_and_drop(&mut dock, 0, cx + 10.0, cy).expect("pins changed");
    assert_eq!(pin_names(&saved), ["b", "c", "a"]);
    assert_eq!(pin_names(&dock.sections), ["b", "c", "a"]);
    assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\c.exe", r"c:\a.exe"]);
    settle(&mut dock);
    assert!(dock.drag_icon.is_none(), "landed");
    assert!(dock.tiles.iter().all(|g| g.shift.value() == 0.0));
}

#[test]
fn neighbours_slide_instead_of_jumping() {
    let mut dock = dock_with(&["a", "b", "c"], &[]);
    let b_left = dock.shown[1].left;
    let (x0, y0) = icon_center(&dock, 0);
    dock.begin_drag(0, x0, y0);
    // Past b's centre: b moves into a's old slot...
    let (bx, _) = icon_center(&dock, 1);
    dock.drag_to(bx + 5.0, y0);
    assert_eq!(dock.tiles[0].app_id, r"c:\b.exe");
    // ...gliding from where it was drawn, not jumping.
    assert!((dock.shown[0].left - b_left).abs() < 0.5);
    for _ in 0..5 {
        dock.tick(1.0 / 60.0);
    }
    let left = dock.shown[0].left;
    assert!(
        left < b_left - 1.0 && left > dock.tiles[0].rest_left,
        "{left}"
    );
}

#[test]
fn the_drop_spot_is_steady_while_the_mouse_moves_slowly() {
    let mut dock = dock_with(&["a", "b", "c", "d"], &[]);
    let (x0, y0) = icon_center(&dock, 0);
    dock.begin_drag(0, x0, y0);
    let mut slots = vec![];
    let mut x = x0;
    while x < x0 + 4.0 * (ICON + SPACING) {
        dock.drag_to(x, y0);
        dock.tick(1.0 / 60.0);
        if let Some(Slot::Pin { at: k, .. }) = dock.drag.as_ref().map(|d| d.slot)
            && slots.last() != Some(&k)
        {
            slots.push(k);
        }
        x += 1.0;
    }
    // Each position once, in order: no flip-flopping.
    assert_eq!(slots, [0, 1, 2, 3]);
}

#[test]
fn dragging_a_pin_off_unpins_it_in_a_poof() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let (x, y) = icon_center(&dock, 0);
    let above = dock.bar_origin().1 - DETACH - 10.0;
    let saved = drag_and_drop(&mut dock, 0, x, above).expect("pins changed");
    assert_eq!(pin_names(&saved), ["b"]);
    assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Poof);
    assert!(dock.poof.any());
    // The icon vanishes, the dust settles, then the drag window can close.
    settle(&mut dock);
    assert!(dock.drag_icon.is_none());
    dock.update(&tracker(&[])); // the shrunk-away icon is dropped
    assert_eq!(ids(&dock), [r"c:\b.exe"]);
    let _ = y;
}

#[test]
fn coming_back_onto_the_dock_doesnt_unpin() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let (x, y) = icon_center(&dock, 0);
    let (x0, y0) = (x, y);
    dock.begin_drag(0, x0, y0);
    dock.drag_to(x, dock.bar_origin().1 - DETACH - 10.0);
    assert_eq!(dock.drag.as_ref().unwrap().slot, Slot::Off);
    dock.tick(0.1);
    assert!(
        dock.drag_icon.as_ref().unwrap().opacity.value() < 0.9,
        "see-through"
    );
    dock.drag_to(x, y);
    assert_eq!(
        dock.drag.as_ref().unwrap().slot,
        Slot::Pin { section: 0, at: 0 }
    );
    assert!(
        dock.end_drag().is_none(),
        "back where it was: nothing to save"
    );
}

#[test]
fn unpinning_a_running_app_keeps_its_icon() {
    let mut dock = dock_with(&["a", "b"], &["a"]);
    let (x, _) = icon_center(&dock, 0);
    let above = dock.bar_origin().1 - DETACH - 10.0;
    let saved = drag_and_drop(&mut dock, 0, x, above);
    assert_eq!(pin_names(&saved.unwrap()), ["b"]);
    // Still open, so it's now a running app after the pins, growing back in.
    assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\a.exe"]);
    assert!(dock.tiles[1].pin.is_none() && !dock.tiles[1].leaving);
    settle(&mut dock);
    assert_eq!(dock.tiles[1].presence(), 1.0);
}

#[test]
fn dropping_a_running_app_among_the_pins_doesnt_pin_it() {
    let mut dock = dock_with(&["a", "b"], &["x"]);
    let (bx, by) = icon_center(&dock, 1);
    // Onto b's left half: it goes there (4.4b), but nothing is saved — it's still unpinned.
    assert!(drag_and_drop(&mut dock, 2, bx - 4.0, by).is_none());
    assert_eq!(pin_names(&dock.sections), ["a", "b"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
    assert!(dock.tiles[1].pin.is_none());
    assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Land);
}

#[test]
fn a_small_drag_of_a_running_app_changes_nothing() {
    let mut dock = dock_with(&["a"], &["x"]);
    let (x, y) = icon_center(&dock, 1);
    assert!(drag_and_drop(&mut dock, 1, x - 3.0, y - 3.0).is_none());
    // And dragging it off the dock doesn't remove it either.
    assert!(drag_and_drop(&mut dock, 1, x, y - 200.0).is_none());
    assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Land);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe"]);
}

#[test]
fn window_changes_mid_drag_keep_the_gap() {
    let mut dock = dock_with(&["a", "b", "c"], &[]);
    let (x0, y0) = icon_center(&dock, 0);
    dock.begin_drag(0, x0, y0);
    let (cx, _) = icon_center(&dock, 2);
    dock.drag_to(cx + 10.0, y0);
    assert_eq!(ids(&dock)[2], r"c:\a.exe");
    dock.update(&tracker(&["b", "z"])); // apps open while dragging
    assert_eq!(
        ids(&dock),
        [r"c:\b.exe", r"c:\c.exe", r"c:\a.exe", r"c:\z.exe"]
    );
    let saved = dock.end_drag().unwrap();
    assert_eq!(pin_names(&saved), ["b", "c", "a"]);
}

#[test]
fn a_cancelled_drag_puts_the_icon_back() {
    let mut dock = dock_with(&["a", "b", "c"], &[]);
    let (x0, y0) = icon_center(&dock, 0);
    dock.begin_drag(0, x0, y0);
    let (cx, _) = icon_center(&dock, 2);
    dock.drag_to(cx + 10.0, y0);
    dock.cancel_drag();
    assert!(dock.drag.is_none());
    assert_eq!(pin_names(&dock.sections), ["a", "b", "c"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe", r"c:\c.exe"]);
}

#[test]
fn the_landing_icon_flies_to_its_slot() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let (bx, by) = icon_center(&dock, 1);
    drag_and_drop(&mut dock, 0, bx + 10.0, by - 30.0);
    // Now hidden in the dock (the drag window shows it) until it arrives.
    let view = dock.ghost_view().unwrap();
    assert!(view.y < by - 20.0, "starts where it was dropped");
    let mut frames = 0;
    while dock.drag_icon.is_some() {
        dock.tick(1.0 / 60.0);
        frames += 1;
        assert!(frames < 60, "never landed");
    }
    assert!(dock.ghost_view().is_none());
    assert!(frames > 8, "a visible flight, {frames} frames");
}

#[test]
fn the_whole_window_takes_the_mouse_while_dragging() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let (x0, y0) = icon_center(&dock, 0);
    dock.begin_drag(0, x0, y0);
    let hot = dock.hot_rect();
    assert_eq!((hot.top, hot.bottom), (0.0, HEADROOM + BAR_HEIGHT));
    assert_eq!((hot.left, hot.right), (0.0, 1000.0));
    dock.end_drag();
    settle(&mut dock);
    assert!(dock.hot_rect().left > 0.0, "back to the bar");
}

// ---- Right-click menu (2.6) ----

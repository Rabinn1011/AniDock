//! Running apps keep the spot they were dragged to, while they're open (4.4b).

use super::*;

/// `x` (running) dragged from the end to between the pins a and b.
fn x_between_a_and_b() -> Dock {
    let mut dock = dock_with(&["a", "b"], &["x"]);
    let (bx, by) = icon_center(&dock, 1);
    assert!(drag_and_drop(&mut dock, 2, bx - 4.0, by).is_none());
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
    dock
}

#[test]
fn a_dragged_running_app_stays_put_while_windows_come_and_go() {
    let mut dock = x_between_a_and_b();
    // Another app opens (a rebuild from scratch): x keeps its spot, y goes to the end.
    dock.update(&tracker(&["x", "y"]));
    settle(&mut dock);
    assert_eq!(
        ids(&dock),
        [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe", r"c:\y.exe"]
    );
    // Nothing of this is saved: the pins are as they were.
    assert_eq!(pin_names(&dock.sections), ["a", "b"]);
}

#[test]
fn closing_the_app_forgets_its_spot() {
    let mut dock = x_between_a_and_b();
    dock.update(&tracker(&[])); // x closed
    settle(&mut dock);
    dock.update(&tracker(&[])); // its shrunk-away icon is dropped
    dock.update(&tracker(&["x"])); // reopened: at the end again, like Windows
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe", r"c:\x.exe"]);
}

#[test]
fn moving_a_pin_keeps_the_running_apps_where_they_are() {
    let mut dock = x_between_a_and_b();
    // b to the front: b, a, x — x still follows a.
    let (ax, ay) = icon_center(&dock, 0);
    let saved = drag_and_drop(&mut dock, 2, ax - 4.0, ay).expect("moved");
    assert_eq!(pin_names(&saved), ["b", "a"]);
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\a.exe", r"c:\x.exe"]);
}

#[test]
fn a_pin_dropped_after_a_running_app_stays_after_it() {
    let mut dock = x_between_a_and_b();
    // a onto b's right half: x, b, a. (Saved pin order: b, a.)
    let (bx, by) = icon_center(&dock, 2);
    let saved = drag_and_drop(&mut dock, 0, bx + 4.0, by).expect("moved");
    assert_eq!(pin_names(&saved), ["b", "a"]);
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\x.exe", r"c:\b.exe", r"c:\a.exe"]);
}

#[test]
fn a_spot_follows_its_section_when_the_config_reorders_them() {
    // s0 = a (gets the running apps), s1 = b; x dragged to the front of s0.
    let mut dock = dock_sections(&[(&["a"], true), (&["b"], false)], &["x"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
    let (ax, ay) = icon_center(&dock, 0);
    assert!(drag_and_drop(&mut dock, 1, ax - 4.0, ay).is_none());
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\x.exe", r"c:\a.exe", r"c:\b.exe"]);
    // Settings moves s1 to the front: x stays with a, not with whatever is first now
    // (user, 2026-12-03).
    let mut sections = dock.sections.clone();
    sections.swap(0, 1);
    dock.replace_sections(sections);
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\b.exe", r"c:\x.exe", r"c:\a.exe"]);
    let x = dock.tiles.iter().position(|t| t.app_id == r"c:\x.exe");
    assert_eq!(dock.tiles[x.expect("x is there")].section, 1);
}

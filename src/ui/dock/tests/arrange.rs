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

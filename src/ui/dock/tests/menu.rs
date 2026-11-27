//! Right-click menu (2.6).

use super::*;

#[test]
fn menu_pin_slides_a_running_app_to_the_end_of_the_pins() {
    let mut dock = dock_with(&["a"], &["x", "y"]);
    let f = dock.menu_facts(2).unwrap();
    assert!(!f.pinned && f.windows.len() == 1 && f.can_launch);
    let saved = dock.pin(2).unwrap();
    assert_eq!(pin_names(&saved), ["a", "y"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\y.exe", r"c:\x.exe"]);
    // It moved one slot left — sliding, not jumping.
    assert!(dock.groups[1].shift.value() > 1.0);
    settle(&mut dock);
    assert!(dock.menu_facts(1).unwrap().pinned);
    assert!(dock.pin(1).is_none(), "already pinned");
}

#[test]
fn menu_unpin_keeps_running_apps_and_drops_closed_ones() {
    let mut dock = dock_with(&["a", "b"], &["b"]);
    assert_eq!(pin_names(&dock.unpin(1).unwrap()), ["a"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\b.exe"]);
    assert!(dock.groups[1].pin.is_none() && !dock.groups[1].leaving);
    assert_eq!(pin_names(&dock.unpin(0).unwrap()), Vec::<&str>::new());
    assert!(dock.groups[0].leaving, "not running: shrinks away");
    assert_eq!(dock.index_of(r"c:\a.exe"), None);
    assert_eq!(dock.index_of(r"c:\b.exe"), Some(1));
}

#[test]
fn menu_opens_above_the_icon() {
    let dock = dock_with(&["a", "b"], &[]);
    let f = dock.menu_facts(1).unwrap();
    let (x, y) = icon_center(&dock, 1);
    assert!((f.anchor.0 - x).abs() < 0.01);
    assert!(f.anchor.1 < y && f.anchor.1 > dock.bar_origin().1 - 1.0);
    assert!(f.windows.is_empty() && f.pinned);
}

// ---- Start button (3.1) ----

//! Start button (3.1).

use super::*;

#[test]
fn start_comes_first_and_owns_its_slot() {
    let mut dock = dock_with(&["a", "b"], &[]);
    dock.magnify.snap(0.0);
    dock.place();
    assert_eq!(dock.start.left, SIDE_PAD);
    assert_eq!(dock.shown[0].left, FIRST_APP_LEFT);
    // Bar = padding + Start + 2 icons.
    assert_eq!(
        dock.rest_width,
        SIDE_PAD * 2.0 + 3.0 * SLOT - SPACING + SEARCH_W + SPACING
    );
    // The Search pill sits between Start and the apps.
    let search = ox_of(&dock) + SIDE_PAD + SLOT + SEARCH_W / 2.0;
    assert!(dock.search_hit(search) && !dock.start_hit(search));
    assert_eq!(dock.hit_test(search), None);
    let ox = dock.bar_origin().0;
    let start_center = ox + SIDE_PAD + ICON / 2.0;
    assert!(dock.start_hit(start_center));
    assert_eq!(dock.hit_test(start_center), None);
    let first_icon = ox + FIRST_APP_LEFT + ICON / 2.0;
    assert!(!dock.start_hit(first_icon));
    assert_eq!(dock.hit_test(first_icon), Some(0));
}

#[test]
fn start_magnifies_like_an_icon() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let x = dock.bar_origin().0 + SIDE_PAD + ICON / 2.0;
    dock.pointer = x;
    dock.magnify.snap(1.0);
    dock.place();
    assert!((dock.start.size - ICON * 1.75).abs() < 0.01);
    assert!(dock.start_hit(x));
}

#[test]
fn start_pill_shows_while_start_is_open() {
    let mut dock = dock_with(&["a"], &[]);
    let mut t = tracker(&[]);
    t.start_open = true;
    assert_eq!(dock.update(&t), Change::Repaint);
    settle(&mut dock);
    assert_eq!(dock.start_pill.value(), PILL_FOCUSED_WIDTH);
    t.start_open = false;
    assert_eq!(dock.update(&t), Change::Repaint);
    settle(&mut dock);
    assert_eq!(dock.start_pill.value(), 0.0);
}

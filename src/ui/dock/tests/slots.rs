//! Empty sections' drop slots, shown only while dragging (4.4).

use super::*;

/// Index of the drop slot of `section`, if one is shown.
fn slot_index(dock: &Dock, section: usize) -> Option<usize> {
    let id = format!("slot:{section}");
    dock.tiles.iter().position(|t| t.app_id == id && !t.leaving)
}

/// Move a drag to `(x, y)` in small steps, animating as it goes.
fn drag_along(dock: &mut Dock, x: f32, y: f32) {
    let (x0, y0) = (dock.drag.as_ref().unwrap().x, dock.drag.as_ref().unwrap().y);
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        dock.drag_to(x0 + (x - x0) * t, y0 + (y - y0) * t);
        dock.tick(1.0 / 60.0);
    }
    settle_drag(dock);
}

/// Let the springs finish while the button is still held.
fn settle_drag(dock: &mut Dock) {
    for _ in 0..240 {
        dock.tick(1.0 / 60.0);
    }
}

#[test]
fn an_empty_section_shows_a_slot_only_while_dragging() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&[], false)], &[]);
    assert_eq!(slot_index(&dock, 1), None, "nothing at rest");
    let (x, y) = icon_center(&dock, 0);
    assert!(dock.begin_drag(0, x, y));
    dock.drag_to(x + 1.0, y);
    settle_drag(&mut dock);
    let slot = slot_index(&dock, 1).expect("the empty section opens up");
    assert_eq!(dock.tiles[slot].section, 1);
    assert_eq!(dock.tiles[slot].presence(), 1.0, "fully grown in");
    assert!(
        dock.dividers.iter().any(|&(at, w)| at == slot && w > 0.99),
        "with its divider"
    );
    // Dropped back home: the slot shrinks away and nothing is saved.
    assert!(dock.end_drag().is_none());
    settle(&mut dock);
    dock.update(&tracker(&[]));
    assert!(!ids(&dock).iter().any(|id| id.starts_with("slot:")));
    assert!(dock.dividers.is_empty(), "no stray divider at rest");
}

#[test]
fn a_pin_can_be_dropped_into_an_empty_section() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&[], false)], &[]);
    let (x, y) = icon_center(&dock, 0);
    assert!(dock.begin_drag(0, x, y));
    dock.drag_to(x + 1.0, y);
    settle_drag(&mut dock);
    let slot = slot_index(&dock, 1).unwrap();
    let (sx, sy) = icon_center(&dock, slot);
    drag_along(&mut dock, sx, sy);
    assert_eq!(slot_index(&dock, 1), None, "the slot became the gap");
    let saved = dock.end_drag().expect("moved");
    assert_eq!(pin_names(&saved[..1]), ["b"]);
    assert_eq!(pin_names(&saved[1..]), ["a"]);
}

/// The user's case: the only widget of "System" dragged out, then back in.
#[test]
fn the_section_a_tile_left_can_take_it_back() {
    let mut dock = dock_with(&[], &[]);
    dock.set_sections(vec![
        Section::apps(vec![pin("a"), pin("b")]),
        Section {
            name: "system".into(),
            running: false,
            collapsed: false,
            items: vec![Item::Widget(crate::config::WidgetItem {
                widget: "cpu".into(),
            })],
        },
    ]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    let (x, y) = icon_center(&dock, 2);
    assert!(dock.begin_drag(2, x, y));
    assert_eq!(slot_index(&dock, 1), None, "still in its section: no slot");
    // Over the apps: its own section is empty now, so it gets a slot.
    let (a, _) = icon_center(&dock, 0);
    drag_along(&mut dock, a + 10.0, y);
    let slot = slot_index(&dock, 1).expect("a way back");
    // ...and back into it.
    let (sx, sy) = icon_center(&dock, slot);
    drag_along(&mut dock, sx, sy);
    assert!(
        dock.end_drag().is_none(),
        "back where it was: nothing changed"
    );
    settle(&mut dock);
    assert_eq!(ids(&dock)[2], "widget:cpu");
    assert_eq!(dock.tiles[2].section, 1);
}

#[test]
fn a_running_app_can_go_into_an_empty_section_unpinned() {
    let mut dock = dock_sections(&[(&["a"], true), (&[], false)], &["x"]);
    let (x, y) = icon_center(&dock, 1);
    assert!(dock.begin_drag(1, x, y));
    dock.drag_to(x + 1.0, y);
    settle_drag(&mut dock);
    let slot = slot_index(&dock, 1).expect("running apps go anywhere too (4.4b)");
    let (sx, sy) = icon_center(&dock, slot);
    drag_along(&mut dock, sx, sy);
    assert!(dock.end_drag().is_none(), "nothing saved");
    settle(&mut dock);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe"]);
    assert_eq!(dock.tiles[1].section, 1);
    assert!(dock.sections[1].items.is_empty(), "still unpinned");
}

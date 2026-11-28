//! Sections (4.1).

use super::*;

#[test]
fn a_divider_sits_between_sections_with_room_on_both_sides() {
    let one = dock_sections(&[(&["a", "b", "c"], true)], &[]);
    let two = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
    assert!(one.dividers.is_empty());
    assert_eq!(two.dividers, [(2, 1.0)]);
    assert_eq!(two.rest_width, one.rest_width + DIVIDER);
    let gap = two.tiles[2].rest_left - (two.tiles[1].rest_left + ICON);
    assert_eq!(gap, SPACING + DIVIDER);
    // Empty sections take no room and get no divider.
    let empty = dock_sections(&[(&["a", "b", "c"], true), (&[], false)], &[]);
    assert!(empty.dividers.is_empty());
}

#[test]
fn running_apps_go_to_the_end_of_their_section() {
    let dock = dock_sections(&[(&["a"], false), (&["b"], true), (&["c"], false)], &["x"]);
    assert_eq!(
        ids(&dock),
        [r"c:\a.exe", r"c:\b.exe", r"c:\x.exe", r"c:\c.exe"]
    );
    assert_eq!(
        dock.dividers.iter().map(|d| d.0).collect::<Vec<_>>(),
        [1, 3]
    );
    // No section says so: the first one gets them.
    let dock = dock_sections(&[(&["a"], false), (&["b"], false)], &["x"]);
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\x.exe", r"c:\b.exe"]);
}

#[test]
fn a_divider_shrinks_away_with_its_sections_last_icon() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
    let width = dock.rest_width;
    dock.unpin(2); // c isn't running: it shrinks away, and its divider with it
    dock.tick(0.1);
    let (_, weight) = dock.dividers[0];
    assert!(weight > 0.0 && weight < 1.0, "{weight}");
    settle(&mut dock);
    assert!(dock.dividers.is_empty());
    assert!(dock.rest_width < width - SLOT - DIVIDER + 0.01);
}

#[test]
fn dragging_a_pin_across_a_divider_moves_it_to_that_section() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
    let (cx, cy) = icon_center(&dock, 2);
    // Onto c's left half: first in the second section.
    let saved = drag_and_drop(&mut dock, 0, cx - 4.0, cy).expect("moved");
    assert_eq!(pin_names(&saved[..1]), ["b"]);
    assert_eq!(pin_names(&saved[1..]), ["a", "c"]);
    assert_eq!(dock.tiles[1].section, 1);
    assert_eq!(dock.dividers.iter().map(|d| d.0).collect::<Vec<_>>(), [1]);
}

#[test]
fn a_running_app_dropped_into_another_section_stays_unpinned() {
    let mut dock = dock_sections(&[(&["a"], true), (&["c"], false)], &["x"]);
    assert_eq!(ids(&dock)[1], r"c:\x.exe");
    let (cx, cy) = icon_center(&dock, 2);
    assert!(
        drag_and_drop(&mut dock, 1, cx + 10.0, cy).is_none(),
        "nothing saved"
    );
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\c.exe", r"c:\x.exe"]);
    assert_eq!(dock.tiles[2].section, 1, "in the other section now (4.4b)");
    assert!(dock.tiles[2].pin.is_none());
    assert!(
        dock.sections[1].items.len() == 1,
        "still only c is saved there"
    );
}

#[test]
fn the_section_under_a_drag_doesnt_flip_flop_at_the_divider() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&["c", "d"], false)], &[]);
    let (x0, y0) = icon_center(&dock, 1);
    dock.begin_drag(1, x0, y0);
    let mut sections = vec![];
    let mut x = x0;
    while x < x0 + 3.0 * SLOT {
        dock.drag_to(x, y0);
        dock.tick(1.0 / 60.0);
        if let Some(Slot::Pin { section, .. }) = dock.drag.as_ref().map(|d| d.slot)
            && sections.last() != Some(&section)
        {
            sections.push(section);
        }
        x += 1.0;
    }
    assert_eq!(sections, [0, 1]);
}

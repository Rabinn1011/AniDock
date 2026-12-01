//! The left island (6.7b): a section of its own at the screen's left edge.

use super::*;

/// Window coordinates of the left island's first slot (at rest, unmagnified).
fn left_spot(dock: &Dock) -> (f32, f32) {
    let y = dock.bar_origin().1 + ICON_TOP + ICON / 2.0;
    (EDGE_MARGIN + SIDE_PAD + ICON / 2.0, y)
}

fn left_slot(dock: &Dock) -> Option<usize> {
    let id = format!("slot:{}", dock.left_section());
    dock.tiles.iter().position(|t| t.app_id == id && !t.leaving)
}

fn at(dock: &Dock, id: &str) -> usize {
    dock.index_of(id).unwrap()
}

#[test]
fn empty_it_takes_no_room_and_isnt_saved() {
    let dock = dock_with(&["a", "b"], &[]);
    assert!(dock.left_bar_rect().is_none(), "nothing drawn");
    assert!(dock.left_hot_rect().is_none(), "no clicks taken");
    assert_eq!(left_slot(&dock), None);
    assert!(
        !dock.to_save().iter().any(|s| s.left),
        "an empty island isn't saved"
    );
    let centred = ((1000.0 - dock.rest_width) / 2.0).round();
    assert_eq!(ox_of(&dock), centred, "the dock is where it always was");
}

#[test]
fn dragging_shows_a_slot_at_the_left_edge() {
    let mut dock = dock_with(&["a", "b"], &[]);
    let (x, y) = icon_center(&dock, 0);
    assert!(dock.begin_drag(0, x, y));
    for _ in 0..60 {
        dock.tick(1.0 / 60.0);
    }
    let slot = left_slot(&dock).expect("a place to drop at the left");
    let (sx, _, _) = dock.slot_center(&dock.tiles[slot].app_id).unwrap();
    assert!(
        (sx - left_spot(&dock).0).abs() < 0.5,
        "at the screen's left edge: {sx}"
    );
    let bar = dock.left_bar_rect().expect("its little bar shows");
    assert_eq!(bar.left, EDGE_MARGIN);
    assert!(
        dock.dividers.iter().all(|&(i, _)| i != slot),
        "no divider: it's apart"
    );
    // Let go in the dock: the slot shrinks away, nothing saved.
    assert!(dock.end_drag().is_none());
    settle(&mut dock);
    dock.update(&tracker(&[]));
    assert!(dock.left_bar_rect().is_none(), "gone again");
}

#[test]
fn a_pin_dropped_there_is_saved_there() {
    let mut dock = dock_with(&["a", "b", "c"], &[]);
    let ox = ox_of(&dock);
    let (lx, ly) = left_spot(&dock);
    let saved = drag_and_drop(&mut dock, 1, lx, ly).expect("pins changed");
    dock.set_pointer(None); // (measured at rest, unmagnified)
    let left = saved.last().unwrap();
    assert!(left.left);
    assert_eq!(pin_names(std::slice::from_ref(left)), ["b"]);
    assert_eq!(pin_names(&saved[..1]), ["a", "c"]);
    settle(&mut dock);
    // Drawn at the left edge; the dock stays centred (it's narrower now: one icon less).
    let (bx, _) = icon_center(&dock, at(&dock, r"c:\b.exe"));
    assert!((bx - lx).abs() < 0.5, "b at the left edge: {bx}");
    assert!(ox_of(&dock) > ox, "the dock re-centred on its own width");
    assert!(dock.drag_icon.is_none(), "landed");
    // And back into the dock.
    let (ax, ay) = icon_center(&dock, at(&dock, r"c:\a.exe"));
    let b = at(&dock, r"c:\b.exe");
    // (One slot right of a: the gap opening in the dock re-centres it, moving a by half a slot.)
    let saved = drag_and_drop(&mut dock, b, ax + SLOT, ay).unwrap();
    assert_eq!(pin_names(&saved), ["a", "b", "c"]);
    assert!(!saved.iter().any(|s| s.left), "empty again: not saved");
}

#[test]
fn a_running_app_sits_there_unpinned_until_pinned() {
    let mut dock = dock_with(&["a"], &["x"]);
    let (lx, ly) = left_spot(&dock);
    let x = at(&dock, r"c:\x.exe");
    assert!(
        drag_and_drop(&mut dock, x, lx, ly).is_none(),
        "dragging never pins"
    );
    settle(&mut dock);
    let x = at(&dock, r"c:\x.exe");
    assert_eq!(dock.tiles[x].section, dock.left_section());
    // Windows come and go: it stays there while it's open.
    dock.update(&tracker(&["x", "y"]));
    let x = at(&dock, r"c:\x.exe");
    assert_eq!(dock.tiles[x].section, dock.left_section());
    // Right-click → Pin to dock: pinned where it is.
    let saved = dock.pin(x).expect("pinned");
    let left = saved.last().unwrap();
    assert!(left.left);
    assert_eq!(pin_names(std::slice::from_ref(left)), ["x"]);
}

#[test]
fn widgets_go_there_too() {
    let mut dock = dock_with(&["a"], &[]);
    dock.set_sections(vec![
        Section::apps(vec![pin("a")]),
        Section {
            name: "Left".into(),
            left: true,
            items: vec![Item::Widget(crate::config::WidgetItem::new("cpu"))],
            ..Default::default()
        },
    ]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    let w = at(&dock, "widget:cpu");
    assert_eq!(dock.tiles[w].section, dock.left_section());
    let bar = dock.left_bar_rect().unwrap();
    let width = dock.tiles[w].width();
    assert!(
        (bar.right - bar.left - (2.0 * SIDE_PAD + width)).abs() < 0.01,
        "the bar fits the widget"
    );
}

#[test]
fn a_left_section_in_the_config_goes_last() {
    let mut dock = dock_with(&[], &[]);
    let mut island = Section::left_island();
    island.items.push(Item::App(pin("l")));
    dock.set_sections(vec![island, Section::apps(vec![pin("a")])]);
    assert_eq!(dock.sections.len(), 2);
    assert!(dock.sections[1].left && !dock.sections[0].left);
    dock.update(&tracker(&[]));
    assert_eq!(ids(&dock), [r"c:\a.exe", r"c:\l.exe"]);
}

#[test]
fn it_cant_be_moved_split_or_deleted() {
    let mut dock = dock_with(&[], &[]);
    let mut island = Section::left_island();
    island.items = vec![Item::App(pin("l")), Item::App(pin("m"))];
    dock.set_sections(vec![Section::apps(vec![pin("a")]), island]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    let l = at(&dock, r"c:\l.exe");
    assert!(dock.move_section(l, true).is_none());
    assert!(!dock.can_split(l));
    assert!(dock.delete_section(l).is_none());
    // Nor does the dock's last section swap with it.
    let a = at(&dock, r"c:\a.exe");
    assert!(dock.move_section(a, false).is_none());
    let facts = dock.menu_facts(l).unwrap();
    assert!(facts.left);
    assert_eq!(facts.sections, 1, "the dock's own sections");
}

#[test]
fn without_room_it_folds_and_the_dock_stays_put() {
    let mut dock = dock_with(&[], &[]);
    let mut island = Section::left_island();
    island.items = (0..12).map(|i| Item::App(pin(&format!("l{i}")))).collect();
    dock.set_sections(vec![Section::apps(vec![pin("a"), pin("b")]), island]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    // 12 icons need 24 + 12 × 38 = 480 px; left of a centred dock in 1000 px there are ~350.
    let folder = format!("folder:{}", dock.left_section());
    assert!(dock.index_of(&folder).is_some(), "folded into its folder");
    let centred = ((1000.0 - dock.rest_width) / 2.0).round();
    assert_eq!(ox_of(&dock), centred, "the dock didn't move for it");
    // Fewer icons: it opens again.
    let mut island = Section::left_island();
    island.items = vec![Item::App(pin("l0"))];
    dock.replace_sections(vec![Section::apps(vec![pin("a"), pin("b")]), island]);
    settle(&mut dock);
    assert!(dock.index_of(&folder).is_none(), "open again");
}

#[test]
fn the_dock_leaves_room_for_the_islands_folder() {
    let mut dock = dock_with(&[], &[]);
    let mut island = Section::left_island();
    island.items = vec![Item::App(pin("l"))];
    let many: Vec<Pin> = (0..30).map(|i| pin(&format!("p{i}"))).collect();
    dock.set_sections(vec![Section::apps(many), island]);
    dock.set_island_left(Some(900.0));
    dock.update(&tracker(&[]));
    settle(&mut dock);
    // The dock is slid against the status island and can't go past the left island's folder.
    let min = EDGE_MARGIN + 2.0 * SIDE_PAD + ICON + ISLAND_GAP;
    assert!(ox_of(&dock) >= min - 0.5, "{} < {min}", ox_of(&dock));
}

#[test]
fn its_icons_magnify_rightwards() {
    let mut dock = dock_with(&[], &[]);
    let mut island = Section::left_island();
    island.items = vec![Item::App(pin("l")), Item::App(pin("m"))];
    dock.set_sections(vec![Section::apps(vec![pin("a")]), island]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    let l = at(&dock, r"c:\l.exe");
    let (lx, _) = icon_center(&dock, l);
    dock.set_pointer(Some(lx));
    settle(&mut dock);
    assert!(
        dock.shown[l].size > ICON * 1.7,
        "grown: {}",
        dock.shown[l].size
    );
    let bar = dock.left_bar_rect().unwrap();
    assert_eq!(bar.left, EDGE_MARGIN, "the screen edge side stays put");
    assert!(dock.left_spread > 0.0);
    // Pinned at the screen edge, it grows rightwards: still under the mouse, if not centred.
    assert_eq!(
        dock.hit_test(lx),
        Some(l),
        "the icon under the mouse stays under it"
    );
}

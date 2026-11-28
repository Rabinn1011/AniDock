//! Editing sections from the menu (4.4c): add widget, new / rename / move / delete section.

use super::*;

fn cpu() -> Item {
    Item::Widget(WidgetItem::new("cpu"))
}

fn names(sections: &[Section]) -> Vec<&str> {
    sections.iter().map(|s| s.name.as_str()).collect()
}

fn at(dock: &Dock, id: &str) -> usize {
    dock.index_of(id).unwrap_or_else(|| panic!("no tile {id}"))
}

#[test]
fn a_widget_is_added_right_after_the_clicked_tile() {
    let mut dock = dock_sections(&[(&["a", "b"], true)], &["x"]);
    let saved = dock.add_widget(0, "cpu").expect("added");
    assert_eq!(
        saved[0].items,
        [Item::App(pin("a")), cpu(), Item::App(pin("b"))]
    );
    assert_eq!(
        ids(&dock),
        [r"c:\a.exe", "widget:cpu", r"c:\b.exe", r"c:\x.exe"]
    );
    // On a running app (not saved itself): after the section's pins and widgets.
    let x = at(&dock, r"c:\x.exe");
    let saved = dock.add_widget(x, "cpu").expect("added");
    assert_eq!(saved[0].items.last(), Some(&cpu()));
}

#[test]
fn adding_a_widget_to_a_collapsed_section_opens_it() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b"], false)], &[]);
    let b = at(&dock, r"c:\b.exe");
    dock.toggle_section(b);
    settle(&mut dock);
    let folder = at(&dock, "folder:1");
    let saved = dock.add_widget(folder, "cpu").expect("added");
    assert!(!saved[1].collapsed);
    assert_eq!(saved[1].items, [Item::App(pin("b")), cpu()]);
}

#[test]
fn a_tile_moves_into_a_new_section_after_its_own() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
    let saved = dock.move_to_new_section(1, "New").expect("moved");
    assert_eq!(names(&saved), ["s0", "New", "s1"]);
    assert_eq!(pin_names(&saved[..1]), ["a"]);
    assert_eq!(pin_names(&saved[1..2]), ["b"]);
    assert_eq!(pin_names(&saved[2..]), ["c"]);
    assert!(!saved[1].running);
    settle(&mut dock);
    assert_eq!(
        dock.dividers.iter().map(|d| d.0).collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn a_running_app_moved_into_a_new_section_stays_there_unpinned() {
    let mut dock = dock_sections(&[(&["a"], true)], &["x"]);
    let x = at(&dock, r"c:\x.exe");
    let saved = dock.move_to_new_section(x, "Mine").expect("moved");
    assert!(saved[1].items.is_empty(), "running apps aren't saved");
    // Window events rebuild the dock: it keeps its spot while it's open.
    dock.update(&tracker(&["x"]));
    let x = at(&dock, r"c:\x.exe");
    assert_eq!(dock.tiles[x].section, 1);
    assert!(dock.tiles[x].pin.is_none());
}

#[test]
fn a_lone_tile_or_a_folder_cant_start_a_new_section() {
    let mut dock = dock_sections(&[(&["a", "b"], true), (&["c"], false)], &[]);
    let c = at(&dock, r"c:\c.exe");
    assert!(!dock.can_split(c));
    assert!(dock.move_to_new_section(c, "No").is_none());
    assert!(dock.can_split(0));
    dock.toggle_section(0);
    settle(&mut dock);
    assert!(!dock.can_split(at(&dock, "folder:0")));
}

#[test]
fn a_section_is_renamed() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b"], false)], &[]);
    let saved = dock.rename_section(1, "Dev").expect("renamed");
    assert_eq!(names(&saved), ["s0", "Dev"]);
}

#[test]
fn sections_swap_places_with_their_neighbour() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b", "c"], false)], &["x"]);
    let b = at(&dock, r"c:\b.exe");
    assert!(dock.move_section(b, false).is_none(), "already last");
    let saved = dock.move_section(b, true).expect("moved");
    assert_eq!(names(&saved), ["s1", "s0"]);
    // The running apps' section moved too: they're still after a.
    assert!(saved[1].running);
    assert_eq!(
        ids(&dock),
        [r"c:\b.exe", r"c:\c.exe", r"c:\a.exe", r"c:\x.exe"]
    );
    assert!(dock.move_section(0, true).is_none(), "already first");
}

#[test]
fn a_moved_collapsed_section_keeps_its_folder() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b"], false)], &[]);
    dock.toggle_section(at(&dock, r"c:\b.exe"));
    settle(&mut dock);
    let saved = dock
        .move_section(at(&dock, "folder:1"), true)
        .expect("moved");
    assert!(saved[0].collapsed);
    assert_eq!(ids(&dock)[0], "folder:0");
    assert!(
        dock.tiles[0].presence() > 0.99,
        "same folder tile, not a new one"
    );
}

#[test]
fn a_deleted_sections_items_join_its_left_neighbour() {
    let mut dock = dock_sections(&[(&["a"], false), (&["b"], true), (&["c"], false)], &["x"]);
    dock.add_widget(at(&dock, r"c:\b.exe"), "cpu");
    let saved = dock
        .delete_section(at(&dock, r"c:\b.exe"))
        .expect("deleted");
    assert_eq!(names(&saved), ["s0", "s2"]);
    assert_eq!(
        saved[0].items,
        [Item::App(pin("a")), Item::App(pin("b")), cpu()]
    );
    assert!(saved[0].running, "the running apps moved along");
    settle(&mut dock);
    assert_eq!(dock.dividers.len(), 1);
    assert_eq!(dock.tiles[at(&dock, r"c:\x.exe")].section, 0);
}

#[test]
fn the_first_section_joins_the_one_on_its_right_and_the_last_stays() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b"], false)], &[]);
    let saved = dock.delete_section(0).expect("deleted");
    assert_eq!(names(&saved), ["s1"]);
    assert_eq!(pin_names(&saved), ["a", "b"]);
    assert!(saved[0].running);
    assert!(
        dock.delete_section(0).is_none(),
        "the dock always has a section"
    );
}

#[test]
fn show_graph_widens_the_widget_and_is_saved() {
    let mut dock = dock_sections(&[(&["a"], true)], &[]);
    dock.add_widget(0, "cpu");
    let cpu = at(&dock, "widget:cpu");
    let narrow = dock.tiles[cpu].width();
    assert_eq!(
        dock.menu_facts(cpu).unwrap().graph,
        Some(false),
        "new: no graph"
    );
    let saved = dock.toggle_graph(cpu).expect("toggled");
    assert_eq!(
        saved[0].items[1],
        Item::Widget(WidgetItem {
            graph: true,
            ..WidgetItem::new("cpu")
        })
    );
    assert!(dock.tiles[at(&dock, "widget:cpu")].width() > narrow);
    // Saved as `graph = true`; off is simply left out.
    let text = toml::to_string(&saved[0]).unwrap();
    assert!(text.contains("graph = true"), "{text}");
    let saved = dock
        .toggle_graph(at(&dock, "widget:cpu"))
        .expect("toggled back");
    assert!(!toml::to_string(&saved[0]).unwrap().contains("graph"));
    // Pins have no graph to toggle.
    assert!(dock.toggle_graph(0).is_none());
}

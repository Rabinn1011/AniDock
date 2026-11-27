//! Collapsed sections (4.3).

use super::*;

/// Apps (a, b; gets the running apps) | Dev (c, d), settled, with `running` open.
fn two_sections(running: &[&str]) -> Dock {
    dock_sections(&[(&["a", "b"], true), (&["c", "d"], false)], running)
}

fn index(dock: &Dock, id: &str) -> usize {
    dock.index_of(id)
        .unwrap_or_else(|| panic!("{id} not in {:?}", ids(dock)))
}

#[test]
fn collapsing_folds_a_section_into_one_tile_and_clicking_opens_it() {
    let mut dock = two_sections(&[]);
    let open_width = dock.rest_width;
    let saved = dock.toggle_section(2).expect("c's section collapses");
    assert!(saved[1].collapsed && !saved[0].collapsed);
    settle(&mut dock);
    assert_eq!(
        ids(&dock),
        [
            r"c:\a.exe",
            r"c:\b.exe",
            "folder:1",
            r"c:\c.exe",
            r"c:\d.exe"
        ]
    );
    // c and d shrank away behind the folder: one icon's room instead of two.
    assert!(dock.tiles[3].folded && dock.tiles[4].folded);
    assert_eq!(dock.tiles[3].presence(), 0.0);
    assert_eq!(dock.rest_width, open_width - SLOT);
    assert_eq!(
        dock.dividers,
        [(2, 1.0)],
        "the divider stays, before the folder"
    );
    // Folded icons can't be hit; the folder can.
    let (x, _) = icon_center(&dock, 2);
    assert_eq!(dock.hit_test(x), Some(2));
    assert!(dock.expand(0).is_none(), "an app isn't a folder");

    let saved = dock.expand(2).expect("the folder opens");
    assert!(!saved[1].collapsed);
    settle(&mut dock);
    // The folder shrank away; like a closed app's icon, the next update drops it.
    dock.update(&tracker(&[]));
    assert_eq!(
        ids(&dock),
        [r"c:\a.exe", r"c:\b.exe", r"c:\c.exe", r"c:\d.exe"]
    );
    assert_eq!(dock.rest_width, open_width);
}

#[test]
fn the_folder_shows_its_apps_running_and_wanting_attention() {
    let mut dock = two_sections(&["c"]); // c is pinned in Dev and running
    dock.toggle_section(2);
    settle(&mut dock);
    let folder = index(&dock, "folder:1");
    assert_eq!(dock.tiles[folder].pill_width.value(), PILL_RUNNING_WIDTH);
    assert_eq!(
        dock.tiles[folder + 1].pill_width.value(),
        0.0,
        "c's own pill is folded"
    );
    // c flashes: the folder pulses and stays lit, still collapsed.
    let c = dock.tiles[folder + 1].windows[0];
    assert!(dock.flash(c));
    assert!(dock.tiles[folder].pulse.is_some());
    settle(&mut dock);
    assert!(dock.tiles[folder].glow() > 0.0);
    assert!(dock.sections[1].collapsed);
}

#[test]
fn running_apps_in_a_collapsed_section_fold_into_it() {
    let mut dock = two_sections(&[]);
    dock.toggle_section(0); // Apps: gets the running apps
    dock.update(&tracker(&["x"]));
    settle(&mut dock);
    let x = index(&dock, r"c:\x.exe");
    assert!(dock.tiles[x].folded);
    let folder = index(&dock, "folder:0");
    assert_eq!(dock.tiles[folder].pill_width.value(), PILL_RUNNING_WIDTH);
}

#[test]
fn a_folder_shows_up_to_four_of_its_tiles() {
    let mut dock = dock_sections(&[(&["a"], true), (&["b", "c", "d", "e", "f"], false)], &[]);
    let b = index(&dock, r"c:\b.exe");
    dock.toggle_section(b);
    settle(&mut dock);
    dock.fill_folders();
    let folder = index(&dock, "folder:1");
    assert_eq!(dock.tiles[folder].folder.as_ref().unwrap().minis.len(), 4);
}

#[test]
fn section_names_show_over_folders_and_dividers() {
    let mut dock = two_sections(&[]);
    // The divider before c: both sides' names.
    let x = dock.bar_origin().0 + dock.divider_x(2).unwrap();
    assert_eq!(dock.hover_key(x).as_deref(), Some("divider:1"));
    assert_eq!(dock.preview_facts("divider:1").unwrap().name, "s0  |  s1");
    // A collapsed section's folder: its name.
    dock.toggle_section(2);
    settle(&mut dock);
    let (x, _) = icon_center(&dock, 2);
    assert_eq!(dock.hover_key(x).as_deref(), Some("folder:1"));
    let label = dock.preview_facts("folder:1").unwrap();
    assert_eq!(label.name, "s1");
    assert!(label.windows.is_empty(), "just the name label");
}

#[test]
fn every_tile_offers_to_collapse_its_section() {
    let mut dock = two_sections(&[]);
    let menu = dock.menu_facts(2).unwrap();
    assert!(menu.app && !menu.collapsed);
    assert_eq!(menu.section, "s1");
    dock.toggle_section(2);
    settle(&mut dock);
    let menu = dock.menu_facts(2).unwrap(); // the folder
    assert!(!menu.app && menu.collapsed, "Expand s1");
    assert!(!dock.begin_drag(2, 0.0, 0.0), "folders don't drag");
}

#[test]
fn a_pin_dropped_on_a_folder_goes_into_its_section() {
    let mut dock = two_sections(&[]);
    dock.toggle_section(2);
    settle(&mut dock);
    let (fx, fy) = icon_center(&dock, 2);
    let saved = drag_and_drop(&mut dock, 0, fx, fy).expect("moved");
    assert_eq!(pin_names(&saved[..1]), ["b"]);
    assert_eq!(pin_names(&saved[1..]), ["c", "d", "a"]);
    settle(&mut dock);
    assert!(dock.tiles[index(&dock, r"c:\a.exe")].folded);
}

#[test]
fn folded_widgets_rest() {
    let mut dock = dock_with(&[], &[]);
    dock.set_sections(vec![
        Section::apps(vec![pin("a")]),
        Section {
            name: "system".into(),
            collapsed: true,
            items: vec![Item::Widget(crate::config::WidgetItem {
                widget: "cpu".into(),
            })],
            ..Default::default()
        },
    ]);
    dock.update(&tracker(&[]));
    settle(&mut dock);
    let (_, next) = dock.update_widgets(std::time::Instant::now());
    assert_eq!(next, None, "nobody sees it: no updates, no timer");
}

#[test]
fn the_divider_after_a_folder_sits_mid_gap() {
    let mut dock = dock_sections(
        &[(&["a"], true), (&["b", "c"], false), (&["d"], false)],
        &[],
    );
    let b = index(&dock, r"c:\b.exe");
    dock.toggle_section(b);
    settle(&mut dock);
    // Folder, then b and c folded (no room), then the divider, then d.
    let folder = index(&dock, "folder:1");
    let d = index(&dock, r"c:\d.exe");
    let (f, n) = (dock.shown[folder], dock.shown[d]);
    let mid = (f.left + f.size + n.left) / 2.0;
    assert_eq!(dock.divider_x(d), Some(mid));
}

#[test]
fn divider_names_show_while_magnified_too() {
    let mut dock = two_sections(&[]);
    dock.toggle_section(2);
    settle(&mut dock);
    // Mouse over the dock (magnifying), then onto the divider as it's drawn now.
    let folder = index(&dock, "folder:1");
    let (fx, _) = icon_center(&dock, folder);
    dock.set_pointer(Some(fx));
    settle(&mut dock);
    let x = dock.bar_origin().0 + dock.divider_x(folder).unwrap();
    dock.set_pointer(Some(x));
    dock.tick(1.0 / 60.0);
    let x = dock.bar_origin().0 + dock.divider_x(folder).unwrap();
    assert_eq!(dock.hover_key(x).as_deref(), Some("divider:1"));
    assert!(dock.preview_facts("divider:1").is_some());
}

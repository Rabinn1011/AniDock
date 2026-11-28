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
            items: vec![Item::Widget(crate::config::WidgetItem::new("cpu"))],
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

/// Three sections of three apps; open, the bar is 540 px wide.
fn three_sections() -> Dock {
    dock_sections(
        &[
            (&["a", "b", "c"], true),
            (&["d", "e", "f"], false),
            (&["g", "h", "i"], false),
        ],
        &[],
    )
}

/// The island's left edge that leaves the dock `room` px (from the screen's edge margin).
fn island_for(room: f32) -> Option<f32> {
    Some(room + EDGE_MARGIN + ISLAND_GAP)
}

#[test]
fn no_room_folds_the_last_section_and_room_opens_it_again() {
    let mut dock = three_sections();
    assert_eq!(dock.rest_width, 540.0);
    dock.set_island_left(island_for(500.0));
    settle(&mut dock);
    assert!(ids(&dock).contains(&"folder:2"), "{:?}", ids(&dock));
    assert_eq!(dock.auto_folded, [2]);
    assert!(
        dock.sections.iter().all(|s| !s.collapsed),
        "not saved as collapsed"
    );
    let (ox, _) = dock.bar_origin();
    assert!(ox >= EDGE_MARGIN && ox + dock.rest_width <= 500.0 + EDGE_MARGIN + 0.01);
    // Room again (e.g. a widget removed, or a narrower island): it opens by itself.
    dock.set_island_left(island_for(900.0));
    settle(&mut dock);
    dock.update(&tracker(&[])); // the shrunk-away folder is dropped (as in the test above)
    assert!(dock.auto_folded.is_empty());
    assert!(!ids(&dock).contains(&"folder:2"));
    assert_eq!(dock.rest_width, 540.0);
}

#[test]
fn folding_takes_as_few_sections_as_it_needs() {
    let mut dock = three_sections();
    // Folding one saves 76 px, both 152: 400 px needs both.
    dock.set_island_left(island_for(400.0));
    settle(&mut dock);
    assert_eq!(dock.auto_folded, [2, 1]);
}

#[test]
fn clicking_a_folder_folded_for_room_opens_it_and_folds_another() {
    let mut dock = three_sections();
    dock.set_island_left(island_for(500.0));
    settle(&mut dock);
    let saved = dock.expand(index(&dock, "folder:2")).expect("a folder");
    assert!(
        saved.iter().all(|s| !s.collapsed),
        "nothing collapsed in the config"
    );
    settle(&mut dock);
    dock.update(&tracker(&[]));
    assert_eq!(dock.auto_folded, [1], "the one before it folds instead");
    assert!(ids(&dock).contains(&"folder:1") && !ids(&dock).contains(&"folder:2"));
    // Once everything fits open, the click is forgotten.
    dock.set_island_left(island_for(900.0));
    settle(&mut dock);
    assert_eq!(dock.opened, None);
}

#[test]
fn a_users_collapsed_section_is_left_alone() {
    let mut dock = three_sections();
    dock.toggle_section(index(&dock, r"c:\g.exe"))
        .expect("collapses");
    settle(&mut dock);
    // Collapsed by hand, the dock is 464 px: fits in 500 without folding anything else.
    dock.set_island_left(island_for(500.0));
    settle(&mut dock);
    assert!(dock.auto_folded.is_empty());
    assert!(dock.sections[2].collapsed);
}

#[test]
fn a_folder_with_no_room_to_open_stays_shut() {
    let mut dock = three_sections();
    // 370 px: everything folded needs 312, but section 2 open (others folded) needs 388.
    dock.set_island_left(island_for(370.0));
    settle(&mut dock);
    dock.update(&tracker(&[]));
    assert_eq!(dock.auto_folded, [2, 1, 0]);
    let folder = index(&dock, "folder:2");
    assert!(dock.expand(folder).is_none(), "no room: nothing happens");
    assert_eq!(dock.opened, None);
    let label = dock.section_label("folder:2").expect("a label").name;
    assert!(label.ends_with("no room to open"), "{label}");
    let facts = dock.menu_facts(folder).expect("facts");
    assert!(facts.collapsed && !facts.can_expand);
}

#[test]
fn add_widget_is_greyed_out_when_it_would_not_fit() {
    let mut dock = three_sections();
    dock.set_island_left(island_for(500.0));
    settle(&mut dock);
    // In section 0, the others folded: 438 px with a 36 px widget, 576 with a 174 px one.
    assert!(dock.fits_widget(0, 36.0));
    assert!(!dock.fits_widget(0, 174.0));
    let facts = dock.menu_facts(index(&dock, r"c:\a.exe")).expect("facts");
    let fits = |name: &str| {
        let i = crate::widgets::KNOWN
            .iter()
            .position(|(n, _)| *n == name)
            .unwrap();
        facts.widget_fits[i]
    };
    assert!(fits("cpu") && fits("mic"));
    assert!(!fits("media"), "now playing is ~174 px wide");
    // No island known (or plenty of room): everything fits.
    dock.set_island_left(None);
    assert!(dock.fits_widget(0, 1000.0));
}

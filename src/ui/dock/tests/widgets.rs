//! Widgets in the dock (4.2).

use super::*;
use crate::config::WidgetItem;

fn widget(name: &str) -> Item {
    Item::Widget(WidgetItem {
        widget: name.into(),
    })
}

/// A settled dock: section "apps" with pins a, b (gets the running apps) and section "system"
/// with `system`'s items.
fn dock_with_system(system: Vec<Item>, running: &[&str]) -> Dock {
    let mut dock = dock_with(&[], &[]);
    dock.set_sections(vec![
        Section::apps(vec![pin("a"), pin("b")]),
        Section {
            name: "system".into(),
            running: false,
            collapsed: false,
            items: system,
        },
    ]);
    dock.update(&tracker(running));
    settle(&mut dock);
    dock
}

#[test]
fn a_widget_is_a_tile_in_its_section_with_its_own_width() {
    let dock = dock_with_system(vec![widget("cpu")], &["x"]);
    assert_eq!(
        ids(&dock),
        [r"c:\a.exe", r"c:\b.exe", r"c:\x.exe", "widget:cpu"]
    );
    let cpu = &dock.tiles[3];
    assert_eq!(cpu.section, 1);
    let width = cpu.width();
    assert!(width > ICON, "wider than an icon: {width}");
    // The bar makes room for it: three icons, a divider, and the widget.
    let icons_only = dock_with_system(vec![], &["x"]);
    assert_eq!(
        dock.rest_width,
        icons_only.rest_width + width + SPACING + DIVIDER
    );
}

#[test]
fn widgets_keep_their_size_while_icons_magnify() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    let w = dock.tiles[2].width();
    // Pointer right on the widget: it doesn't grow (icons nearby still do).
    let (x, _) = icon_center(&dock, 2);
    dock.set_pointer(Some(x));
    settle(&mut dock);
    assert_eq!(dock.shown[2].size, w);
    assert!(dock.shown[1].size > ICON, "the icon next to it grew");
    // ...and it lights up instead, like the Search pill.
    assert_eq!(dock.hovered, Some(2));
    assert_eq!(dock.tiles[2].hover.value(), 1.0);
}

#[test]
fn widgets_survive_saving_the_sections() {
    let mut dock = dock_with_system(vec![widget("cpu"), widget("nope")], &[]);
    // Moving a pin rewrites every section from the tiles: the widgets must come back out,
    // the unknown one included (it's a "?" tile, not dropped).
    let (cx, cy) = icon_center(&dock, 2);
    let saved = drag_and_drop(&mut dock, 0, cx - 4.0, cy).expect("moved");
    assert_eq!(pin_names(&saved[..1]), ["b"]);
    assert_eq!(
        saved[1].items,
        [Item::App(pin("a")), widget("cpu"), widget("nope")]
    );
}

#[test]
fn a_pin_can_be_dropped_after_a_widget() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    let (cx, cy) = icon_center(&dock, 2);
    let w = dock.tiles[2].width();
    let saved = drag_and_drop(&mut dock, 0, cx + w / 2.0 + 10.0, cy).expect("moved");
    assert_eq!(saved[1].items, [widget("cpu"), Item::App(pin("a"))]);
}

#[test]
fn widgets_are_clicked_not_dragged_or_menued() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    let (x, y) = icon_center(&dock, 2);
    assert!(!dock.begin_drag(2, x, y), "moving widgets comes with 4.4");
    let menu = dock.menu_facts(2).expect("its section's menu");
    assert!(!menu.app, "no launch / pin / close items");
    assert!(dock.preview_facts("widget:cpu").is_none());
    assert!(!dock.launching(2), "no launch bounce");
    let Some(Action::Launch { target, .. }) = dock.click(2, false) else {
        panic!("the CPU widget opens Task Manager");
    };
    assert_eq!(target, "taskmgr.exe");
}

#[test]
fn two_of_the_same_widget_get_their_own_identity() {
    let dock = dock_with_system(vec![widget("cpu"), widget("cpu")], &[]);
    assert_eq!(&ids(&dock)[2..], ["widget:cpu", "widget:cpu#2"]);
}

#[test]
fn the_dock_reports_when_its_widgets_are_due() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    let now = std::time::Instant::now();
    let (_, next) = dock.update_widgets(now);
    assert_eq!(next, Some(now + std::time::Duration::from_secs(1)));
    let mut none = dock_with_system(vec![], &[]);
    assert_eq!(none.update_widgets(now).1, None, "no widgets, no timer");
}

//! Widgets in the dock (4.2).

use super::*;
use crate::config::WidgetItem;

fn widget(name: &str) -> Item {
    Item::Widget(WidgetItem::new(name))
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
            ..Default::default()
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
fn widgets_magnify_like_icons() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    let w = dock.tiles[2].width();
    // Pointer right on the widget: it grows like an icon (6.7c; until then it kept its size).
    let (x, _) = icon_center(&dock, 2);
    dock.set_pointer(Some(x));
    settle(&mut dock);
    assert!(
        dock.shown[2].size > w * 1.7,
        "grown: {} of {w}",
        dock.shown[2].size
    );
    assert!((dock.shown[2].mag - 1.75).abs() < 0.05);
    assert!(dock.shown[1].size > ICON, "the icon next to it grew");
    assert_eq!(dock.hit_test(x), Some(2), "still under the mouse");
    // The growing is the hover feedback: no highlight plate.
    assert_eq!(dock.hovered, None);
}

#[test]
fn the_region_holds_a_magnified_widget() {
    // Two wide widgets between icons: wherever the mouse is, the bar as drawn stays inside
    // the window region (which clips drawing), and so does the widgets' magnified top.
    let mut dock = dock_with_system(vec![widget("net"), widget("cpu"), widget("ram")], &["x"]);
    let (ox, _) = dock.bar_origin();
    let mut x = ox - 40.0;
    while x < ox + dock.rest_width + 40.0 {
        dock.set_pointer(Some(x));
        settle(&mut dock);
        let (hot, bar) = (dock.hot_rect(), dock.bar_rect());
        assert!(
            bar.left >= hot.left - 0.01 && bar.right <= hot.right + 0.01,
            "at {x}: bar {:?} outside region {:?}",
            (bar.left, bar.right),
            (hot.left, hot.right)
        );
        assert!(
            dock.widget_top() >= hot.top - 0.01,
            "widget top clipped at {x}"
        );
        x += 7.0;
    }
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
fn widgets_are_clicked_not_launched() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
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
fn a_wide_widgets_menu_opens_just_above_it() {
    // Found in 5.6: the menu sat a widget's *width* above the dock (a 172 px wide media widget's
    // menu floated far up), because the tile's top was worked out as for a square icon. Now
    // it opens just above the widget as drawn under the mouse: magnified like an icon (6.7c),
    // 4 px taller — a few px above where an icon's menu goes.
    let mut dock = dock_with_system(vec![widget("net")], &[]);
    dock.set_magnification(1.75);
    let (x, _) = icon_center(&dock, 0);
    dock.set_pointer(Some(x));
    settle(&mut dock);
    let icon = dock.menu_facts(0).expect("icon menu").anchor.1;
    let net = dock.menu_facts(2).expect("widget menu").anchor.1;
    assert!(
        dock.tiles[2].width() > 2.0 * ICON,
        "the test needs a wide widget"
    );
    assert!(
        net <= icon && icon - net <= 4.0 * 1.75 + 0.5,
        "icon menu at {icon}, widget menu at {net}"
    );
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
    // The CPU widget reads every 2 s (user, 5.4).
    assert_eq!(next, Some(now + std::time::Duration::from_secs(2)));
    let mut none = dock_with_system(vec![], &[]);
    assert_eq!(none.update_widgets(now).1, None, "no widgets, no timer");
}

#[test]
fn a_widget_can_be_dragged_into_another_section() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    // Drop it between the pins a and b.
    let (a, y) = icon_center(&dock, 0);
    let saved = drag_and_drop(&mut dock, 2, a + 10.0, y).expect("moved");
    assert_eq!(
        saved[0].items,
        [Item::App(pin("a")), widget("cpu"), Item::App(pin("b"))]
    );
    assert!(saved[1].items.is_empty());
    assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Land);
}

#[test]
fn widgets_reorder_among_themselves() {
    let mut dock = dock_with_system(vec![widget("cpu"), widget("nope")], &[]);
    let (x, y) = icon_center(&dock, 3);
    let w = dock.tiles[3].width();
    let saved = drag_and_drop(&mut dock, 2, x + w / 2.0 + 10.0, y).expect("moved");
    assert_eq!(saved[1].items, [widget("nope"), widget("cpu")]);
}

#[test]
fn dragging_a_widget_off_removes_it_in_a_poof() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    dock.widget_fonts = crate::widgets::Fonts::new().ok();
    let (x, _) = icon_center(&dock, 2);
    let above = dock.bar_origin().1 - DETACH - 10.0;
    let saved = drag_and_drop(&mut dock, 2, x, above).expect("removed");
    assert!(saved[1].items.is_empty());
    assert_eq!(dock.drag_icon.as_ref().unwrap().phase, Phase::Poof);
    // The drag window keeps drawing the widget while it vanishes in the dust.
    dock.tick(1.0 / 60.0);
    assert!(
        dock.ghost_view()
            .is_some_and(|v| v.widget.is_some() && v.size > 0.0)
    );
    settle(&mut dock);
    assert!(dock.drag_icon.is_none());
    dock.update(&tracker(&[]));
    assert!(!ids(&dock).iter().any(|id| id.starts_with("widget:")));
}

#[test]
fn remove_widget_from_the_menu_takes_only_that_widget() {
    // User, after 8.4: dragging it off was the only way. The menu says it's a widget; an
    // app's menu doesn't offer it, and removing an app tile does nothing.
    let mut dock = dock_with_system(vec![widget("cpu"), widget("ram")], &[]);
    assert!(dock.menu_facts(2).expect("cpu").widget);
    assert!(!dock.menu_facts(0).expect("pin a").widget);
    assert!(dock.remove_widget(0).is_none(), "not a widget");
    let saved = dock.remove_widget(2).expect("removed");
    assert_eq!(saved[1].items, [widget("ram")]);
    assert_eq!(saved[0].items, [Item::App(pin("a")), Item::App(pin("b"))]);
    // It shrinks away like a closed app, then it's gone.
    settle(&mut dock);
    dock.update(&tracker(&[]));
    assert_eq!(&ids(&dock)[2..], ["widget:ram"]);
}

#[test]
fn the_drag_window_draws_a_dragged_widget() {
    let mut dock = dock_with_system(vec![widget("cpu")], &[]);
    dock.widget_fonts = crate::widgets::Fonts::new().ok();
    let (x, y) = icon_center(&dock, 2);
    assert!(dock.begin_drag(2, x, y));
    let view = dock.ghost_view().expect("dragging");
    assert!(view.widget.is_some(), "the widget, not a blank tile");
    assert_eq!(view.size, dock.tiles[2].width(), "at its own width");
    // An icon has no widget to draw.
    dock.cancel_drag();
    settle(&mut dock);
    let (x, y) = icon_center(&dock, 0);
    assert!(dock.begin_drag(0, x, y));
    assert!(dock.ghost_view().unwrap().widget.is_none());
}

#[test]
fn a_wide_widgets_click_effect_sits_on_the_icon_row() {
    // Wider than tall (net): the effect's middle is the icon row's, not a square's as wide.
    let dock = dock_with_system(vec![widget("net")], &[]);
    let i = dock.tiles.iter().position(|t| t.widget.is_some()).unwrap();
    let (_, (x, y), scale) = dock.fx_spot(i).unwrap();
    let (ox, oy) = dock.bar_origin();
    let place = dock.shown[i];
    assert!(place.size > ICON + 10.0, "a wide widget: {}", place.size);
    assert_eq!(y, oy + ICON_TOP + ICON / 2.0);
    assert_eq!(x, ox + place.left + place.size / 2.0);
    assert!(scale < 1.0);
    // An app icon's stays its icon's middle (the same row, at rest).
    let (_, (_, app_y), _) = dock.fx_spot(0).unwrap();
    assert!((app_y - y).abs() < 0.01);
}

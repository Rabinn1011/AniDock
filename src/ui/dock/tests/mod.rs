//! Unit tests for the dock, one file per area. Shared helpers live here.

use super::layout::falloff;
use super::tile::squirrel_target;
use super::*;

mod apps;
mod arrange;
mod attention;
mod drag;
mod edit;
mod folders;
mod layout;
mod left;
mod menu;
mod sections;
mod slots;
mod start;
mod widgets;

/// A dock with `n` dummy icons in a 1000 px wide surface, magnification fully on with
/// the pointer at `pointer` (window x), so the layout is what you'd see mid-hover.
fn magnified_dock(n: usize, pointer: f32) -> Dock {
    let mut dock = Dock::default();
    for i in 0..n {
        dock.tiles
            .push(Tile::new(format!("app{i}"), String::new(), None));
    }
    dock.set_targets(); // first call: everything snaps into its rest slot
    dock.set_magnification(1.75);
    dock.set_surface(D2D_SIZE_F {
        width: 1000.0,
        height: 104.0,
    });
    dock.pointer = pointer;
    dock.magnify.snap(1.0);
    dock.place();
    dock
}

/// Window x of icon `i`'s centre, at rest.
fn rest_center(dock: &Dock, i: usize) -> f32 {
    dock.bar_origin().0 + FIRST_APP_LEFT + i as f32 * SLOT + ICON / 2.0
}

/// A fake window list: one window per app name (handle = position + 1).
fn tracker(apps: &[&str]) -> Tracker {
    Tracker::fake(
        apps.iter()
            .enumerate()
            .map(|(i, app)| AppWindow {
                hwnd: HWND((i + 1) as *mut _),
                exe_path: format!(r"c:\{app}.exe"),
                app_id: format!(r"c:\{app}.exe"),
                title: app.to_string(),
            })
            .collect(),
    )
}

/// Run the animations until everything is at rest (at most 5 s of frames).
fn settle(dock: &mut Dock) {
    for _ in 0..300 {
        if !dock.tick(1.0 / 60.0) {
            return;
        }
    }
    panic!("animations never settled");
}

/// The tiles' ids in order — without the left island's drop slot (6.7b), which shows during
/// every drag that has room for it and shrinks away after; tests/left.rs checks it.
fn ids(dock: &Dock) -> Vec<&str> {
    let left = dock.left_section();
    dock.tiles
        .iter()
        .filter(|g| !(g.drop_slot && g.section == left))
        .map(|g| g.app_id.as_str())
        .collect()
}

fn pin(app: &str) -> Pin {
    Pin {
        name: app.into(),
        exe: format!(r"c:\{app}.exe"),
        ..Default::default()
    }
}

/// A settled dock with these pins and running apps, in a 1000 × 80 surface.
fn dock_with(pins: &[&str], running: &[&str]) -> Dock {
    let mut dock = Dock::default();
    dock.set_surface(D2D_SIZE_F {
        width: 1000.0,
        height: HEADROOM + BAR_HEIGHT,
    });
    dock.set_magnification(1.75);
    dock.set_sections(vec![Section::apps(pins.iter().map(|a| pin(a)).collect())]);
    dock.update(&tracker(running));
    settle(&mut dock);
    dock
}

/// Window coordinates of icon `i`'s centre as drawn now.
fn icon_center(dock: &Dock, i: usize) -> (f32, f32) {
    let (x, y, _) = dock.slot_center(&dock.tiles[i].app_id).unwrap();
    (x, y)
}

/// Every pin's name, section after section.
fn pin_names(sections: &[Section]) -> Vec<&str> {
    sections
        .iter()
        .flat_map(Section::pins)
        .map(|p| p.name.as_str())
        .collect()
}

/// Press on icon `from`, drag to (`x`, `y`) in a few steps (like a real mouse), let go.
fn drag_and_drop(dock: &mut Dock, from: usize, x: f32, y: f32) -> Option<Vec<Section>> {
    let (x0, y0) = icon_center(dock, from);
    assert!(dock.begin_drag(from, x0, y0));
    for step in 1..=10 {
        let t = step as f32 / 10.0;
        dock.drag_to(x0 + (x - x0) * t, y0 + (y - y0) * t);
        dock.tick(1.0 / 60.0);
    }
    dock.end_drag()
}

fn ox_of(dock: &Dock) -> f32 {
    dock.bar_origin().0
}

/// A settled dock with these sections (pins; `true` = gets the running apps) and running
/// apps.
fn dock_sections(sections: &[(&[&str], bool)], running: &[&str]) -> Dock {
    let mut dock = dock_with(&[], &[]);
    dock.set_sections(
        sections
            .iter()
            .enumerate()
            .map(|(i, (pins, gets_running))| Section {
                name: format!("s{i}"),
                running: *gets_running,
                collapsed: false,
                items: pins.iter().map(|a| Item::App(pin(a))).collect(),
                ..Default::default()
            })
            .collect(),
    );
    dock.update(&tracker(running));
    settle(&mut dock);
    dock
}

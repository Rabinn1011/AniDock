//! Magnification, the hot rect, and the hover trail.

use super::*;

#[test]
fn falloff_is_one_under_the_pointer_and_zero_at_reach() {
    assert_eq!(falloff(0.0), 1.0);
    assert!(falloff(MAGNIFY_REACH).abs() < 1e-6);
    assert_eq!(falloff(MAGNIFY_REACH * 2.0), falloff(MAGNIFY_REACH));
    assert_eq!(falloff(-30.0), falloff(30.0));
}

#[test]
fn icon_under_pointer_stays_put_mid_dock() {
    let probe = magnified_dock(9, 0.0);
    let x = rest_center(&probe, 4); // middle icon
    let dock = magnified_dock(9, x);
    let shown = dock.shown[4];
    assert!((shown.size - ICON * 1.75).abs() < 0.01);
    let shown_center = dock.bar_origin().0 + shown.left + shown.size / 2.0;
    assert!(
        (shown_center - x).abs() < 0.01,
        "moved to {shown_center}, was {x}"
    );
    assert_eq!(dock.hit_test(x), Some(4));
}

#[test]
fn neighbours_spread_without_overlapping() {
    let probe = magnified_dock(9, 0.0);
    // Between two icons, and off-centre, to break any symmetry.
    let dock = magnified_dock(9, rest_center(&probe, 3) + 17.0);
    for pair in dock.shown.windows(2) {
        let gap = pair[1].left - (pair[0].left + pair[0].size);
        assert!((gap - SPACING).abs() < 0.01, "gap {gap}");
    }
    // The bar grew by exactly the icons' extra width.
    let grown: f32 = dock.shown.iter().map(|p| p.size - ICON).sum();
    assert!((grown - dock.spread).abs() < 0.01);
}

#[test]
fn magnified_dock_stays_inside_the_hot_rect() {
    // The window region is fixed while magnifying and also clips drawing: if any icon
    // (or the widened bar) ever poked outside it, it would be cut off on screen.
    for n in [1, 2, 4, 9] {
        for magnification in [1.3, 1.75, 2.5] {
            let mut dock = magnified_dock(n, 0.0);
            dock.set_magnification(magnification);
            let hot = dock.hot_rect();
            let (ox, oy) = dock.bar_origin();
            let (from, to) = (ox - 100.0, ox + dock.rest_width + 100.0);
            let mut x = from;
            while x < to {
                dock.pointer = x;
                dock.place();
                let eps = 0.01;
                assert!(ox - dock.spread / 2.0 >= hot.left - eps, "bar, n={n} x={x}");
                assert!(ox + dock.rest_width + dock.spread / 2.0 <= hot.right + eps);
                for p in &dock.shown {
                    assert!(ox + p.left >= hot.left - eps, "icon, n={n} x={x}");
                    assert!(ox + p.left + p.size <= hot.right + eps);
                    assert!(oy + p.top() >= hot.top - eps);
                }
                x += 0.5;
            }
        }
    }
}

#[test]
fn off_means_rest_layout() {
    let mut dock = magnified_dock(5, 500.0);
    dock.magnify.snap(0.0);
    dock.place();
    for (i, p) in dock.shown.iter().enumerate() {
        assert_eq!(p.size, ICON);
        assert_eq!(p.left, FIRST_APP_LEFT + i as f32 * SLOT);
    }
    assert_eq!(dock.spread, 0.0);
}

#[test]
fn fast_sweeps_leave_puffs_slow_ones_dont() {
    let frame = 1.0 / 60.0;
    let mut dock = magnified_dock(5, 400.0);
    dock.set_trail(true);
    dock.set_pointer(Some(400.0));
    dock.tick(frame); // first frame inside: nothing to compare with yet
    // Slow: 2 px per frame = 120 px/s.
    for i in 1..=30 {
        dock.set_pointer(Some(400.0 + 2.0 * i as f32));
        assert!(!dock.kick_up_puffs(frame), "slow move spawned a puff");
    }
    // Fast: 15 px per frame = 900 px/s → a puff every frame.
    let mut spawned = 0;
    for i in 1..=10 {
        dock.set_pointer(Some(460.0 + 15.0 * i as f32));
        spawned += dock.kick_up_puffs(frame) as i32;
    }
    assert!(spawned >= 9, "{spawned} puffs");
    // Leaving and re-entering elsewhere must not count as one huge sweep.
    dock.set_pointer(None);
    dock.kick_up_puffs(frame);
    dock.set_pointer(Some(100.0));
    assert!(!dock.kick_up_puffs(frame));
}

/// `magnified_dock` with the status island's left edge at `island` (window x).
fn pushed_dock(n: usize, island: f32, pointer: f32) -> Dock {
    let mut dock = magnified_dock(n, pointer);
    dock.set_island_left(Some(island));
    dock.place();
    dock
}

#[test]
fn dock_stays_centred_while_it_clears_the_island() {
    let centred = magnified_dock(9, 0.0).bar_origin().0;
    // 9 icons: the bar is 244..756 in the 1000 px surface; an island at 900 is far enough.
    let dock = pushed_dock(9, 900.0, 0.0);
    assert_eq!(dock.bar_origin().0, centred);
}

#[test]
fn dock_slides_left_to_keep_the_gap_but_not_off_screen() {
    let dock = pushed_dock(9, 700.0, 0.0);
    let right = dock.bar_origin().0 + dock.rest_width;
    assert!(
        right <= 700.0 - ISLAND_GAP && right > 700.0 - ISLAND_GAP - 1.0,
        "{right}"
    );
    // No room at all: it stops at the screen's edge margin (folding comes next, 6.0).
    let dock = pushed_dock(9, 300.0, 0.0);
    assert_eq!(dock.bar_origin().0, EDGE_MARGIN);
}

#[test]
fn pushed_dock_grows_leftwards_and_stays_in_its_hot_rect() {
    let probe = pushed_dock(9, 700.0, 0.0);
    let (ox, _) = probe.bar_origin();
    let limit = 700.0 - ISLAND_GAP;
    let mut x = ox - 50.0;
    while x < ox + probe.rest_width + 50.0 {
        let dock = pushed_dock(9, 700.0, x);
        let (bar, hot) = (dock.bar_rect(), dock.hot_rect());
        assert!(
            bar.right <= limit + 0.01,
            "x={x}: bar reaches {}",
            bar.right
        );
        assert!(
            bar.left >= hot.left - 0.01 && bar.right <= hot.right + 0.01,
            "x={x}"
        );
        for p in &dock.shown {
            assert!(ox + p.left >= hot.left - 0.01 && ox + p.left + p.size <= hot.right + 0.01);
        }
        x += 0.5;
    }
}

#[test]
fn the_icon_under_the_pointer_is_the_biggest() {
    // Anywhere along the dock, centred or pushed against the island: the mouse is over the
    // most magnified icon (or one tied with it, between two). 6.0: growing leftwards used to
    // slide the big icon ~22 px away — the mouse ended up over a smaller neighbour.
    for island in [None, Some(700.0)] {
        let mut probe = magnified_dock(9, 0.0);
        probe.set_island_left(island);
        probe.place();
        let (ox, _) = probe.bar_origin();
        let mut x = ox + FIRST_APP_LEFT;
        while x < ox + probe.rest_width - SIDE_PAD {
            let mut dock = magnified_dock(9, x);
            dock.set_island_left(island);
            dock.place();
            if let Some(h) = dock.hit_test(x) {
                let biggest = dock.shown.iter().map(|p| p.size).fold(0.0, f32::max);
                let size = dock.shown[h].size;
                assert!(
                    size > biggest - 0.5,
                    "island {island:?}, x={x}: {size} < {biggest}"
                );
            }
            x += 1.0;
        }
    }
}

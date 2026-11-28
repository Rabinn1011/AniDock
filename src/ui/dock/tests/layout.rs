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

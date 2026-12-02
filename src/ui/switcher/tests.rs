use super::layout::*;
use super::*;

#[test]
fn windows_are_listed_under_apps_with_several() {
    // VS Code with 2 windows, Discord with 1, Firefox with 3.
    let r = rows(&[2, 1, 3], true);
    let kinds: Vec<Kind> = r.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![
            Kind::App(0),
            Kind::Window(0, 0),
            Kind::Window(0, 1),
            Kind::App(1),
            Kind::App(2),
            Kind::Window(2, 0),
            Kind::Window(2, 1),
            Kind::Window(2, 2),
        ]
    );
    // A line (and its gap) above every app but the first.
    assert!(!r[0].line_above && r[3].line_above && r[4].line_above);
    assert_eq!(r[3].top, APP_ROW + 2.0 * WIN_ROW + SEP_GAP);
    assert_eq!(height(&r), 3.0 * APP_ROW + 5.0 * WIN_ROW + 2.0 * SEP_GAP);
}

#[test]
fn too_tall_drops_the_window_rows_then_apps() {
    let counts = [3, 3, 3];
    let full = height(&rows(&counts, true));
    assert_eq!(fit(&counts, full).1, true);
    // A bit less room: one row per app.
    let (r, listed) = fit(&counts, full - 1.0);
    assert!(!listed);
    assert_eq!(r.len(), 3);
    // Room for two apps only.
    let (r, _) = fit(&counts, 2.5 * APP_ROW);
    assert_eq!(r.len(), 2);
}

#[test]
fn row_at_skips_the_gaps() {
    let r = rows(&[1, 1], true);
    assert_eq!(row_at(&r, 1.0), Some(0));
    assert_eq!(row_at(&r, APP_ROW + SEP_GAP / 2.0), None);
    assert_eq!(row_at(&r, APP_ROW + SEP_GAP + 1.0), Some(1));
    assert_eq!(row_at(&r, 500.0), None);
}

#[test]
fn pictures_keep_their_shape() {
    let bx = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: 160.0,
        bottom: 100.0,
    };
    // A tall window: full height, centred across.
    let p = fit_picture(bx, 500.0, 1000.0);
    assert_eq!((p.top, p.bottom), (0.0, 100.0));
    assert_eq!((p.left, p.right), (55.0, 105.0));
    // A wide one: full width.
    let p = fit_picture(bx, 3200.0, 1000.0);
    assert_eq!((p.left, p.right), (0.0, 160.0));
}

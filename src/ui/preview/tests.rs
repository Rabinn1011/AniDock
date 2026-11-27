//! Unit tests for the preview popup's layout.

use super::*;

#[test]
fn cards_side_by_side_pictures_keep_their_shape() {
    let wide = Some((1920.0, 1080.0));
    let tall = Some((600.0, 900.0));
    let ((w, h), rects) = layout(&[wide, tall], 1900.0);
    assert_eq!(w, 2.0 * PANEL_PAD + 2.0 * CARD_W + CARD_GAP);
    assert_eq!(rects.len(), 2);
    assert!(h > PICTURE_H);
    let (card, pic) = rects[0];
    // 16:9 fills the box's width...
    assert_eq!(pic.right - pic.left, CARD_W - 2.0 * CARD_PAD);
    assert!(pic.left >= card.left && pic.right <= card.right);
    // ...the portrait one its height, centred.
    let (card, pic) = rects[1];
    assert_eq!(pic.bottom - pic.top, PICTURE_H);
    let mid = (pic.left + pic.right) / 2.0;
    assert!((mid - (card.left + card.right) / 2.0).abs() <= 1.0);
    assert_eq!(rects[1].0.left, rects[0].0.right + CARD_GAP);
}

#[test]
fn many_windows_shrink_to_fit_the_screen() {
    let ten = vec![Some((800.0, 600.0)); 10];
    let ((w, _), _) = layout(&ten, 1500.0);
    assert!(w <= 1500.0);
    // ...but not below half size (then they run off the edge instead).
    let lots = vec![None; 40];
    let (_, rects) = layout(&lots, 1500.0);
    assert_eq!(
        rects[0].0.right - rects[0].0.left,
        (CARD_W * MIN_SHRINK).floor()
    );
}

#[test]
fn crop_drops_the_invisible_borders() {
    let rect = |left, top, right, bottom| RECT {
        left,
        top,
        right,
        bottom,
    };
    // Maximized at 1920×1080 with a 70 px dock: the window hangs 9 px off every edge.
    let window = rect(-9, -9, 1929, 1019);
    let frame = rect(0, 0, 1920, 1010);
    assert_eq!(crop(&window, &frame), Some(rect(9, 9, 1929, 1019)));
    // Normal window: 7 px borders left/right/bottom, none on top.
    let window = rect(100, 100, 914, 706);
    let frame = rect(107, 100, 907, 699);
    assert_eq!(crop(&window, &frame), Some(rect(7, 0, 807, 599)));
    // Nonsense (e.g. a frame outside the window): no crop.
    assert_eq!(crop(&window, &rect(2000, 0, 2100, 50)), None);
}

#[test]
fn close_button_sits_in_the_title_row() {
    let card = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: CARD_W,
        bottom: 150.0,
    };
    let c = close_rect(&card);
    assert!(c.right <= card.right && c.top >= card.top);
    assert!(c.bottom <= CARD_PAD + TITLE_H + 2.0);
}

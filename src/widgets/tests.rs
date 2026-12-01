//! Unit tests for the widget scheduler.

use std::cell::Cell;
use std::rc::Rc;

use super::*;

/// A widget that counts its updates (through a shared counter the test keeps) and reports a
/// change on each one if `changes`.
struct Fake {
    every: Duration,
    updates: Rc<Cell<u32>>,
    changes: bool,
}

impl Widget for Fake {
    fn every(&self) -> Duration {
        self.every
    }
    fn update(&mut self) -> bool {
        self.updates.set(self.updates.get() + 1);
        self.changes
    }
    fn width(&self) -> f32 {
        30.0
    }
    fn draw(&self, _: &Canvas, _: D2D_RECT_F) {}
}

fn fake(ms: u64, changes: bool, now: Instant) -> (Live, Rc<Cell<u32>>) {
    let updates = Rc::new(Cell::new(0));
    let widget = Fake {
        every: Duration::from_millis(ms),
        updates: updates.clone(),
        changes,
    };
    (Live::new(Box::new(widget), now), updates)
}

#[test]
fn new_widgets_update_at_once_then_on_their_cadence() {
    let t0 = Instant::now();
    let (mut a, count) = fake(1000, true, t0);
    let (changed, next) = run_due([&mut a], t0);
    assert!(changed);
    assert_eq!(count.get(), 1);
    assert_eq!(next, Some(t0 + Duration::from_secs(1)));
    // Woken early (another timer): not due yet, nothing happens.
    let (changed, _) = run_due([&mut a], t0 + Duration::from_millis(500));
    assert!(!changed);
    assert_eq!(count.get(), 1);
    run_due([&mut a], t0 + Duration::from_secs(1));
    assert_eq!(count.get(), 2);
}

#[test]
fn widgets_due_close_together_share_one_wake_up() {
    let t0 = Instant::now();
    let (mut a, a_count) = fake(1000, false, t0);
    let (mut b, b_count) = fake(1000, false, t0 + Duration::from_millis(100));
    // At t0, b is 100 ms away (< SLACK): it updates now too, and both are next due together.
    let (changed, next) = run_due([&mut a, &mut b], t0);
    assert!(!changed, "nothing changed what it shows: no frame");
    assert_eq!((a_count.get(), b_count.get()), (1, 1));
    assert_eq!(next, Some(t0 + Duration::from_secs(1)));
}

#[test]
fn the_soonest_widget_sets_the_next_wake_up() {
    let t0 = Instant::now();
    let (mut slow, _) = fake(60_000, false, t0);
    let (mut fast, _) = fake(1000, false, t0);
    let (_, next) = run_due([&mut slow, &mut fast], t0);
    assert_eq!(next, Some(t0 + Duration::from_secs(1)));
}

#[test]
fn no_widgets_no_timer() {
    let (changed, next) = run_due(std::iter::empty::<&mut Live>(), Instant::now());
    assert!(!changed);
    assert_eq!(next, None);
}

#[test]
fn a_re_read_moves_the_revision_so_the_cached_picture_is_redrawn() {
    let t0 = Instant::now();
    // A widget that says "no change" still gets a new revision when re-read (6.0a: the cache
    // doesn't trust a widget's own bookkeeping).
    let (mut a, _) = fake(1000, false, t0);
    let (mut b, _) = fake(5000, true, t0);
    run_due([&mut a, &mut b], t0);
    let (ra, rb) = (a.revision(), b.revision());
    // One second later only `a` is due: only its picture goes stale.
    run_due([&mut a, &mut b], t0 + Duration::from_secs(1));
    assert!(a.revision() > ra);
    assert_eq!(b.revision(), rb);
    // A click / scroll / new setting touches it too.
    b.touch();
    assert!(b.revision() > rb);
}

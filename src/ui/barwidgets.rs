//! The top bar's widgets (8.0c): any widget, in its one-line form (`Widget::compact`), in a row
//! that ends just left of the status items (user: "right, before ^", like menu-bar extras).
//! Duplicates of the dock's widgets are fine: each is its own copy (a reading is a cheap call;
//! they all wake on the one widget timer).
//!
//! No plate, no graph, no magnification (user: "toned down"): a hover highlight like the status
//! items', and the same click / scroll / label as the widget's dock tile.

use std::time::Instant;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ROUNDED_RECT, ID2D1DeviceContext, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::core::{Interface, Result};

use crate::anim::{Tween, ease_out_cubic};
use crate::apps::winops::Action;
use crate::config::WidgetItem;
use crate::render::ink::ink;
use crate::theme::Role;
use crate::widgets::{self, Canvas, Fonts, Live, PIECE_GAP, compact_width};

/// Padding inside each widget's hover area, and the gap between widgets (logical px).
const PAD: f32 = 6.0;
const GAP: f32 = 2.0;
/// Room between the row and what's right of it (the status items).
const END_GAP: f32 = 4.0;
/// Hover highlight fade (seconds), as on the status items.
const HOVER_FADE: f32 = 0.12;

struct Entry {
    item: WidgetItem,
    live: Live,
    hover: Tween,
    /// Where it was placed by the last `place` (surface x), or `None` = no room for it.
    span: Option<(f32, f32)>,
}

#[derive(Default)]
pub struct BarWidgets {
    entries: Vec<Entry>,
    fonts: Option<Fonts>,
    /// The bar's height (logical px), for hit tests and drawing.
    height: f32,
    /// The room the last `place` had: (right end, leftmost allowed), surface x.
    room: (f32, f32),
    /// A widget being dragged to another place in the row (user, 8.0c).
    drag: Option<Drag>,
}

/// Dragging: which widget (its index right now), where the mouse holds it (from its left
/// edge), and where the mouse is (surface x).
#[derive(Clone, Copy)]
struct Drag {
    index: usize,
    grab: f32,
    x: f32,
    /// The order changed since the drag began (save it on drop).
    moved: bool,
}

/// A widget's width in the row, its hover area included.
fn entry_width(widget: &dyn widgets::Widget) -> f32 {
    compact_width(&widget.compact()) + 2.0 * PAD
}

impl BarWidgets {
    /// The widgets from the config. Ones already there (same widget, same options, same
    /// place) keep their state and reading; the rest start fresh.
    pub fn set(&mut self, items: Vec<WidgetItem>, now: Instant) {
        let mut old: Vec<Option<Entry>> = self.entries.drain(..).map(Some).collect();
        for item in items {
            let reuse = old
                .iter_mut()
                .find(|e| e.as_ref().is_some_and(|e| e.item == item))
                .and_then(Option::take);
            let entry = reuse.unwrap_or_else(|| {
                let mut widget = widgets::create(&item.widget);
                widget.set_drive(&item.drive); // (graphs stay off: none in the bar)
                Entry {
                    item,
                    live: Live::new(widget, now),
                    hover: Tween::new(0.0, HOVER_FADE, ease_out_cubic),
                    span: None,
                }
            });
            self.entries.push(entry);
        }
    }

    /// The widgets as the config writes them.
    pub fn items(&self) -> Vec<WidgetItem> {
        self.entries.iter().map(|e| e.item.clone()).collect()
    }

    /// Add a widget at the right end of the row (next to the status items).
    pub fn add(&mut self, name: &str, now: Instant) {
        let mut items = self.items();
        items.push(WidgetItem::new(name));
        self.set(items, now);
    }

    /// Take widget `i` out.
    pub fn remove(&mut self, i: usize) {
        if i < self.entries.len() {
            self.entries.remove(i);
        }
    }

    /// Update the ones that are due (see `widgets::run_due`).
    pub fn run_due(&mut self, now: Instant) -> (bool, Option<Instant>) {
        widgets::run_due(self.entries.iter_mut().map(|e| &mut e.live), now)
    }

    /// Windows said devices changed / a watcher woke us: the ones that care re-read by `at`.
    /// Returns whether any cares.
    pub fn due_by(&mut self, at: Instant, cares: impl Fn(&dyn widgets::Widget) -> bool) -> bool {
        let mut any = false;
        for e in &mut self.entries {
            if cares(e.live.widget.as_ref()) {
                e.live.due_by(at);
                any = true;
            }
        }
        any
    }

    /// Lay the row out: ending at `right`, going left, never past `min_left` (surface x); a
    /// widget without room there isn't shown. `height` = the bar's.
    pub fn place(&mut self, right: f32, min_left: f32, height: f32) {
        self.height = height;
        self.room = (right, min_left);
        let mut x = right - END_GAP;
        let mut room = true;
        for e in self.entries.iter_mut().rev() {
            let w = entry_width(e.live.widget.as_ref());
            room &= x - w >= min_left;
            e.span = room.then_some((x - w, x));
            if room {
                x -= w + GAP;
            }
        }
    }

    /// How many widgets the last `place` had no room for (the leftmost ones). The Settings
    /// window asks (8.0d), to mark them "no room" on its top bar card.
    pub fn hidden(&self) -> usize {
        self.entries.iter().filter(|e| e.span.is_none()).count()
    }

    /// Would the widget `name` still fit, next to all the others, in the room the last `place`
    /// had? (User, 8.0c: adding past the room pushed the oldest ones out — now "Add widget"
    /// greys out what doesn't fit, as on the dock.) Measured on a throwaway copy, which touches
    /// nothing until it's updated.
    pub fn fits(&self, name: &str) -> bool {
        let (right, min_left) = self.room;
        let used: f32 = self
            .entries
            .iter()
            .map(|e| entry_width(e.live.widget.as_ref()) + GAP)
            .sum();
        let new = entry_width(widgets::create(name).as_ref());
        used + new <= right - END_GAP - min_left
    }

    /// Pick up widget `i`, held at `x` (surface x). False if it isn't shown.
    pub fn begin_drag(&mut self, i: usize, x: f32) -> bool {
        let Some((left, _)) = self.entries.get(i).and_then(|e| e.span) else {
            return false;
        };
        self.drag = Some(Drag {
            index: i,
            grab: x - left,
            x,
            moved: false,
        });
        true
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The mouse moved to `x` while dragging: once the dragged widget's middle passes a
    /// neighbour's middle, they swap places (the neighbour slides into the gap).
    pub fn drag_to(&mut self, x: f32) {
        let Some(mut drag) = self.drag else {
            return;
        };
        drag.x = x;
        let i = drag.index;
        if let Some(width) = self
            .entries
            .get(i)
            .map(|e| entry_width(e.live.widget.as_ref()))
        {
            let middle = x - drag.grab + width / 2.0;
            // Where it belongs: after every other shown widget whose middle is left of its own.
            let target = self
                .entries
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .filter(|(_, e)| e.span.is_some_and(|(l, r)| (l + r) / 2.0 < middle))
                .count();
            let hidden = self.entries.iter().filter(|e| e.span.is_none()).count();
            let target = (target + hidden).min(self.entries.len() - 1);
            if target != i {
                let entry = self.entries.remove(i);
                self.entries.insert(target, entry);
                drag.index = target;
                drag.moved = true;
            }
        }
        self.drag = Some(drag);
    }

    /// Let go. Returns true if the order changed (save it).
    pub fn end_drag(&mut self) -> bool {
        self.drag.take().is_some_and(|d| d.moved)
    }

    /// The middle of widget `i` (surface x, y): where its click effect plays.
    pub fn centre(&self, i: usize) -> Option<(f32, f32)> {
        let (l, r) = self.entries.get(i)?.span?;
        Some(((l + r) / 2.0, self.height / 2.0))
    }

    /// The row's left edge (surface x), if any widget is shown.
    pub fn leftmost(&self) -> Option<f32> {
        self.entries
            .iter()
            .filter_map(|e| e.span.map(|(l, _)| l))
            .reduce(f32::min)
    }

    /// Which widget is at (`x`, `y`), and `x` from its left edge.
    pub fn hit(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        if !(0.0..self.height).contains(&y) {
            return None;
        }
        self.entries.iter().enumerate().find_map(|(i, e)| {
            let (l, r) = e.span?;
            (x >= l && x < r).then_some((i, x - l - PAD))
        })
    }

    /// The mouse is over widget `i` (or none). Returns true if that needs a frame.
    pub fn set_hover(&mut self, i: Option<usize>) -> bool {
        let mut changed = false;
        for (j, e) in self.entries.iter_mut().enumerate() {
            let target = if Some(j) == i { 1.0 } else { 0.0 };
            if e.hover.target() != target {
                e.hover.set_target(target);
                changed = true;
            }
        }
        changed
    }

    /// Advance the hover fades; true while one still moves.
    pub fn tick(&mut self, dt: f32) -> bool {
        self.entries
            .iter_mut()
            .fold(false, |moving, e| e.hover.step(dt) | moving)
    }

    /// What a click on widget `i` at `x` (from its left edge) does.
    pub fn click(&self, i: usize, x: f32) -> Option<Action> {
        let e = self.entries.get(i)?;
        e.live.touch();
        e.live.widget.compact_click(x)
    }

    /// The scroll wheel over widget `i`. True if it changed what it shows.
    pub fn scroll(&mut self, i: usize, notches: i32) -> bool {
        let Some(e) = self.entries.get_mut(i) else {
            return false;
        };
        let changed = e.live.widget.scroll(notches);
        if changed {
            e.live.touch();
        }
        changed
    }

    /// Widget `i`'s hover label and where it goes: its centre x and the label's top edge, 8 px
    /// under the bar.
    pub fn label(&self, i: usize) -> Option<(String, f32, f32)> {
        let e = self.entries.get(i)?;
        let (l, r) = e.span?;
        Some((e.live.widget.hover()?, (l + r) / 2.0, self.height + 8.0))
    }

    /// Draw the row: hover highlights, then each widget's pieces, vertically centred.
    pub fn paint(&mut self, dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush) -> Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        if self.fonts.is_none() {
            self.fonts = Some(Fonts::bar()?);
        }
        let Some(fonts) = &self.fonts else {
            return Ok(());
        };
        let target: ID2D1RenderTarget = dc.cast()?;
        let canvas = Canvas {
            dc: &target,
            brush,
            fonts,
        };
        let h = self.height;
        // Where each one draws: its place — the dragged one at the mouse (kept in the row's
        // room), drawn last, over its neighbours, fully highlighted.
        let dragged = self.drag.map(|d| d.index);
        let mut order: Vec<(usize, f32, f32, f32)> = Vec::new();
        for (j, e) in self.entries.iter().enumerate() {
            let Some((l, r)) = e.span else { continue };
            match self.drag.filter(|d| d.index == j) {
                Some(d) => {
                    let w = r - l;
                    let (right, min_left) = self.room;
                    let left = (d.x - d.grab).clamp(min_left, (right - END_GAP - w).max(min_left));
                    order.push((j, left, left + w, 1.0));
                }
                None => order.push((j, l, r, e.hover.value())),
            }
        }
        order.sort_by_key(|&(j, ..)| Some(j) == dragged);
        for (j, l, r, hover) in order {
            let e = &self.entries[j];
            if hover > 0.0 {
                // The same highlight as the status items' in the bar.
                let radius = ((h - 7.0) / 2.0).min(8.0);
                let highlight = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: l,
                        top: 3.0,
                        right: r,
                        bottom: h - 4.0,
                    },
                    radiusX: radius,
                    radiusY: radius,
                };
                unsafe {
                    if Some(j) == dragged {
                        // A plate in the bar's colour: it hides the neighbour it passes over.
                        brush.SetColor(&ink(Role::Bar, 0.92));
                        dc.FillRoundedRectangle(&highlight, brush);
                    }
                    brush.SetColor(&ink(Role::Ink, 0.09 * hover));
                    dc.FillRoundedRectangle(&highlight, brush);
                }
            }
            let mut x = l + PAD;
            for piece in e.live.widget.compact() {
                let rect = D2D_RECT_F {
                    left: x,
                    top: 0.0,
                    right: x + piece.width,
                    bottom: h,
                };
                canvas.piece(&piece, rect);
                x += piece.width + PIECE_GAP;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(names: &[&str]) -> BarWidgets {
        let mut b = BarWidgets::default();
        b.set(
            names.iter().map(|n| WidgetItem::new(n)).collect(),
            Instant::now(),
        );
        b
    }

    #[test]
    fn lays_out_right_to_left_and_drops_what_does_not_fit() {
        let mut b = row(&["cpu", "ram", "mic"]);
        b.place(1000.0, 0.0, 28.0);
        let spans: Vec<_> = b.entries.iter().map(|e| e.span.unwrap()).collect();
        // The last one ends next to the status items, each one left of the next.
        assert_eq!(spans[2].1, 1000.0 - END_GAP);
        assert!(spans[0].1 <= spans[1].0 && spans[1].1 <= spans[2].0);
        // Not enough room: the leftmost goes first.
        // Room for RAM and the mic only (RAM's left edge, less a pixel).
        b.place(1000.0, spans[1].0 - 1.0, 28.0);
        assert!(b.entries[0].span.is_none());
        assert!(b.entries[1].span.is_some() && b.entries[2].span.is_some());
        assert_eq!(b.leftmost(), b.entries[1].span.map(|s| s.0));
    }

    #[test]
    fn hits_add_and_remove() {
        let mut b = row(&["cpu"]);
        b.place(500.0, 0.0, 28.0);
        let (l, r) = b.entries[0].span.unwrap();
        assert_eq!(b.hit((l + r) / 2.0, 14.0).map(|(i, _)| i), Some(0));
        assert_eq!(b.hit((l + r) / 2.0, 30.0), None, "below the bar");
        assert_eq!(b.hit(l - 1.0, 14.0), None);
        // A duplicate is allowed; new ones go to the right end.
        b.add("cpu", Instant::now());
        b.add("ram", Instant::now());
        let names: Vec<_> = b.items().into_iter().map(|i| i.widget).collect();
        assert_eq!(names, ["cpu", "cpu", "ram"]);
        b.remove(0);
        assert_eq!(b.items().len(), 2);
    }

    #[test]
    fn dragging_past_a_neighbour_swaps_them() {
        let mut b = row(&["cpu", "ram", "mic"]);
        b.place(1000.0, 0.0, 28.0);
        let names =
            |b: &BarWidgets| -> Vec<String> { b.items().into_iter().map(|i| i.widget).collect() };
        let (l0, r0) = b.entries[0].span.unwrap();
        let (l1, r1) = b.entries[1].span.unwrap();
        assert!(b.begin_drag(0, l0 + 5.0));
        // A little to the right: still before RAM's middle.
        b.drag_to(l0 + 15.0);
        assert_eq!(names(&b), ["cpu", "ram", "mic"]);
        // CPU's middle just past RAM's: they swap; past the mic's too: CPU is last.
        let half = (r0 - l0) / 2.0;
        b.drag_to((l1 + r1) / 2.0 + 2.0 - half + 5.0);
        b.place(1000.0, 0.0, 28.0);
        assert_eq!(names(&b)[1], "cpu");
        b.drag_to(990.0);
        assert_eq!(names(&b), ["ram", "mic", "cpu"]);
        assert!(b.end_drag(), "the order changed: save it");
        assert!(!b.dragging());
        // A drag that ends where it began changes nothing.
        b.place(1000.0, 0.0, 28.0);
        let (l, _) = b.entries[2].span.unwrap();
        b.begin_drag(2, l + 5.0);
        b.drag_to(l + 6.0);
        assert!(!b.end_drag());
    }

    #[test]
    fn add_widget_knows_when_there_is_no_room() {
        let mut b = row(&["cpu", "ram"]);
        b.place(1000.0, 0.0, 28.0);
        assert!(b.fits("mic"));
        // Exactly the room the two take: nothing more fits.
        let left = b.leftmost().unwrap();
        b.place(1000.0, left, 28.0);
        assert!(!b.fits("mic"));
    }
}

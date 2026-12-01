//! The left island (6.7b, user): a little bar of its own at the screen's left edge, for
//! whatever you put there — apps, widgets, anything you can drag. It's empty and invisible at
//! first; while you drag something, an empty drop slot shows there ("there's a place here
//! too"). Drop a widget or a pin in it and it's saved there; drop a running app and it sits
//! there while it's open (pin it with the right-click menu, as in the dock).
//!
//! **How:** it's a section like the dock's, flagged `left`, always the *last* one in
//! `Dock::sections` (so adding it never renumbers the dock's own sections) — so tiles,
//! dragging, drop slots, folders and widgets all work there unchanged. Only where things go
//! differs: its tiles are laid out from the screen's left edge instead of after the dock's,
//! with no divider, and it magnifies to the right only (the screen edge is on its left).
//! Positions stay in *bar coordinates* (relative to the dock's left edge) like every other
//! tile, so hit-testing, menus, previews and effects need no changes — they're just negative.
//!
//! **Room (user: the dock comes first).** The dock stays where it is (centred, or slid left
//! by the status island); the left island takes the room left of it. When it doesn't fit, it
//! folds into its folder tile; if even that doesn't fit, the dock's sections fold as before,
//! with room kept for the folder. An empty island takes no room.

use super::*;

impl Dock {
    /// The left island's section: always the last one (see `set_sections`).
    pub(super) fn left_section(&self) -> usize {
        self.sections.len() - 1
    }

    pub(super) fn is_left(&self, s: usize) -> bool {
        s == self.left_section()
    }

    /// The dock's own sections (all but the left island).
    pub(super) fn dock_sections(&self) -> std::ops::Range<usize> {
        0..self.left_section()
    }

    /// Put the sections in the order the dock relies on: the dock's own, then exactly one left
    /// island (several flagged ones merge; none: an empty one is added). It never gets the
    /// running apps, and there's always at least one dock section.
    pub(super) fn order_sections(sections: &mut Vec<Section>) {
        let (mut left, mut dock): (Vec<Section>, Vec<Section>) =
            std::mem::take(sections).into_iter().partition(|s| s.left);
        if dock.is_empty() {
            dock.push(Section::apps(Vec::new()));
        }
        let mut island = if left.is_empty() {
            Section::left_island()
        } else {
            left.remove(0)
        };
        for extra in left {
            island.items.extend(extra.items);
        }
        island.running = false;
        *sections = dock;
        sections.push(island);
    }

    /// The sections as they're saved: an empty left island isn't (it's made up again on
    /// load), so a config without one stays without one.
    pub(super) fn to_save(&self) -> Vec<Section> {
        let mut sections = self.sections.clone();
        if sections.last().is_some_and(|s| s.items.is_empty()) {
            sections.pop();
        }
        sections
    }

    /// Whether the left island has anything to show (a tile, or the drop slot while dragging).
    pub(super) fn left_shown(&self) -> bool {
        let s = self.left_section();
        self.tiles
            .iter()
            .any(|t| t.section == s && t.presence() > 0.0)
    }

    /// The left island's bar width at rest (logical px), following its tiles' presence like
    /// the dock's: 0 when empty, growing in with its first tile.
    pub(super) fn left_rest_width(&self) -> f32 {
        let s = self.left_section();
        let (mut sum, mut most) = (0.0f32, 0.0f32);
        for t in self.tiles.iter().filter(|t| t.section == s) {
            sum += t.presence() * (t.width() + SPACING);
            most = most.max(t.presence());
        }
        // Side padding minus the last tile's spacing, scaled by the most present tile: so a
        // lone tile growing in grows the whole bar from nothing.
        (2.0 * SIDE_PAD - SPACING) * most + sum
    }

    /// The left island's left edge in bar coordinates (it sits at `EDGE_MARGIN` on screen).
    pub(super) fn left_origin(&self) -> f32 {
        EDGE_MARGIN - self.bar_origin().0
    }

    /// The left island's bar as drawn (surface coordinates), or `None` when it's empty: for
    /// the blur (3.7) and the paint.
    pub fn left_bar_rect(&self) -> Option<D2D_RECT_F> {
        let width = self.left_rest_width();
        if width < 0.5 {
            return None;
        }
        let oy = self.bar_origin().1;
        Some(D2D_RECT_F {
            left: EDGE_MARGIN,
            top: oy,
            right: EDGE_MARGIN + width + self.left_spread,
            bottom: oy + BAR_HEIGHT,
        })
    }

    /// The left island's part of the window region (see `hot_rect`): its bar, plus room for
    /// the most it can magnify (to the right) and for icons growing up out of it.
    pub fn left_hot_rect(&self) -> Option<D2D_RECT_F> {
        let mut r = self.left_bar_rect()?;
        let hot = self.hot_rect_inner();
        // Everything (dragging): the dock's rect is the whole window already.
        if hot.left <= 0.0 && hot.right >= self.surface.0 {
            return None;
        }
        let magnifying = self.magnify.value() > 0.0 || self.magnify.target() > 0.0;
        if magnifying {
            r.right = EDGE_MARGIN + self.left_rest_width() + self.max_spread(true);
        }
        r.top = hot.top; // as tall as the dock's (same icons, same growth)
        Some(r)
    }

    /// Is `x` (bar coordinates, rest layout) over the left island rather than the dock? Left
    /// of the middle of the gap between them (the dock starts at 0), while the island shows.
    pub(super) fn over_left(&self, x: f32) -> bool {
        self.left_shown() && x < (self.left_origin() + self.left_rest_width()) / 2.0
    }

    /// The narrowest the left island gets while it has something in it: one folder tile.
    fn left_folded_width() -> f32 {
        2.0 * SIDE_PAD + ICON
    }

    /// How far left the dock may go (surface x): the screen edge margin, or past the left
    /// island's folder when that has something in it.
    pub(super) fn dock_min_left(&self) -> f32 {
        if self.left_has_items() {
            EDGE_MARGIN + Self::left_folded_width() + ISLAND_GAP
        } else {
            EDGE_MARGIN
        }
    }

    /// Something is in the left island (not counting the drop slot or tiles on their way out).
    pub(super) fn left_has_items(&self) -> bool {
        let s = self.left_section();
        self.tiles
            .iter()
            .any(|t| t.section == s && !t.leaving && !t.drop_slot && t.folder.is_none())
    }

    /// Where the dock's left edge sits (surface x) at rest `width` wide: centred, slid left
    /// by the status island, never past `dock_min_left` (as `bar_origin`).
    pub(super) fn dock_left(&self, width: f32) -> f32 {
        let (w, _) = self.surface;
        let centred = ((w - width) / 2.0).round();
        match self.right_limit {
            Some(limit) => centred
                .min((limit - width).floor())
                .max(self.dock_min_left().min(centred)),
            None => centred,
        }
    }

    /// The left island's width at rest with all its tiles open (final sizes) plus `extra`.
    fn left_open_width(&self, extra: f32) -> f32 {
        let s = self.left_section();
        let tiles: f32 = self
            .tiles
            .iter()
            .filter(|g| g.section == s && g.folder.is_none() && !g.leaving && !g.drop_slot)
            .map(|g| g.width() + SPACING)
            .sum::<f32>()
            + extra;
        if tiles > 0.0 {
            2.0 * SIDE_PAD - SPACING + tiles
        } else {
            0.0
        }
    }

    /// Does the left island fit open (plus `extra` px more in it) left of the dock, when the
    /// dock is `dock_width` wide at rest?
    pub(super) fn left_fits(&self, dock_width: f32, extra: f32) -> bool {
        if self.surface.0 <= 0.0 {
            return true; // the screen's size isn't known yet (starting up): don't fold
        }
        let width = self.left_open_width(extra);
        let room = self.dock_left(dock_width) - ISLAND_GAP - EDGE_MARGIN;
        width <= 0.0 || width <= room // empty: nothing to fit
    }

    /// While dragging into an empty left island: is there room for its drop slot?
    pub(super) fn left_slot_fits(&self) -> bool {
        let room = self.bar_origin().0 - ISLAND_GAP - EDGE_MARGIN;
        2.0 * SIDE_PAD + ICON <= room
    }
}

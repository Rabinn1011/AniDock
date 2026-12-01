//! Where everything goes: the rest layout, magnification, dividers between sections, and
//! hit-testing / the window region.

use super::*;

/// How strongly an icon `d` px from the pointer is magnified: 1 right under it, fading to
/// exactly 0 at `MAGNIFY_REACH`. A raised cosine ("bell"): flat at the top, so the hovered
/// icon doesn't twitch with small mouse moves, and smooth at the edge, so far icons don't
/// pop when they start to grow.
pub(super) fn falloff(d: f32) -> f32 {
    let t = (d.abs() / MAGNIFY_REACH).min(1.0);
    0.5 + 0.5 * (std::f32::consts::PI * t).cos()
}

impl Dock {
    /// Compute the shown (magnified) layout from the rest layout and the pointer.
    ///
    /// The magnification peaks at the spot of the *rest* layout that ends up under the pointer
    /// once everything has grown (6.0) — so the biggest icon is always the one under the mouse,
    /// wherever the dock grows to. Mid-dock in a centred dock that spot is just the pointer (the
    /// growth is symmetric); near the ends, and in a dock pushed against the status island
    /// (which grows leftwards only), the growth on one side would otherwise slide the big icon
    /// away from the mouse — up to ~22 px pushed, enough to put the mouse over the neighbour.
    /// Found by a few secant steps (each one a cheap pass over the tiles).
    pub(super) fn place(&mut self) {
        self.place_dividers();
        // Rest layout: each tile takes `presence` of a full slot (its width + spacing), so the
        // bar width follows tiles growing in and shrinking out. Plus one slot for the Start
        // button (an empty dock is just that), and the dividers' extra room.
        // (The left island's tiles have a bar of their own, 6.7b.)
        let left = self.left_section();
        let tiles: f32 = self
            .tiles
            .iter()
            .filter(|t| t.section != left)
            .map(|t| t.presence() * (t.width() + SPACING))
            .sum();
        let dividers: f32 = self.dividers.iter().map(|&(_, w)| w).sum::<f32>() * DIVIDER;
        self.rest_width = SIDE_PAD * 2.0 + SLOT + tiles - SPACING + SEARCH_W + SPACING + dividers;

        // Growth of an icon right under the pointer, e.g. 0.75 at 1.75× with the effect fully on.
        let growth = (self.magnification - 1.0) * self.magnify.value();
        let target = self.pointer - self.bar_origin().0; // window → bar coordinates
        let room = self.room_right();
        let mut at = target;
        self.lay_out(growth, at, room);
        if growth > 0.0 {
            let mut last: Option<(f32, f32)> = None; // (at, error) of the previous try
            for _ in 0..PEAK_STEPS {
                let error = target - self.shown_x(at);
                if error.abs() < 0.05 {
                    break;
                }
                // Secant step (the error is a smooth, rising function of `at`); the first step
                // just moves by the error.
                let step = match last {
                    Some((a, e)) if (e - error).abs() > 1e-4 => error * (at - a) / (e - error),
                    _ => error,
                };
                last = Some((at, error));
                // (The left island, 6.7b, lies left of the dock: negative bar coordinates.)
                let lowest = self.left_origin().min(0.0) - MAGNIFY_REACH;
                at = (at + step).clamp(lowest, self.rest_width + MAGNIFY_REACH);
                self.lay_out(growth, at, room);
            }
        }
    }

    /// The magnified layout with the peak at `at` (bar coordinates, rest layout). The bar grows
    /// by the icons' extra width: half on each side while there's room on the right, all of it
    /// on the left once it would reach the status island (6.0, user's pick).
    ///
    /// The left island's tiles (6.7b) are laid out from its own left edge, and its icons push
    /// only each other, to the right (the screen edge is on its left).
    fn lay_out(&mut self, growth: f32, at: f32, room: f32) {
        self.shown.clear(); // keeps the Vec's memory
        let left_s = self.left_section();
        // Its side padding comes in with its first tile, like its width (`left_rest_width`).
        let most = self
            .tiles
            .iter()
            .filter(|t| t.section == left_s)
            .map(Tile::presence)
            .fold(0.0, f32::max);
        let mut left_rest = self.left_origin() + SIDE_PAD * most;
        let mut left_extra = 0.0;
        let mut extra = 0.0; // how much the icons so far have grown in total
        // The Start button: first slot, magnifies like any icon.
        let size = ICON * (1.0 + growth * falloff(SIDE_PAD + ICON / 2.0 - at));
        self.start.left = SIDE_PAD;
        self.start.size = size;
        self.start.squash = self.start_squash.scale();
        extra += size - ICON;
        // The Search pill: doesn't grow, just moves over as Start does.
        self.search_left = SIDE_PAD + SLOT + extra;
        let mut rest_left = FIRST_APP_LEFT; // where this icon sits unmagnified
        let mut dividers = self.dividers.iter().peekable();
        for (i, g) in self.tiles.iter_mut().enumerate() {
            let base = g.width() * g.presence();
            if g.section == left_s {
                g.rest_left = left_rest;
                let center = left_rest + g.shift.value() + base / 2.0;
                let mag = 1.0 + growth * falloff(center - at);
                let size = base * mag;
                self.shown.push(Place {
                    left: left_rest + g.shift.value() + left_extra,
                    size,
                    mag,
                    lift: g.lift(),
                    pop: g.pop.value().max(0.0),
                    squash: g.squash.scale(),
                });
                left_extra += size - base;
                left_rest += g.presence() * (g.width() + SPACING);
                continue;
            }
            // A divider before this icon: its room comes first.
            if let Some(&(_, weight)) = dividers.next_if(|&&(at, _)| at == i) {
                rest_left += weight * DIVIDER;
            }
            g.rest_left = rest_left;
            // An icon sliding to a new place (`shift`) magnifies by where it's drawn. Widgets
            // magnify too (user, 2026-12-01; they kept their size from 4.2 until then).
            let center = rest_left + g.shift.value() + base / 2.0;
            let mag = 1.0 + growth * falloff(center - at);
            let size = base * mag;
            // Every icon to the left grew by its share: shift right by all of that.
            self.shown.push(Place {
                left: rest_left + g.shift.value() + extra,
                size,
                mag,
                lift: g.lift(),
                pop: g.pop.value().max(0.0),
                squash: g.squash.scale(),
            });
            extra += size - base;
            rest_left += g.presence() * (g.width() + SPACING);
        }
        // Then shift everything back by the share that grows leftwards. Centred: half, so the
        // dock grows equally on both sides. Near the island: whatever doesn't fit on the right.
        let left = (extra / 2.0).max(extra - room).min(extra);
        self.start.left -= left;
        self.search_left -= left;
        for (p, g) in self.shown.iter_mut().zip(&self.tiles) {
            if g.section != left_s {
                p.left -= left;
            }
        }
        self.spread = extra;
        self.spread_left = left;
        self.left_spread = left_extra;
    }

    /// Where the rest layout's point `x` (bar coordinates) is drawn in the current shown
    /// layout: moved by everything left of it that grew, part of the tile it's in, minus the
    /// leftward shift.
    pub(super) fn shown_x(&self, x: f32) -> f32 {
        let part = |left: f32, base: f32, size: f32| {
            if base > 0.0 {
                (size - base) * ((x - left) / base).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        // On the left island (6.7b): only its own icons move it, and it doesn't shift left.
        let left_s = self.left_section();
        let on_left = self.over_left(x);
        let mut shown = if on_left {
            x
        } else {
            x - self.spread_left + part(SIDE_PAD, ICON, self.start.size)
        };
        for (g, p) in self.tiles.iter().zip(&self.shown) {
            if (g.section == left_s) == on_left {
                let base = g.width() * g.presence();
                shown += part(g.rest_left + g.shift.value(), base, p.size);
            }
        }
        shown
    }

    /// How far the bar's right edge may grow before it reaches the status island (logical
    /// px; unlimited when nothing's set).
    pub(super) fn room_right(&self) -> f32 {
        match self.right_limit {
            Some(limit) => (limit - (self.bar_origin().0 + self.rest_width)).max(0.0),
            None => f32::INFINITY,
        }
    }

    /// The status island's left edge (surface x), or `None`: the dock keeps `ISLAND_GAP` from
    /// it (6.0).
    pub fn set_island_left(&mut self, x: Option<f32>) {
        let limit = x.map(|x| x - ISLAND_GAP);
        if limit != self.right_limit {
            self.right_limit = limit;
            if self.refit() {
                self.rebuild(); // fold / open sections for the new room
            }
        }
    }

    /// Where the dividers go (4.1): one where the icons of one section end and the next
    /// section's begin. Each comes and goes smoothly with the icons around it: it's as present
    /// as the *less* present of (its section's most present icon) and (the most present icon
    /// anywhere before it). So when a section's last icon shrinks away, the divider shrinks
    /// with it — and a section's own icons coming and going don't touch it while one stays.
    /// Empty sections have no icons, so they take no room and get no divider.
    pub(super) fn place_dividers(&mut self) {
        self.dividers.clear();
        let mut before = 0.0f32; // most present icon so far, in earlier sections
        let left = self.left_section();
        let mut i = 0;
        while i < self.tiles.len() {
            // One run: this icon and the ones after it in the same section.
            let section = self.tiles[i].section;
            let mut end = i;
            let mut most = 0.0f32;
            while end < self.tiles.len() && self.tiles[end].section == section {
                most = most.max(self.tiles[end].presence());
                end += 1;
            }
            if section == left {
                i = end; // the left island is apart from the dock: no divider (6.7b)
                continue;
            }
            let weight = most.min(before);
            if weight > 0.0 {
                self.dividers.push((i, weight));
            }
            before = before.max(most);
            i = end;
        }
    }

    /// Top-left corner of the bar inside the surface (logical px): bottom-centre — or, when
    /// centred would come closer than `ISLAND_GAP` to the status island, slid left just enough
    /// (6.0), but not past `EDGE_MARGIN` from the screen's left edge (or the left island's
    /// folder, 6.7b; see `dock_left`).
    pub(super) fn bar_origin(&self) -> (f32, f32) {
        (self.dock_left(self.rest_width), self.surface.1 - BAR_HEIGHT)
    }

    /// Which icon is at `x` (logical pixels from the window's left edge), as currently shown
    /// (magnified)? Each icon owns the space halfway to its neighbours, so there are no dead
    /// gaps between icons. Icons on their way out can't be clicked.
    pub fn hit_test(&self, x: f32) -> Option<usize> {
        let x = x - self.bar_origin().0;
        self.shown.iter().zip(&self.tiles).position(|(p, g)| {
            !g.leaving && x >= p.left - SPACING / 2.0 && x < p.left + p.size + SPACING / 2.0
        })
    }

    /// Is `x` (window coordinates) on the Start button? It owns the space halfway to the first
    /// icon, like the icons do.
    pub fn start_hit(&self, x: f32) -> bool {
        let x = x - self.bar_origin().0;
        let s = &self.start;
        x >= s.left - SPACING / 2.0 && x < s.left + s.size + SPACING / 2.0
    }

    /// Is `x` (window coordinates) on the Search pill?
    pub fn search_hit(&self, x: f32) -> bool {
        let x = x - self.bar_origin().0;
        x >= self.search_left - SPACING / 2.0 && x < self.search_left + SEARCH_W + SPACING / 2.0
    }

    /// The part of the window that takes the mouse (logical px). Everything else is
    /// click-through — and, because the window region also clips drawing, invisible (app/frame.rs
    /// turns this into the window region).
    ///
    /// At rest that's just the bar. While magnifying, it's the biggest the magnified dock can
    /// get (see `max_growth`): fixed while the mouse moves, so the region changes twice per
    /// hover (in, and out once the shrink finishes) instead of every frame — setting a
    /// region costs ~1.3 ms, too much at 60 frames a second. While hovering, the thin band
    /// above the bar belongs to the dock, so drifting above a shorter icon doesn't drop out.
    ///
    /// A launch bounce lifts icons too, so while one bounces the rect also reaches that high
    /// (again changing only when the bounce starts and ends).
    ///
    /// While dragging (and until the icons have stopped sliding), the whole window: icons
    /// sliding past each other can momentarily need more room than the bound above allows,
    /// and the mouse is captured anyway.
    pub fn hot_rect(&self) -> D2D_RECT_F {
        self.hot_rect_inner()
    }

    /// The bar as drawn by the last `paint` (surface coordinates, logical px), widened by the
    /// magnified icons — where the renderer puts the blur (3.7).
    pub fn bar_rect(&self) -> D2D_RECT_F {
        let (ox, oy) = self.bar_origin();
        D2D_RECT_F {
            left: ox - self.spread_left,
            top: oy,
            right: ox + self.rest_width + self.spread - self.spread_left,
            bottom: oy + BAR_HEIGHT,
        }
    }

    pub(super) fn hot_rect_inner(&self) -> D2D_RECT_F {
        let busy = self.drag.is_some()
            || self.drag_icon.is_some()
            || self.tiles.iter().any(|g| g.shift.is_moving());
        if busy {
            return D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: self.surface.0,
                bottom: self.surface.1,
            };
        }
        let (ox, oy) = self.bar_origin();
        let magnifying = self.magnify.value() > 0.0 || self.magnify.target() > 0.0;
        let (spread, scale) = if magnifying {
            (self.max_spread(false), self.magnification)
        } else {
            (0.0, 1.0)
        };
        // The most that can grow leftwards (as in `lay_out`, with the most growth there is).
        let left = (spread / 2.0).max(spread - self.room_right()).min(spread);
        let lift = if self.tiles.iter().any(|g| g.bounce.is_some()) {
            BOUNCE_HEIGHT
        } else {
            0.0
        };
        // An icon popping in overshoots its size for a moment.
        let pop = self.tiles.iter().map(|g| g.pop.value()).fold(1.0, f32::max);
        // An icon springing back from a press stretches taller for a moment (6.4): room for
        // the most it can, from the press until it rests (so the region changes twice, not
        // every frame).
        let squashing =
            self.start_squash.is_moving() || self.tiles.iter().any(|g| g.squash.is_moving());
        let stretch = if squashing { Squash::MAX_STRETCH } else { 1.0 };
        // Tallest icon top above the bar's top edge (icons grow up from their bottom). A
        // widget stands 4 px taller than an icon above the floor, and magnifies too (6.7c).
        // An icon's ink outline (6.8b) or its plate (6.8d) sticks out above it too; a widget's
        // plate 1 px above its box.
        let s = theme::surface();
        let plate = if s.plate > 0.0 { PLATE_PAD } else { 0.0 };
        let icon = ICON + s.icon_edge_width.max(plate);
        let widget = ICON + 4.0 + plate.min(1.0);
        let tall = if self.tiles.iter().any(|g| g.widget.is_some() && !g.hidden()) {
            icon.max(widget)
        } else {
            icon
        };
        let rise = (tall * scale * pop * stretch + lift - (ICON_TOP + ICON)).max(0.0);
        D2D_RECT_F {
            left: ox - left,
            top: oy - rise,
            right: ox + self.rest_width + spread - left,
            bottom: oy + BAR_HEIGHT,
        }
    }

    /// The most extra width the magnified dock (or, `left`, the left island) can need.
    ///
    /// With icons only: each grows by `ICON × (magnification − 1) × falloff`, and the falloffs
    /// of all icons add up to at most `MAGNIFY_REACH / slot` (= 2.5). That's exact, not a
    /// guess: the bell is a raised cosine 5 slots wide, and 5 evenly spaced samples of a full
    /// cosine period sum to 0 — so mid-dock the total is the same wherever the pointer is; near
    /// the ends some samples fall outside the dock and it's less. (A unit test checks this.)
    /// Icons that are only partly present grow less, so they stay inside it too.
    ///
    /// Widgets magnify too (6.7c) and are wider, so they grow more: then the growth with the
    /// peak on each tile's centre is added up (rest layout — it doesn't change while the
    /// mouse moves), with 10% to spare for a peak between two centres.
    pub(super) fn max_spread(&self, left: bool) -> f32 {
        let growth = self.magnification - 1.0;
        let icons = ICON * growth * MAGNIFY_REACH / (ICON + SPACING);
        let left_s = self.left_section();
        let mine = |g: &&Tile| (g.section == left_s) == left;
        if !self.tiles.iter().filter(mine).any(|g| g.widget.is_some()) {
            return icons;
        }
        let center = |g: &Tile| g.rest_left + g.width() * g.presence() / 2.0;
        let start = (!left).then_some((SIDE_PAD + ICON / 2.0, ICON));
        let sizes = || {
            let tiles = self.tiles.iter().filter(mine);
            start
                .into_iter()
                .chain(tiles.map(|g| (center(g), g.width() * g.presence())))
        };
        let most = sizes()
            .map(|(peak, _)| {
                let grown: f32 = sizes().map(|(c, w)| w * falloff(c - peak)).sum();
                grown * growth * 1.1
            })
            .fold(0.0, f32::max);
        most.max(icons)
    }

    /// Where the icon of `app_id` is drawn right now: centre (window coordinates) and size.
    pub(super) fn slot_center(&self, app_id: &str) -> Option<(f32, f32, f32)> {
        let i = self
            .tiles
            .iter()
            .position(|g| g.app_id == app_id && !g.leaving)?;
        let (ox, oy) = self.bar_origin();
        let (l, t, r, b) = self.shown.get(i)?.drawn();
        Some((ox + (l + r) / 2.0, oy + (t + b) / 2.0, r - l))
    }

    /// The mouse moved over the dock (`x` = logical px from the window's left edge) or left
    /// it (`None`). Returns true if that needs a redraw.
    pub fn set_pointer(&mut self, x: Option<f32>) -> bool {
        let magnifying = self.magnification > 1.0;
        let mut changed = false;
        self.inside = x.is_some();
        if let Some(x) = x {
            // Magnification and the hover trail both follow every move.
            changed |= (magnifying || self.trail) && x != self.pointer;
            self.pointer = x;
        }
        let amount = if magnifying && x.is_some() { 1.0 } else { 0.0 };
        if self.magnify.target() != amount {
            self.magnify.set_target(amount);
            changed = true;
        }
        // The Search pill doesn't magnify, so it always lights up when hovered.
        let target = if x.is_some_and(|x| self.search_hit(x)) {
            1.0
        } else {
            0.0
        };
        if self.search_hover.target() != target {
            self.search_hover.set_target(target);
            changed = true;
        }
        let hovered = x.and_then(|x| self.hit_test(x));
        if magnifying {
            // The growing tile is the hover feedback; the highlight (and its fade frames) is
            // only for magnification = off. (Widgets grow too, since 2026-12-01.)
            return changed | self.set_hovered(None);
        }
        let on_start = x.is_some_and(|x| self.start_hit(x));
        let target = if on_start { 1.0 } else { 0.0 };
        if self.start_hover.target() != target {
            self.start_hover.set_target(target);
            changed = true;
        }
        // `|` (not `||`): always update the hover state, even if we already know to redraw.
        changed | self.set_hovered(hovered)
    }

    /// Set the hovered icon. Returns true if that changed (so the bar needs a repaint).
    pub(super) fn set_hovered(&mut self, hovered: Option<usize>) -> bool {
        if std::mem::replace(&mut self.hovered, hovered) == hovered {
            return false;
        }
        for (i, g) in self.tiles.iter_mut().enumerate() {
            g.hover
                .set_target(if hovered == Some(i) { 1.0 } else { 0.0 });
        }
        true
    }
}

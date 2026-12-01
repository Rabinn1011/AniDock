//! Dragging (2.5): lift an icon, follow the mouse with a gap where it would land, drop it
//! (reorder, move to another section, or unpin off the dock). Widgets drag the same way
//! (4.4); dropped off the dock, a widget is removed.

use super::*;

impl Dock {
    /// Lift the icon at `index` off the dock: the mouse (`x`, `y`, window coordinates) moved
    /// far enough with the button held. Returns false if it can't be dragged (an icon on its
    /// way out, or a folder).
    pub fn begin_drag(&mut self, index: usize, x: f32, y: f32) -> bool {
        let Some(g) = self
            .tiles
            .get(index)
            .filter(|g| !g.hidden() && g.folder.is_none())
        else {
            return false;
        };
        let Some((cx, cy, size)) = self.slot_center(&g.app_id) else {
            return false;
        };
        let item = g.is_item();
        let origin = if item {
            let section = g.section;
            let at = self.tiles[..index]
                .iter()
                .filter(|g| g.is_item() && g.section == section)
                .count();
            Slot::Pin { section, at }
        } else {
            Slot::Home
        };
        let app_id = g.app_id.clone();
        // A new drag right after an unpin: the old poof's window gets reused, so end it.
        self.poof.clear();
        self.drag_icon = Some(DragIcon {
            app_id: app_id.clone(),
            phase: Phase::Drag,
            // Critically damped, ~0.3 s: the landing flight.
            x: Spring::new(cx, 260.0, 1.0, PX),
            y: Spring::new(cy, 260.0, 1.0, PX),
            size: Spring::new(size, 260.0, 1.0, PX),
            opacity: Spring::snappy(1.0, 0.01),
            vanish: Spring::new(1.0, 500.0, 1.0, 0.01),
        });
        self.drag = Some(Drag {
            app_id,
            item,
            x,
            y,
            grab: (x - cx, y - cy),
            slot: origin,
            origin,
        });
        self.set_hovered(None);
        self.rebuild(); // empty sections open their drop slots right away
        true
    }

    /// A copy of the dragged icon's pixels, for the drag window.
    pub fn drag_pixels(&self) -> Option<Pixels> {
        let drag = self.drag.as_ref()?;
        let g = self.tiles.iter().find(|g| g.app_id == drag.app_id)?;
        g.pixels.clone()
    }

    /// The mouse moved during a drag (window coordinates, logical px).
    pub fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = &mut self.drag else {
            return;
        };
        drag.x = x;
        drag.y = y;
        let (gx, gy) = drag.grab;
        let slot = self.drag_slot();
        let detached = self.detached(y);
        let Some(drag) = &mut self.drag else {
            return;
        };
        let moved = std::mem::replace(&mut drag.slot, slot) != slot;
        if let Some(icon) = &mut self.drag_icon {
            icon.x.snap(x - gx);
            icon.y.snap(y - gy);
            icon.opacity.set_target(if slot == Slot::Off {
                DETACHED_OPACITY
            } else {
                1.0
            });
        }
        // Over the dock, magnification (and the dust trail) follow the dragged icon as they
        // follow the mouse; off the dock, the dock settles.
        self.inside = !detached;
        if !detached {
            self.pointer = x;
        }
        self.magnify
            .set_target(if !detached && self.magnification > 1.0 {
                1.0
            } else {
                0.0
            });
        if moved {
            self.rebuild();
        }
    }

    /// Is the pointer at `y` (window coordinates) far enough above the bar to be off the dock?
    pub(super) fn detached(&self, y: f32) -> bool {
        self.bar_origin().1 - y > DETACH
    }

    /// Where the dragged icon would go if dropped now.
    ///
    /// Measured against the rest layout *with the gap where it currently is*. That makes it
    /// steady: once the pointer passes an icon's centre, that icon moves over by one slot to
    /// the other side of the pointer, so the answer doesn't flip back and forth.
    pub(super) fn drag_slot(&self) -> Slot {
        let Some(drag) = &self.drag else {
            return Slot::Home;
        };
        let x = drag.x - self.bar_origin().0;
        // A running, unpinned app goes anywhere, among all the tiles (4.4b), but it's never
        // pinned by it (user, 4.1 — pinning is the right-click menu's job, like "Pin to
        // taskbar"), and off the dock it just flies back.
        if self.detached(drag.y) {
            return if drag.item { Slot::Off } else { Slot::Home };
        }
        let section = self.section_at(x);
        // Pins and widgets are saved where they land; a running app's spot isn't.
        let slot = |at| {
            if drag.item {
                Slot::Pin { section, at }
            } else {
                Slot::Spot { section, at }
            }
        };
        // Over a folded section's folder (4.3, 6.0): into it, at the end.
        if self.is_folded(section) {
            let at = self
                .tiles
                .iter()
                .filter(|g| g.in_place_of(section, &drag.app_id))
                .count();
            return slot(at);
        }
        // Anywhere among the section's tiles: before the first one whose middle is right of
        // the pointer.
        let at = self
            .tiles
            .iter()
            .filter(|g| g.in_place_of(section, &drag.app_id))
            .filter(|g| g.rest_left + g.width() * g.presence() / 2.0 < x)
            .count();
        slot(at)
    }

    /// Which section `x` (bar coordinates) is over, in the rest layout: sections meet at the
    /// middle of the divider between them; before the first / after the last = those.
    /// Left of the dock, past the middle of the gap: the left island (6.7b).
    pub(super) fn section_at(&self, x: f32) -> usize {
        let left = self.left_section();
        if self.over_left(x) {
            return left;
        }
        let mut shown = self
            .tiles
            .iter()
            .filter(|g| !g.hidden() && g.section != left);
        let Some(first) = shown.next() else {
            return self.running_section();
        };
        let (mut section, mut prev_end) = (
            first.section,
            first.rest_left + first.width() * first.presence(),
        );
        for g in shown {
            if g.section != section {
                if x < (prev_end + g.rest_left) / 2.0 {
                    break;
                }
                section = g.section;
            }
            prev_end = g.rest_left + g.width() * g.presence();
        }
        section
    }

    /// The button came up: drop the dragged icon. Returns the new pin list if it changed
    /// (the caller saves it).
    pub fn end_drag(&mut self) -> Option<Vec<Section>> {
        let drag = self.drag.take()?;
        let before = self.sections.clone();
        // Where everything sits now (with the dropped tile at its spot) is what running apps
        // keep (arrange.rs) — taken before the rebuild below, which places them from it.
        self.remember_arrangement();
        let Some(i) = self
            .tiles
            .iter()
            .position(|g| g.app_id == drag.app_id && !g.leaving)
        else {
            // Its app closed mid-drag: nothing to drop.
            self.drag_icon = None;
            self.rebuild();
            return None;
        };
        let mut phase = Phase::Land;
        match drag.slot {
            Slot::Off => {
                if self.tiles[i].widget.is_some() {
                    // A widget has no app behind it: it just goes. (`leaving` tiles aren't
                    // saved, and the tile shrinks away like a closed app's.)
                    self.tiles[i].leaving = true;
                    self.sections_from_tiles();
                } else {
                    self.remove_pin(&drag.app_id);
                }
                self.forget_spot(&drag.app_id);
                phase = Phase::Poof;
            }
            // A running app's spot is in memory only (taken above): nothing to save.
            Slot::Home | Slot::Spot { .. } => {}
            Slot::Pin { .. } => {
                // (Only pins and widgets get here: see `drag_slot`.) The dragged tile already
                // sits at its slot (and in its section): the items are in list order.
                self.sections_from_tiles();
            }
        }
        if let Some(icon) = &mut self.drag_icon {
            icon.phase = phase;
            icon.app_id.clone_from(&self.tiles[i].app_id);
            if phase == Phase::Poof {
                icon.vanish.set_target(0.0);
                // The dust is an effect (off at effect level none); the icon shrinks away anyway.
                if crate::anim::fx::allows(theme::Preset::Subtle) {
                    self.poof.burst(icon.x.value(), icon.y.value());
                }
            }
        }
        self.rebuild();
        (self.sections != before).then(|| self.to_save())
    }

    /// The drag was interrupted (the mouse capture was taken away): put the icon back where
    /// it came from.
    pub fn cancel_drag(&mut self) {
        if let Some(drag) = &mut self.drag {
            drag.slot = drag.origin;
        }
        self.rebuild();
        self.end_drag();
    }

    /// While a pin or widget is dragged, give every empty section a drop slot (user, 4.4): an
    /// empty section takes no room and has no divider, so without this there's nowhere to drop
    /// into it. Part of `rebuild`; `reuse` hands back the slot tile from the last rebuild, so
    /// it keeps growing (or shrinks back if the section fills up). After the drop, no slots are
    /// added, so the old ones shrink away like closed apps — none show at rest.
    ///
    /// The section the dragged tile is over isn't empty (the gap is there), so its slot goes
    /// — the slot turns into the gap. A section the dragged tile just left gets one, so you
    /// can see you can put it back.
    pub(super) fn add_drop_slots(&mut self, reuse: &mut impl FnMut(&str) -> Option<Tile>) {
        let Some(drag) = &self.drag else {
            return;
        };
        let dragged = drag.app_id.clone();
        let dragged_in = match drag.slot {
            Slot::Pin { section, .. } | Slot::Spot { section, .. } => Some(section),
            // Off the dock, or not moved yet: where it was built (its saved section).
            _ => self
                .tiles
                .iter()
                .find(|t| t.app_id == dragged)
                .map(|t| t.section),
        };
        for s in 0..self.sections.len() {
            let empty = !self
                .tiles
                .iter()
                .any(|t| t.section == s && t.app_id != dragged);
            if !empty || dragged_in == Some(s) {
                continue;
            }
            // The left island's slot (6.7b): only where it fits left of the dock.
            if self.is_left(s) && !self.left_slot_fits() {
                continue;
            }
            let id = format!("slot:{s}");
            let mut slot = reuse(&id).unwrap_or_else(|| Tile::drop_slot(id));
            slot.section = s;
            // After every tile of the sections before it.
            let at = self
                .tiles
                .iter()
                .position(|t| t.section > s)
                .unwrap_or(self.tiles.len());
            self.tiles.insert(at, slot);
        }
    }

    /// During a drag, move the dragged icon (= the gap where it would land) to its slot.
    /// Part of `rebuild`, so window events mid-drag keep it there.
    pub(super) fn place_dragged(&mut self) {
        let Some(drag) = &self.drag else {
            return;
        };
        let (Slot::Pin { section, at: k } | Slot::Spot { section, at: k }) = drag.slot else {
            return; // Home and Off: it stays where the rebuild put it
        };
        let Some(d) = self
            .tiles
            .iter()
            .position(|g| g.app_id == drag.app_id && !g.leaving)
        else {
            return;
        };
        let dragged = drag.app_id.clone();
        let mut g = self.tiles.remove(d);
        g.section = section;
        // Before the k-th of the section's other tiles, or right after its last one, or
        // (none there yet) at the start of the section.
        let items: Vec<usize> = (0..self.tiles.len())
            .filter(|&i| self.tiles[i].in_place_of(section, &dragged))
            .collect();
        let at = match (items.get(k), items.last()) {
            (Some(&i), _) => i,
            (None, Some(&last)) => last + 1,
            (None, None) => self
                .tiles
                .iter()
                .position(|o| o.section >= section)
                .unwrap_or(self.tiles.len()),
        };
        self.tiles.insert(at, g);
    }

    /// Animate the lifted icon: fade while dragging, fly into its slot after a drop in the
    /// dock, shrink inside the dust after an unpin. Ends it once that's done. Returns true
    /// while it still needs frames.
    pub(super) fn step_drag_icon(&mut self, dt: f32) -> bool {
        let Some(icon) = &self.drag_icon else {
            return false;
        };
        // Landing: aim at the slot as it is now (it moves while the dock magnifies).
        let target = match icon.phase {
            Phase::Land => {
                let Some(target) = self.slot_center(&icon.app_id) else {
                    self.drag_icon = None; // its app is gone: nothing to land on
                    return true;
                };
                Some(target)
            }
            _ => None,
        };
        let poof_alive = self.poof.any();
        let Some(icon) = &mut self.drag_icon else {
            return false;
        };
        let mut moving = icon.opacity.step(dt);
        match icon.phase {
            Phase::Drag => {}
            Phase::Land => {
                if let Some((x, y, size)) = target {
                    icon.x.set_target(x);
                    icon.y.set_target(y);
                    icon.size.set_target(size);
                }
                moving |= icon.x.step(dt);
                moving |= icon.y.step(dt);
                moving |= icon.size.step(dt);
                if !moving {
                    // Landed: the dock draws the icon from now on — with a squash and a
                    // little dust (6.5).
                    let id = self.drag_icon.take().map(|icon| icon.app_id);
                    if let Some(id) = id {
                        self.landed(&id);
                    }
                    return true;
                }
            }
            Phase::Poof => {
                moving |= icon.vanish.step(dt);
                if !moving && !poof_alive {
                    self.drag_icon = None;
                    return true;
                }
                moving = true; // the dust is still settling
            }
        }
        moving
    }

    /// What the drag window should show this frame, if anything.
    pub fn ghost_view(&self) -> Option<ghost::View<'_>> {
        let icon = self.drag_icon.as_ref()?;
        // A dragged widget draws itself in the drag window (it has no icon picture).
        let widget = self
            .tiles
            .iter()
            .find(|t| t.app_id == icon.app_id)
            .and_then(|t| t.widget.as_ref())
            .zip(self.widget_fonts.as_ref())
            .map(|(w, fonts)| (&*w.live.widget, fonts));
        Some(ghost::View {
            widget,
            x: icon.x.value(),
            y: icon.y.value(),
            size: icon.size.value() * icon.vanish.value().max(0.0),
            opacity: icon.opacity.value(),
            puffs: &self.poof,
        })
    }
}

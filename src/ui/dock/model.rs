//! What's in the dock: sections, pins and widgets from the config, windows from the tracker,
//! turned into tiles (`rebuild`), and their animations pointed at the new state (`set_targets`,
//! `tick`). Also the dock's side of the widget scheduler (`update_widgets`).

use super::*;

impl Dock {
    /// The sections and their pins (from the config). There's always at least one, plus the
    /// left island last (6.7b, see `order_sections`).
    pub fn set_sections(&mut self, mut sections: Vec<Section>) {
        Self::order_sections(&mut sections);
        self.sections = sections;
    }

    /// New sections from an edited config (4.5): everything slides / grows / shrinks to the
    /// new layout, like after a drag. Tiles that stay keep their icons and widget state.
    pub fn replace_sections(&mut self, mut sections: Vec<Section>) -> Change {
        Self::order_sections(&mut sections);
        self.follow_sections(&sections);
        self.sections = sections;
        self.rebuild()
    }

    /// The section that gets unpinned open apps: the one marked `running`, else the first.
    pub(super) fn running_section(&self) -> usize {
        self.sections.iter().position(|s| s.running).unwrap_or(0)
    }

    /// Every pin, in dock order. (Only `pin_from_running` needs it, outside tests.)
    #[cfg(not(test))]
    pub(super) fn all_pins(&self) -> Vec<Pin> {
        self.sections
            .iter()
            .flat_map(Section::pins)
            .cloned()
            .collect()
    }

    /// Re-derive each section's items from the tiles' order (after a drag or a pin).
    pub(super) fn sections_from_tiles(&mut self) {
        for (s, section) in self.sections.iter_mut().enumerate() {
            // Items this version can't read have no tile: keep them (at the section's end)
            // so saving doesn't delete them.
            let unreadable: Vec<Item> = section
                .items
                .iter()
                .filter(|item| matches!(item, Item::Other(_)))
                .cloned()
                .collect();
            section.items = self
                .tiles
                .iter()
                .filter(|g| g.section == s && !g.leaving)
                .filter_map(|g| match (&g.pin, &g.widget) {
                    (Some(pin), _) => Some(Item::App(pin.clone())),
                    (None, Some(w)) => Some(Item::Widget(w.item.clone())),
                    (None, None) => None, // a running app: not saved
                })
                .collect();
            section.items.extend(unreadable);
        }
    }

    /// Update the widgets that are due (see `widgets::run_due`). Returns whether one changed
    /// what it shows (→ draw a frame) and when the next is due (`None` = no widgets).
    pub fn update_widgets(
        &mut self,
        now: std::time::Instant,
    ) -> (bool, Option<std::time::Instant>) {
        let live = self
            .tiles
            .iter_mut()
            .filter(|t| !t.hidden()) // folded away: nobody sees it, so don't update it
            .filter_map(|t| t.widget.as_mut().map(|w| &mut w.live));
        let (mut changed, next) = widgets::run_due(live, now);
        // A widget raising an alarm (6.7: CPU flat out) gets its emote.
        for t in &mut self.tiles {
            if let Some(w) = t.widget.as_mut()
                && w.live.widget.take_alarm()
                && !t.hidden()
            {
                let anchor = super::effects::anchor_of(&t.app_id);
                self.fx_events.push((anchor, DockFx::Spike));
                changed = true; // a frame, so the effect gets played
            }
        }
        (changed, next)
    }

    /// Windows says devices changed: widgets that care re-read within `soon` (devices
    /// change in bursts — one read for the whole burst). Returns whether any cares.
    pub fn devices_changed(&mut self, soon: std::time::Instant) -> bool {
        self.widgets_due_by(soon, |w| w.on_device_change())
    }

    /// Something called `widgets::wake()`: widgets that listen re-read by `now` (5.6).
    /// Returns whether any listens.
    pub fn widgets_woken(&mut self, now: std::time::Instant) -> bool {
        self.widgets_due_by(now, |w| w.on_wake())
    }

    /// Widgets for which `cares` says yes update by `at`. Returns whether there were any.
    fn widgets_due_by(
        &mut self,
        at: std::time::Instant,
        cares: impl Fn(&dyn widgets::Widget) -> bool,
    ) -> bool {
        let mut any = false;
        for t in &mut self.tiles {
            if let Some(w) = t.widget.as_mut().filter(|w| cares(&*w.live.widget)) {
                w.live.due_by(at);
                any = true;
            }
        }
        any
    }

    /// The theme changed (6.1): the Search pill's and the widgets' fonts are re-made with
    /// its font on the next paint. (Colours and corners are read while painting, and cached
    /// drawings notice the theme's new stamp by themselves.)
    pub fn theme_changed(&mut self) {
        self.search_font = None;
        self.widget_fonts = None;
    }

    /// What's typed into Windows' Search box now (6.2). Returns true if the pill changed.
    pub fn set_search_text(&mut self, text: String) -> bool {
        if text == self.search_text {
            return false;
        }
        self.search_text = text;
        self.search_rev = self.search_rev.wrapping_add(1);
        true
    }

    pub fn set_magnification(&mut self, magnification: f32) {
        let (lo, hi) = MAGNIFICATION_RANGE;
        // `clamp` would panic on NaN (e.g. `nan` in the config); `max/min` just ignore it.
        self.magnification = magnification.max(lo).min(hi);
    }

    /// The drawing surface's size (logical px). Call before `tick`.
    pub fn set_surface(&mut self, size: D2D_SIZE_F) {
        self.surface = (size.width, size.height);
    }

    /// Take the tracker's latest window list and focus, and rebuild the icons from them.
    pub fn update(&mut self, tracker: &Tracker) -> Change {
        // `clone_from` reuses our Vec's memory instead of allocating a new one.
        self.windows.clone_from(&tracker.windows);
        self.foreground = tracker.foreground;
        let start_changed =
            std::mem::replace(&mut self.start_open, tracker.start_open) != tracker.start_open;
        self.start_pill.set_target(if tracker.start_open {
            PILL_FOCUSED_WIDTH
        } else {
            0.0
        });
        match self.rebuild() {
            Change::None if start_changed => Change::Repaint,
            change => change,
        }
    }

    /// Rebuild the tile list (pins and widgets, then running apps) and note which app has
    /// focus.
    pub(super) fn rebuild(&mut self) -> Change {
        // (app, running?) per icon, to tell what kind of change happened.
        let snapshot = |tiles: &[Tile]| -> Vec<(String, bool)> {
            tiles
                .iter()
                .map(|g| (g.app_id.clone(), !g.windows.is_empty()))
                .collect()
        };
        let before = snapshot(&self.tiles);
        // Which windows each icon had, to see which opened and closed (6.5). Not on the first
        // update: the windows already open then aren't opening.
        let had = self.started.then(|| self.window_snapshot());
        // Where each icon sat, to slide the ones that change places (below): in bar
        // coordinates, and whether it was on the left island (6.7b).
        let left_before = self.left_section();
        let ox_before = self.bar_origin().0;
        let rest_before: Vec<(String, f32, bool)> = self
            .tiles
            .iter()
            .map(|g| (g.app_id.clone(), g.rest_left, g.section == left_before))
            .collect();
        // `mem::take` moves the tiles out (leaving an empty Vec) so we can rebuild the list
        // while still reusing the old entries (and their loaded icons). Each keeps its old
        // position, so a closing app can shrink away where it was.
        let mut old: Vec<(usize, Tile)> = std::mem::take(&mut self.tiles)
            .into_iter()
            .enumerate()
            .collect();
        let mut reuse = |app_id: &str| -> Option<Tile> {
            let i = old.iter().position(|(_, g)| g.app_id == app_id)?;
            let (_, mut g) = old.remove(i);
            g.windows.clear();
            g.leaving = false; // e.g. reopened while it was shrinking away: grows back
            Some(g)
        };

        // Pins and widgets, section by section.
        let mut widget_names: Vec<&str> = Vec::new(); // to number repeats: cpu, cpu#2, ...
        // Collapsed by the user (4.3) or folded for room (6.0).
        let folded: Vec<bool> = (0..self.sections.len())
            .map(|s| self.is_folded(s))
            .collect();
        for (s, section) in self.sections.iter().enumerate() {
            // A folded section starts with its folder tile (its items follow, folded). Not an
            // empty left island (6.7b): nothing to fold (a running app dragged there counts).
            let empty_left = s + 1 == self.sections.len()
                && section.items.is_empty()
                && !self.arranged.iter().any(|&(_, at)| at == s);
            if folded[s] && !empty_left {
                let id = format!("folder:{s}");
                let mut folder = reuse(&id).unwrap_or_else(|| Tile::folder(id));
                folder.section = s;
                self.tiles.push(folder);
            }
            for item in &section.items {
                let mut tile = match item {
                    Item::App(pin) => {
                        let app_id = pin_id(pin);
                        let mut tile = reuse(&app_id)
                            .unwrap_or_else(|| Tile::new(app_id, pin.exe.clone(), None));
                        tile.pin = Some(pin.clone());
                        tile
                    }
                    Item::Widget(w) => {
                        widget_names.push(&w.widget);
                        let n = widget_names.iter().filter(|&&n| n == w.widget).count();
                        let id = match n {
                            1 => format!("widget:{}", w.widget),
                            n => format!("widget:{}#{n}", w.widget),
                        };
                        // Reused, a widget keeps its state (e.g. the CPU's last reading).
                        reuse(&id).unwrap_or_else(|| Tile::widget(id, w))
                    }
                    Item::Other(_) => continue, // unreadable: kept in the config, not shown
                };
                tile.section = s;
                self.tiles.push(tile);
            }
        }
        // Each window goes to its pin, else to a running app's icon (made on first sight).
        let home = self.running_section();
        let mut running: Vec<Tile> = Vec::new();
        for win in &self.windows {
            let owner = self
                .tiles
                .iter_mut()
                .chain(running.iter_mut())
                .find(|g| g.owns(win));
            if let Some(group) = owner {
                group.windows.push(win.hwnd);
                continue;
            }
            let mut group = reuse(&win.app_id)
                .unwrap_or_else(|| Tile::new(win.app_id.clone(), win.exe_path.clone(), None));
            group.pin = None;
            group.section = home;
            group.windows.push(win.hwnd);
            running.push(group);
        }
        // Running apps go at the end of their section, before the next section's pins.
        let at = self
            .tiles
            .iter()
            .position(|g| g.section > home)
            .unwrap_or(self.tiles.len());
        self.tiles.splice(at..at, running);
        self.arrange_running();
        self.add_drop_slots(&mut reuse);
        // Whatever is left in `old` belongs to apps that closed. They stay a moment to shrink
        // away (`leaving`), back at their old position; once fully shrunk, the next update
        // drops them — and their GPU icons are freed when `old` goes out of scope here. (Rust
        // frees things automatically when their owner ends — no manual cleanup.)
        for (at, mut g) in old {
            let gone = g.leaving && !g.presence.is_moving() && g.presence.value() <= 0.0;
            if gone || !self.started {
                continue;
            }
            g.leaving = true;
            g.bounce = None;
            g.pin = None;
            // Its windows are gone (only `reuse` clears them, and this one wasn't reused);
            // stale handles would keep its "running" pill showing after the icon is gone.
            g.windows.clear();
            g.last_active = None;
            // The left island's tiles come last (6.7b): a dock tile stays before them, one of
            // the island's among them.
            let left = self.left_section();
            let first_left = self
                .tiles
                .iter()
                .position(|t| t.section == left)
                .unwrap_or(self.tiles.len());
            let at = if g.section == left {
                at.clamp(first_left, self.tiles.len())
            } else {
                at.min(first_left)
            };
            // Keep the sections in order: one that ends up among another section's icons
            // (its neighbours moved) joins them, so no stray divider appears around it.
            let before = at.checked_sub(1).map(|i| self.tiles[i].section);
            let after = self.tiles.get(at).map(|n| n.section);
            g.section = g
                .section
                .max(before.unwrap_or(0))
                .min(after.unwrap_or(usize::MAX));
            self.tiles.insert(at, g);
        }
        self.place_dragged();
        if let Some(had) = &had {
            self.note_window_changes(had);
        }
        // Everything in a collapsed section folds away behind its folder tile (4.3) —
        // including running apps that landed there and a pin dragged into it.
        for g in &mut self.tiles {
            let collapsed = folded.get(g.section).copied().unwrap_or(false);
            g.folded = collapsed && g.folder.is_none();
        }

        // Forget a "last used" window that has closed while the app kept running: clicking
        // the icon would bring back a window that no longer exists — nothing happened (found
        // 2026-11-30: closed one VS Code window, the other one, minimized, never came back).
        for g in &mut self.tiles {
            if g.last_active.is_some_and(|h| !g.windows.contains(&h)) {
                g.last_active = None;
            }
        }
        let focused_before = self.focused;
        let foreground = self.foreground;
        self.focused = foreground.and_then(|fg| {
            let i = self.tiles.iter().position(|g| g.windows.contains(&fg))?;
            self.tiles[i].last_active = Some(fg);
            Some(i)
        });
        // Attention ends once the window has the focus (like Windows: clicking it, Alt+Tab,
        // anything) or is gone.
        let (windows, fg) = (&self.windows, self.foreground);
        let wants = |h: &HWND| Some(*h) != fg && windows.iter().any(|w| w.hwnd == *h);
        self.attention.retain(wants);
        self.flash_off.retain(wants);
        // A bouncing app has answered once it has a new window, or (apps that reuse their
        // open window, e.g. Shift+click on Discord) once it takes focus.
        let focused = self.focused;
        for (i, g) in self.tiles.iter_mut().enumerate() {
            if let Some(b) = &mut g.bounce
                && (g.windows.len() > b.windows_at_start
                    || (focused == Some(i) && !b.focused_at_start))
            {
                b.done = true;
                b.answered = true;
            }
        }
        self.set_targets();
        self.place(); // hit-tests before the next frame must see the new icon list

        // Slide icons that changed places. Their rest spot jumped to the new place; nudging
        // `shift` by the jump puts them back where they were drawn, and the spring glides
        // them over. (Animators call this trick "FLIP".) Opening/closing apps doesn't move
        // anyone's rest spot at this instant — new icons start at zero width and closing
        // ones stay in place — so only real reorders slide.
        //
        // The dock's tiles compare in bar coordinates: when the dock re-centres, they move
        // with it, they don't slide along it. The left island's stay put on screen while the
        // dock moves (6.7b), and a tile changing islands really travels: those compare on
        // screen.
        let mut slid = false;
        let (left, ox) = (self.left_section(), self.bar_origin().0);
        for g in &mut self.tiles {
            let found = rest_before.iter().find(|(id, _, _)| *id == g.app_id);
            if let Some(&(_, was, was_left)) = found {
                let on_left = g.section == left;
                let jump = if on_left || was_left {
                    (was + ox_before) - (g.rest_left + ox)
                } else {
                    was - g.rest_left
                };
                if jump.abs() > 0.01 {
                    g.shift.nudge(jump);
                    slid = true;
                }
            }
        }
        if slid {
            self.place();
        }

        let after = snapshot(&self.tiles);
        let same_icons = after
            .iter()
            .map(|(id, _)| id)
            .eq(before.iter().map(|(id, _)| id));
        let change = if !same_icons {
            self.hovered = None; // icons moved under the mouse; the next mouse move fixes it
            Change::Relayout
        } else if after != before
            || self.focused != focused_before
            // (A puff to play: a second window opening changes nothing else that's drawn.)
            || !self.fx_events.is_empty()
        {
            Change::Repaint
        } else {
            Change::None
        };
        // Tiles came or went: maybe sections must fold for room, or can open again (6.0).
        // Once more with the new folding — that pass decides the same, so it stops there.
        if !self.refitting && self.refit() {
            self.refitting = true;
            self.rebuild();
            self.refitting = false;
            return Change::Relayout;
        }
        change
    }

    /// Point every animation at where things should end up now. The first time, jump there.
    pub(super) fn set_targets(&mut self) {
        let animate = self.started;
        self.started = true;
        // A pin dragged off the dock gives up its slot (the gap closes) until it comes back.
        let off = self
            .drag
            .as_ref()
            .filter(|d| d.slot == Slot::Off)
            .map(|d| d.app_id.as_str());
        // A folder tile stands in for its section's folded apps: running pill if one runs,
        // focused if one has the focus, amber if one wants attention. Per section:
        // (running, focused, alert).
        let mut inside = vec![(false, false, false); self.sections.len()];
        for (i, g) in self.tiles.iter().enumerate() {
            if let Some(s) = inside.get_mut(g.section).filter(|_| g.folded && !g.leaving) {
                s.0 |= !g.windows.is_empty();
                s.1 |= self.focused == Some(i);
                s.2 |= g.windows.iter().any(|w| self.attention.contains(w));
            }
        }
        for (i, g) in self.tiles.iter_mut().enumerate() {
            // New icons start at presence 0 (`Tile::new`), so they grow in.
            let target = if g.leaving || g.folded || off == Some(g.app_id.as_str()) {
                0.0
            } else {
                1.0
            };
            g.presence.set_target(target);
            g.pop.set_target(target);
            if !animate {
                g.presence.snap(target);
                g.pop.snap(target);
            }
            let (running, focused, alert) = if g.folder.is_some() {
                inside.get(g.section).copied().unwrap_or_default()
            } else if g.folded {
                (false, false, false) // its folder shows it
            } else {
                (
                    !g.windows.is_empty(),
                    self.focused == Some(i),
                    g.windows.iter().any(|w| self.attention.contains(w)),
                )
            };
            // Wants attention: the long pill (in amber, see `paint`), like a focused app's.
            let pill = match (running, focused || alert) {
                (false, _) => 0.0,
                (true, false) => PILL_RUNNING_WIDTH,
                (true, true) => PILL_FOCUSED_WIDTH,
            };
            g.pill_width.set_target(pill);
            g.pill_focus.set_target(if focused { 1.0 } else { 0.0 });
            g.alert.set_target(if alert { 1.0 } else { 0.0 });
            if !alert {
                g.pulse = None;
            }
            if !animate {
                g.pill_width.snap(pill);
                g.pill_focus.snap(g.pill_focus.target());
            }
        }
    }

    /// Advance every animation by `dt` seconds. Returns true while anything is still moving
    /// (the frame loop keeps drawing until this says false).
    pub fn tick(&mut self, dt: f32) -> bool {
        // `|=` (not `||`) so every animation steps, even after one reports "moving".
        let mut moving = self.magnify.step(dt);
        moving |= self.start_pill.step(dt);
        moving |= self.start_hover.step(dt);
        moving |= self.search_hover.step(dt);
        moving |= self.start_squash.step(dt);
        moving |= self.search_squash.step(dt);
        for g in &mut self.tiles {
            moving |= g.squash.step(dt);
            moving |= g.presence.step(dt);
            moving |= g.pop.step(dt);
            moving |= g.shift.step(dt);
            if let Some(b) = &mut g.bounce {
                if b.step(dt) {
                    moving = true;
                } else {
                    // Landed. No answer (time ran out, or Windows refused the launch): a
                    // sweat drop instead of the launch's dust (6.7).
                    let gave_up = b.failed || !b.answered;
                    g.bounce = None;
                    // With a little squash and dust (6.5): its window opened (or it gave up).
                    if crate::anim::fx::allows(theme::Preset::Subtle) {
                        g.squash.land();
                    }
                    let anchor = super::effects::anchor_of(&g.app_id);
                    let kind = if gave_up {
                        DockFx::GaveUp
                    } else {
                        DockFx::Launched
                    };
                    self.fx_events.push((anchor, kind));
                    g.launched_at = None; // (its window opened while it bounced, or it gave up)
                }
            }
            moving |= g.pill_width.step(dt);
            moving |= g.pill_focus.step(dt);
            moving |= g.hover.step(dt);
            moving |= g.alert.step(dt);
            if let Some(t) = &mut g.pulse {
                *t += dt;
                if *t < ALERT_PULSES * ALERT_PULSE_PERIOD {
                    moving = true;
                } else {
                    g.pulse = None; // steady from here on: no more frames
                }
            }
        }
        self.place();
        // Note: the pointer moving isn't an "animation" — each mouse move asks for one frame
        // itself (app/mouse.rs), so a still mouse over the dock costs nothing.
        moving |= self.puffs.step(dt);
        moving |= self.kick_up_puffs(dt);
        moving |= self.poof.step(dt);
        moving |= self.step_drag_icon(dt);
        moving
    }

    /// Hover trail: if the pointer swept fast enough since the last frame, drop puffs along
    /// the way, one per `TRAIL_STEP` px, just behind it. Returns whether any were added.
    pub(super) fn kick_up_puffs(&mut self, dt: f32) -> bool {
        let now = (self.inside && self.trail).then_some(self.pointer);
        let y = self.bar_origin().1 + dust::TRAIL_Y;
        self.sweep.kick(now, dt, y, &mut self.puffs)
    }

    /// Switch the hover trail on or off (setting, or Windows' "Animation effects" off).
    pub fn set_trail(&mut self, on: bool) {
        self.trail = on;
        if !on {
            self.puffs.clear();
        }
    }
}

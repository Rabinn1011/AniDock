//! What clicks and menus do: launch / focus / minimize / cycle, pin and unpin, and the facts
//! the right-click menu and the hover preview need.

use super::*;

impl Dock {
    /// We're about to launch the app at `index` (the click returned `Action::Launch`): start
    /// its bounce. Returns true if it started (needs frames).
    pub fn launching(&mut self, index: usize) -> bool {
        let focused = self.focused == Some(index);
        // Only apps bounce (a click on the CPU widget opens Task Manager — not *it*).
        let Some(g) = self
            .tiles
            .get_mut(index)
            .filter(|g| g.widget.is_none() && g.folder.is_none())
        else {
            return false;
        };
        g.launched_at = Some(std::time::Instant::now());
        match &mut g.bounce {
            // Clicked again mid-bounce: keep hopping (don't restart mid-air), reset the clock.
            Some(b) => {
                b.t %= BOUNCE_PERIOD;
                b.done = false;
                b.failed = false;
            }
            None => {
                g.bounce = Some(Bounce {
                    t: 0.0,
                    done: false,
                    windows_at_start: g.windows.len(),
                    focused_at_start: focused,
                    answered: false,
                    failed: false,
                })
            }
        }
        true
    }

    /// Windows refused to start the app we launched last (ShellExecute failed, 6.7): its
    /// bounce lands at the end of this hop, with a sweat drop. The newest launch still
    /// bouncing is the one (launches go out one click at a time).
    pub fn launch_failed(&mut self) {
        let newest = self
            .tiles
            .iter_mut()
            .filter(|g| g.bounce.is_some())
            .max_by_key(|g| g.launched_at);
        if let Some(b) = newest.and_then(|g| g.bounce.as_mut()) {
            b.done = true;
            b.failed = true;
        }
    }

    /// The icon at `index` was clicked. Behaves like the Windows taskbar:
    ///  - not running, or `new_instance` (Shift+click) → launch it
    ///  - a window wants attention → bring that one (3.10)
    ///  - app not focused          → bring back its most recently used window
    ///  - focused, one window      → minimize it
    ///  - focused, several windows → focus the next one (cycle)
    ///
    /// A widget does its own thing (`Widget::click`); a folder opens its section, which isn't
    /// an `Action` (see `expand`), so `None` here.
    ///
    /// Only decides; the caller performs the returned action (see `winops::Action`).
    pub fn click(&self, index: usize, new_instance: bool) -> Option<Action> {
        self.click_at(index, new_instance, None)
    }

    /// Is the tile at `index` a widget?
    /// The id of the tile at `index` (an app's, or a widget's key).
    pub fn tile_id(&self, index: usize) -> Option<String> {
        self.tiles.get(index).map(|t| t.app_id.clone())
    }

    pub fn is_widget(&self, index: usize) -> bool {
        self.tiles.get(index).is_some_and(|t| t.widget.is_some())
    }

    /// The scroll wheel turned `notches` over the tile at `index` (positive = up). Only widgets
    /// that take it react (volume, 5.7). Returns whether it did something (→ redraw).
    pub fn scroll(&mut self, index: usize, notches: i32) -> bool {
        let tile = self.tiles.get_mut(index).filter(|t| !t.leaving);
        tile.and_then(|t| t.widget.as_mut()).is_some_and(|w| {
            w.live.touch();
            w.live.widget.scroll(notches)
        })
    }

    /// `click`, knowing where: `x` = the mouse's x in window coordinates (`None` = not a mouse
    /// click, e.g. a menu item). Widgets with buttons need it (media, 5.6).
    pub fn click_at(&self, index: usize, new_instance: bool, x: Option<f32>) -> Option<Action> {
        let group = self.tiles.get(index)?;
        if let Some(w) = &group.widget {
            let width = w.live.widget.width();
            let local = x.zip(self.shown.get(index)).map_or(width / 2.0, |(x, p)| {
                // The widget is drawn centred on its place, scaled by size ÷ width (see
                // paint_widget): undo both.
                let centre = self.bar_origin().0 + p.left + p.size / 2.0;
                let scale = (p.size / width * p.pop).max(0.01);
                (x - centre) / scale + width / 2.0
            });
            // A click may flip what it shows (keep-awake on/off, play/pause): redraw it.
            w.live.touch();
            return w.live.widget.click(local);
        }
        if group.folder.is_some() {
            return None;
        }
        let first = match group.windows.first() {
            Some(&first) if !new_instance => first,
            _ => {
                let (target, args) = group.launch_target()?;
                return Some(Action::Launch { target, args });
            }
        };
        // One of its windows wants attention: that's the one you're after (newest first).
        if let Some(&wants) = self
            .attention
            .iter()
            .rev()
            .find(|h| group.windows.contains(h))
        {
            return Some(Action::Activate(wants));
        }
        if self.focused != Some(index) {
            return Some(Action::Activate(group.last_active.unwrap_or(first)));
        }
        let current = group.last_active.unwrap_or(first);
        if group.windows.len() == 1 {
            Some(Action::Minimize(current))
        } else {
            let at = group
                .windows
                .iter()
                .position(|&w| w == current)
                .unwrap_or(0);
            Some(Action::Activate(
                group.windows[(at + 1) % group.windows.len()],
            ))
        }
    }

    /// What the right-click menu (2.6) needs to know about the tile at `index`. `None` for
    /// one on its way out.
    pub fn menu_facts(&self, index: usize) -> Option<MenuFacts> {
        let g = self.tiles.get(index).filter(|g| !g.hidden())?;
        let (x, y, size) = self.slot_center(&g.app_id)?;
        // The menu opens above the tile's top edge. An icon is square, so that's centre − size
        // ÷ 2 — and it's under the mouse, so magnified: its menu sits a little above the bar.
        // A widget is wider than tall (its "size" is its width), so from its "size" its menu
        // would float a whole widget width above the dock (5.6). Its menu goes just above its
        // top as drawn under the mouse: 4 px taller than an icon, magnified like one (6.7c).
        let top = match &g.widget {
            Some(_) => self.widget_top(),
            None => y - size / 2.0,
        };
        let section = self.sections.get(g.section);
        Some(MenuFacts {
            app_id: g.app_id.clone(),
            app: g.widget.is_none() && g.folder.is_none(),
            widget: g.widget.is_some(),
            section: section.map_or_else(String::new, |s| s.name.clone()),
            collapsed: self.is_folded(g.section),
            can_expand: !self.auto_folded.contains(&g.section) || self.can_open(g.section),
            widget_fits: widgets::KNOWN
                .iter()
                .map(|(name, _)| self.fits_widget(g.section, widgets::new_width(name)))
                .collect(),
            section_at: g.section,
            sections: self.dock_sections().len(),
            left: self.is_left(g.section),
            can_split: self.can_split(index),
            graph: g.widget.as_ref().and_then(|w| w.live.widget.graph()),
            drive: g.widget.as_ref().and_then(|w| w.live.widget.drive()),
            windows: g.windows.clone(),
            pinned: g.pin.is_some(),
            can_launch: g.launch_target().is_some(),
            anchor: (x, top),
        })
    }

    /// What the hover preview (3.8) shows for `app_id`, if it's an app in the dock (widgets
    /// have no preview).
    pub fn preview_facts(&self, app_id: &str) -> Option<PreviewFacts> {
        // A folder or a divider: its section name(s) (4.3).
        if let Some(label) = self.section_label(app_id) {
            return Some(label);
        }
        // A widget: its own hover text, if it has one (5.14).
        if let Some(w) = self
            .tiles
            .iter()
            .find(|g| g.app_id == app_id && !g.hidden())
            .and_then(|g| g.widget.as_ref())
        {
            let name = w.live.widget.hover()?;
            let (x, _, _) = self.slot_center(app_id)?;
            return Some(PreviewFacts {
                name,
                windows: Vec::new(), // no windows = just the label
                pixels: None,
                x,
                // Above the widget, which stands taller than an icon (6.7c).
                bottom: self.preview_bottom().min(self.widget_top() - 8.0),
            });
        }
        let g = self
            .tiles
            .iter()
            .find(|g| g.app_id == app_id && !g.hidden() && g.widget.is_none())?;
        let (x, _, _) = self.slot_center(app_id)?;
        let title = |h: &HWND| {
            let w = self.windows.iter().find(|w| w.hwnd == *h);
            w.map_or_else(String::new, |w| w.title.clone())
        };
        // Pinned: the pin's name. Otherwise the program's file name, e.g. "notepad".
        let name = match &g.pin {
            Some(pin) => pin.name.clone(),
            None => {
                let file = g.exe_path.rsplit('\\').next().unwrap_or(&g.app_id);
                file.trim_end_matches(".exe").to_owned()
            }
        };
        Some(PreviewFacts {
            name,
            windows: g.windows.iter().map(|h| (*h, title(h))).collect(),
            pixels: g.pixels.clone(),
            x,
            bottom: self.preview_bottom(),
        })
    }

    /// A hovered widget's top edge (window coordinates): it stands `ICON + 4` above the icon
    /// row's floor and magnifies about it (6.7c).
    pub(super) fn widget_top(&self) -> f32 {
        let floor = self.bar_origin().1 + ICON_TOP + ICON;
        floor - (ICON + 4.0) * self.magnification.max(1.0)
    }

    /// Where a hover popup's bottom edge goes (window coordinates): icons grow upwards from
    /// their bottom edge, the most magnified one reaching `ICON * magnification` above it —
    /// 8 px above that, or above the bar.
    pub(super) fn preview_bottom(&self) -> f32 {
        let top = self.bar_origin().1;
        let icon_top = top + ICON_TOP + ICON - ICON * self.magnification;
        icon_top.min(top) - 8.0
    }

    /// The icon of `app_id` right now (by identity: indexes go stale while a menu is open).
    pub fn index_of(&self, app_id: &str) -> Option<usize> {
        self.tiles
            .iter()
            .position(|g| g.app_id == app_id && !g.leaving)
    }

    /// Pin the running app at `index` (menu "Pin to dock"): it slides to the end of its
    /// section's pins. Returns the new sections to save.
    pub fn pin(&mut self, index: usize) -> Option<Vec<Section>> {
        self.tiles
            .get(index)
            .filter(|g| !g.hidden() && !g.is_item() && g.folder.is_none())?;
        let pin = self.pin_from_running(index);
        // Take the pin's identity, so the rebuild keeps this icon (see `end_drag`).
        self.tiles[index].app_id = pin_id(&pin);
        self.tiles[index].pin = Some(pin.clone());
        let section = self.tiles[index].section.min(self.sections.len() - 1);
        self.sections[section].items.push(Item::App(pin));
        self.rebuild();
        Some(self.to_save())
    }

    /// Unpin the app at `index` (menu "Unpin from dock"): if it's running it slides over to
    /// the running apps, else it shrinks away. Returns the new sections to save.
    pub fn unpin(&mut self, index: usize) -> Option<Vec<Section>> {
        let id = self
            .tiles
            .get(index)
            .filter(|g| g.pin.is_some())?
            .app_id
            .clone();
        self.remove_pin(&id);
        self.rebuild();
        Some(self.to_save())
    }

    /// Take `app_id`'s pin out of whichever section has it.
    pub(super) fn remove_pin(&mut self, app_id: &str) {
        for section in &mut self.sections {
            section.items.retain(|item| match item {
                Item::App(pin) => pin_id(pin) != app_id,
                Item::Widget(_) | Item::Other(_) => true,
            });
        }
    }

    /// A pin for the running app at `index`. Prefers a shortcut left over from when it was
    /// pinned before (unpinning keeps it); else app ID + exe from its windows.
    pub(super) fn pin_from_running(&self, index: usize) -> Pin {
        let g = &self.tiles[index];
        let aumid = (!is_path_id(&g.app_id)).then(|| g.app_id.clone());
        // Not in unit tests: they must not read the real pins folder.
        #[cfg(not(test))]
        {
            let exe = g.exe_path.to_lowercase();
            let found = crate::apps::pins::find_shortcut(&self.all_pins(), |p| match &aumid {
                Some(id) => p.app_id == *id,
                None => !exe.is_empty() && pin_runs(p, &exe),
            });
            if let Some(pin) = found {
                return pin;
            }
        }
        let name = std::path::Path::new(&g.exe_path)
            .file_stem()
            .map_or_else(|| g.app_id.clone(), |s| s.to_string_lossy().into_owned());
        Pin {
            name,
            app_id: aumid.unwrap_or_default(),
            exe: g.exe_path.clone(),
            ..Default::default()
        }
    }
}

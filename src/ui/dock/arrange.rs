//! Where running, unpinned apps sit after you drag them (4.4b).
//!
//! Pins and widgets are saved in the config; running apps that aren't pinned are not (user,
//! 4.4: dragging never pins). Still, you can drag them anywhere — between pins, into another
//! section — and they stay there *while they're open*, like on Windows' taskbar. Close one
//! and its spot is forgotten: reopened, it shows up at the end of the running section again.
//!
//! How: at every drop, the dock remembers the order of all its tiles (`Dock::arranged`, in
//! memory only). On each rebuild, a remembered running app goes right after the nearest tile
//! that came before it last time and is still in that section — so pins and widgets added or
//! removed around it don't throw it off. Entries for tiles that are gone are dropped.
//!
//! Spots name their section by number. Sections moved in the dock renumber them
//! (sections.rs `renumber`); sections reordered in the config — Settings, or the file — are
//! matched by name (`follow_sections`; user, 2026-12-03: moving a section to the front in
//! Settings dragged the open apps along into it).

use super::*;

impl Dock {
    /// Remember the dock's current order (at a drop, before the dock rebuilds).
    pub(super) fn remember_arrangement(&mut self) {
        self.arranged = self
            .tiles
            .iter()
            .filter(|t| !t.leaving && !t.drop_slot)
            .map(|t| (t.app_id.clone(), t.section))
            .collect();
    }

    /// Forget `app_id`'s spot (e.g. it was just unpinned by dragging it off: it goes back to
    /// the end of the running section, like any running app).
    pub(super) fn forget_spot(&mut self, app_id: &str) {
        self.arranged.retain(|(id, _)| id != app_id);
    }

    /// New sections from the config: each remembered spot follows its section, found by name
    /// (same place first, else the only section with that name). A spot whose section was
    /// renamed, deleted or has a twin by the same name is forgotten: that app goes back to the
    /// running section, like a newly opened one.
    pub(super) fn follow_sections(&mut self, new: &[Section]) {
        let old = &self.sections;
        let find = |s: usize| -> Option<usize> {
            let name = &old.get(s)?.name;
            if new.get(s).is_some_and(|n| n.name == *name) {
                return Some(s);
            }
            let mut same = new.iter().enumerate().filter(|(_, n)| n.name == *name);
            match (same.next(), same.next()) {
                (Some((j, _)), None) => Some(j),
                _ => None,
            }
        };
        let moved: Vec<Option<usize>> = self.arranged.iter().map(|&(_, s)| find(s)).collect();
        let mut moved = moved.into_iter();
        self.arranged
            .retain_mut(|(_, s)| match moved.next().flatten() {
                Some(to) => {
                    *s = to;
                    true
                }
                None => false,
            });
    }

    /// Part of `rebuild`, after the running apps were added at the end of their section: move
    /// each remembered one back to its spot. Then forget whatever isn't in the dock any more
    /// (an app that closed loses its spot).
    pub(super) fn arrange_running(&mut self) {
        // Indices, not an iterator over `arranged`: the loop body changes `tiles`.
        for k in 0..self.arranged.len() {
            let (id, section) = &self.arranged[k];
            let section = *section;
            let running = |t: &Tile| {
                t.app_id == *id && t.pin.is_none() && t.widget.is_none() && t.folder.is_none()
            };
            if section >= self.sections.len() {
                continue; // its section was deleted: the default place
            }
            let Some(i) = self.tiles.iter().position(running) else {
                continue;
            };
            let mut tile = self.tiles.remove(i);
            tile.section = section;
            // Right after the nearest tile before it (last time) that's still in its section.
            let after = self.arranged[..k]
                .iter()
                .rev()
                .filter(|(_, s)| *s == section)
                .find_map(|(prev, _)| {
                    self.tiles
                        .iter()
                        .position(|t| t.app_id == *prev && t.section == section)
                });
            let at = match after {
                Some(p) => p + 1,
                // Nothing before it: the start of its section.
                None => self
                    .tiles
                    .iter()
                    .position(|t| t.section >= section)
                    .unwrap_or(self.tiles.len()),
            };
            self.tiles.insert(at, tile);
        }
        let tiles = &self.tiles;
        self.arranged
            .retain(|(id, _)| tiles.iter().any(|t| t.app_id == *id && !t.leaving));
    }
}

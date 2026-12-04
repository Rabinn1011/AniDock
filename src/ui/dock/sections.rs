//! Editing sections from a tile's right-click menu (4.4c, before the settings window):
//! add a widget, move a tile into a new section, rename / move / delete its section.
//!
//! Every edit changes `Dock::sections` (what's saved) and rebuilds the tiles from them, so
//! things slide to their new places the usual way. Tiles and the remembered spots of dragged
//! running apps (arrange.rs) carry *section indices*: when sections are inserted, swapped or
//! removed, `renumber` moves those along so nothing ends up in the wrong section.
//!
//! Rules (user, 4.4c): a new section starts with the tile you right-clicked in it (an empty
//! section would only show while dragging); deleting a section moves its pins and widgets
//! into the one on its left (the right one for the first section), so nothing is lost; the
//! last section can't be deleted. The left island (6.7b) is no ordinary section: it can be
//! collapsed and renamed, not moved, deleted or split.

use super::*;

/// Longest section name we keep (characters). The name shows in the hover label and menus.
pub const NAME_MAX: usize = 40;

impl Dock {
    /// Add the widget `name` (see `widgets::KNOWN`) to the section of the tile at `index`,
    /// right after it (after the section's pins and widgets if it's a running app or the
    /// folder). A collapsed section opens, so you see the new widget. Returns the sections to
    /// save.
    pub fn add_widget(&mut self, index: usize, name: &str) -> Option<Vec<Section>> {
        let t = self.tiles.get(index).filter(|t| !t.hidden())?;
        let s = t.section;
        let at = if t.is_item() {
            self.items_before(index) + 1
        } else {
            self.sections.get(s)?.items.len()
        };
        let section = self.sections.get_mut(s)?;
        let at = at.min(section.items.len());
        section
            .items
            .insert(at, Item::Widget(WidgetItem::new(name)));
        section.collapsed = false;
        if self.auto_folded.contains(&s) {
            self.opened = Some(s); // folded for room (6.0): show it, others fold instead
        }
        self.rebuild();
        Some(self.to_save())
    }

    /// Whether the tile at `index` could start a new section: not a folder, and not already
    /// alone in its section (that would leave an empty one behind, which you can't see or
    /// right-click).
    pub(super) fn can_split(&self, index: usize) -> bool {
        let Some(t) = self
            .tiles
            .get(index)
            .filter(|t| t.folder.is_none() && !self.is_left(t.section))
        else {
            return false;
        };
        self.tiles.iter().enumerate().any(|(i, o)| {
            i != index && o.section == t.section && !o.leaving && !o.drop_slot && o.folder.is_none()
        })
    }

    /// "Move to new section": a section called `name`, right after the tile's own, with the
    /// tile at `index` in it. A running app that isn't pinned moves too, but stays unpinned
    /// (its spot is remembered while it's open, as after a drag). Returns the sections to save.
    pub fn move_to_new_section(&mut self, index: usize, name: &str) -> Option<Vec<Section>> {
        if !self.can_split(index) || self.tiles[index].hidden() {
            return None;
        }
        let new = self.tiles[index].section + 1;
        self.sections.insert(
            new,
            Section {
                name: name.to_owned(),
                running: false,
                collapsed: false,
                items: Vec::new(),
                ..Default::default()
            },
        );
        self.renumber(|s| if s >= new { s + 1 } else { s });
        self.tiles[index].section = new;
        // The saved items follow the tiles (the moved pin or widget leaves its old section)...
        self.sections_from_tiles();
        // ...and a running app keeps its new spot (arrange.rs).
        self.remember_arrangement();
        self.rebuild();
        Some(self.to_save())
    }

    /// Rename the section of the tile at `index`. Returns the sections to save.
    pub fn rename_section(&mut self, index: usize, name: &str) -> Option<Vec<Section>> {
        let s = self.tiles.get(index).filter(|t| !t.hidden())?.section;
        self.sections.get_mut(s)?.name = name.to_owned();
        Some(self.to_save())
    }

    /// Swap the section of the tile at `index` with its neighbour: `left` or right. Returns
    /// the sections to save (`None` if it's already at that end).
    pub fn move_section(&mut self, index: usize, left: bool) -> Option<Vec<Section>> {
        let s = self.tiles.get(index).filter(|t| !t.hidden())?.section;
        let other = if left { s.checked_sub(1)? } else { s + 1 };
        // Neither the left island nor past it (it stays last).
        if self.is_left(s) || other >= self.left_section() {
            return None;
        }
        self.sections.swap(s, other);
        self.renumber(|x| match x {
            x if x == s => other,
            x if x == other => s,
            x => x,
        });
        // The rebuild lays the tiles out in the new section order; both sections slide over.
        self.rebuild();
        Some(self.to_save())
    }

    /// Delete the section of the tile at `index`: its pins and widgets join the section on its
    /// left (at the end), or for the first section the one on its right (at the start) — they
    /// stay where they are on screen, just without the divider. If it got the running apps,
    /// the other one gets them now. Returns the sections to save (`None` for the last one).
    pub fn delete_section(&mut self, index: usize) -> Option<Vec<Section>> {
        if self.dock_sections().len() < 2 {
            return None;
        }
        let s = self.tiles.get(index).filter(|t| !t.hidden())?.section;
        if self.is_left(s) {
            return None;
        }
        let gone = self.sections.remove(s);
        // Index of the neighbour now that `s` is out of the list.
        let into = s.saturating_sub(1);
        let target = &mut self.sections[into];
        if s == 0 {
            let rest = std::mem::take(&mut target.items);
            target.items = gone.items.into_iter().chain(rest).collect();
        } else {
            target.items.extend(gone.items);
        }
        target.running |= gone.running;
        self.renumber(|x| {
            if x > s {
                x - 1
            } else if x == s {
                into
            } else {
                x
            }
        });
        self.rebuild();
        Some(self.to_save())
    }

    /// "Remove widget" (user, after 8.4): the widget at `index` goes, as when it's dragged off
    /// the dock — it shrinks away (a `leaving` tile isn't saved). Returns the sections to save.
    pub fn remove_widget(&mut self, index: usize) -> Option<Vec<Section>> {
        let t = self.tiles.get_mut(index).filter(|t| t.widget.is_some())?;
        t.leaving = true;
        let id = t.app_id.clone();
        self.sections_from_tiles();
        self.forget_spot(&id);
        self.rebuild();
        Some(self.to_save())
    }

    /// "Show graph" on a CPU / RAM widget (5.3): switch its mini graph on or off. Saved with
    /// the widget (`graph = true`). Returns the sections to save.
    pub fn toggle_graph(&mut self, index: usize) -> Option<Vec<Section>> {
        let w = self.tiles.get_mut(index)?.widget.as_mut()?;
        let on = !w.live.widget.graph()?;
        w.live.widget.set_graph(on);
        w.live.touch();
        w.item.graph = on;
        self.sections_from_tiles();
        self.rebuild(); // its width changed: neighbours slide
        Some(self.to_save())
    }

    /// "Drive ▸ D:" on a disk widget (5.5): show that drive. Saved with the widget
    /// (`drive = "D"`); read right away. Returns the sections to save.
    pub fn set_drive(&mut self, index: usize, letter: &str) -> Option<Vec<Section>> {
        let w = self.tiles.get_mut(index)?.widget.as_mut()?;
        w.live.widget.drive()?;
        w.live.widget.set_drive(letter);
        w.live.touch();
        w.live.due_by(std::time::Instant::now());
        w.item.drive = letter.to_owned();
        self.sections_from_tiles();
        Some(self.to_save())
    }

    /// How many of the tile at `index`'s section's pins and widgets come before it.
    fn items_before(&self, index: usize) -> usize {
        let s = self.tiles[index].section;
        self.tiles[..index]
            .iter()
            .filter(|t| t.section == s && t.is_item() && !t.leaving)
            .count()
    }

    /// Sections were inserted / swapped / removed: section `s` is now `map(s)`. Moves the
    /// tiles and the remembered spots along. Folders and drop slots are named after their
    /// section (`folder:<s>`), so they're renamed too and the rebuild keeps them.
    fn renumber(&mut self, map: impl Fn(usize) -> usize) {
        for t in &mut self.tiles {
            t.section = map(t.section);
            if t.folder.is_some() {
                t.app_id = format!("folder:{}", t.section);
            } else if t.drop_slot {
                t.app_id = format!("slot:{}", t.section);
            }
        }
        for (_, s) in &mut self.arranged {
            *s = map(*s);
        }
    }
}

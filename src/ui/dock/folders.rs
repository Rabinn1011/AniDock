//! Collapsed sections (4.3): a section folds into one *folder tile* — a mini grid of its first
//! four icons — and opens again when that's clicked. Its tiles stay in the list (`folded`,
//! presence 0), so they shrink into the folder and grow back out of it, and keep their icons,
//! windows and widget state meanwhile. The folder stands in for them: their running / focused
//! pill and their attention glow show on it (see `set_targets`, `flash`).
//!
//! Also the section names on hover: over a folder, its section's name; over a divider, the
//! names on both sides ("Apps | Dev"), in the hover preview's label.
//!
//! **Folding for room (6.0, user's pick).** When the dock doesn't fit between the screen's left
//! edge and the status island even slid all the way left, sections fold into their folder
//! tiles by themselves, the last one first, until it fits — and open again once there's room.
//! That's runtime only (`auto_folded`, never saved). Clicking such a folder opens it
//! (`opened`) if it fits with the others folded — then they fold instead; if it doesn't, it
//! stays shut ("no room to open"). It's forgotten once everything fits again, or when open
//! apps leave no room for it after all.
//!
//! **The dock is full** (user, 6.0): "Add widget ▸" greys out each widget that wouldn't fit
//! even with every other section folded — so the dock never runs into the island by adding.
//! Open apps can't be refused; if they overflow it, folding is all there is.
//!
//! **The left island (6.7b)** gives way first: it folds into its folder when it doesn't fit
//! left of the dock; the dock's sections only fold for the room that folder needs.

use super::*;

impl Dock {
    /// Collapse or expand the section of the tile at `index` (its right-click menu). Returns
    /// the sections to save.
    pub fn toggle_section(&mut self, index: usize) -> Option<Vec<Section>> {
        let s = self.tiles.get(index).filter(|g| !g.hidden())?.section;
        // Folded for room (6.0): open it, fold others instead (nothing to save) — if that
        // makes room; otherwise nothing happens (its hover label says why).
        if self.auto_folded.contains(&s) {
            if !self.can_open(s) {
                return None;
            }
            self.opened = Some(s);
            self.rebuild();
            return Some(self.to_save());
        }
        if self.opened == Some(s) {
            self.opened = None; // collapsed by hand now: no longer held open
        }
        let section = self.sections.get_mut(s)?;
        section.collapsed = !section.collapsed;
        self.rebuild();
        Some(self.to_save())
    }

    /// A click on the tile at `index`: if it's a folder, open its section and return the
    /// sections to save. `None` (nothing done) for any other tile.
    pub fn expand(&mut self, index: usize) -> Option<Vec<Section>> {
        self.tiles
            .get(index)
            .filter(|g| g.folder.is_some() && !g.leaving)?;
        self.toggle_section(index)
    }

    /// What the mouse at `x` (window coordinates) is over, for the hover preview: a tile's
    /// id, or `divider:<section after it>` in the gap between two sections.
    pub fn hover_key(&self, x: f32) -> Option<String> {
        if let Some(i) = self.hit_test(x) {
            return Some(self.tiles[i].app_id.clone());
        }
        let s = self.divider_at(x - self.bar_origin().0)?;
        Some(format!("divider:{s}"))
    }

    /// The divider at `x` (bar coordinates), as the section that starts after it. It owns
    /// the gap between the two sections' icons (the icons own half a spacing each side).
    pub(super) fn divider_at(&self, x: f32) -> Option<usize> {
        self.dividers.iter().find_map(|&(i, _)| {
            let line = self.divider_x(i)?;
            ((x - line).abs() <= DIVIDER / 2.0 + 0.5).then(|| self.tiles[i].section)
        })
    }

    /// Where the divider before tile `i` is drawn (bar coordinates): the middle of the gap
    /// between the last tile before it that takes room and the first after it that does.
    /// (Tiles with no room — folded, or fully shrunk — sit inside the gap with zero width;
    /// measuring from those put the line off-centre.)
    pub(super) fn divider_x(&self, i: usize) -> Option<f32> {
        let takes_room = |t: &Tile| t.presence() > 0.0;
        let prev = self.tiles[..i].iter().rposition(takes_room)?;
        let next = i + self.tiles[i..].iter().position(takes_room)?;
        let (prev, next) = (self.shown.get(prev)?, self.shown.get(next)?);
        Some((prev.left + prev.size + next.left) / 2.0)
    }

    /// The hover label for a folder (`folder:<s>`: its section's name) or a divider
    /// (`divider:<s>`: the names on both sides). `None` for anything else.
    pub(super) fn section_label(&self, key: &str) -> Option<PreviewFacts> {
        let name = |s: usize| self.sections.get(s).map(|s| s.name.as_str());
        let (name, x) = if key.starts_with("folder:") {
            let g = self.tiles.iter().find(|g| g.app_id == key && !g.leaving)?;
            let (x, _, _) = self.slot_center(key)?;
            let name = name(g.section)?;
            let shut = self.auto_folded.contains(&g.section) && !self.can_open(g.section);
            let label = if shut {
                format!("{name}  ·  no room to open")
            } else {
                name.to_owned()
            };
            (label, x)
        } else {
            let s: usize = key.strip_prefix("divider:")?.parse().ok()?;
            let i = self
                .dividers
                .iter()
                .map(|&(i, _)| i)
                .find(|&i| self.tiles[i].section == s)?;
            let before = name(self.tiles[i - 1].section)?;
            (
                format!("{before}  |  {}", name(s)?),
                self.bar_origin().0 + self.divider_x(i)?,
            )
        };
        Some(PreviewFacts {
            name,
            windows: Vec::new(), // no windows = just the name label
            pixels: None,
            x,
            bottom: self.preview_bottom(),
        })
    }

    /// Is section `s` folded into its folder tile: collapsed by the user (4.3) or for room
    /// (6.0)?
    pub(super) fn is_folded(&self, s: usize) -> bool {
        self.sections.get(s).is_some_and(|x| x.collapsed) || self.auto_folded.contains(&s)
    }

    /// Re-decide which sections fold for room. Returns whether that changed (→ rebuild).
    pub(super) fn refit(&mut self) -> bool {
        // Everything fits open: a section held open by a click is forgotten again.
        if self.opened.is_some() && self.width_folding(&[]).is_some_and(|w| w <= self.room()) {
            self.opened = None;
        }
        let mut wanted = self.sections_to_fold();
        // Held open, but open apps have since taken the room: let go, fold as usual.
        let fits = |fold: &[usize]| self.width_folding(fold).is_none_or(|w| w <= self.room());
        if self.opened.is_some() && !fits(&wanted) {
            self.opened = None;
            wanted = self.sections_to_fold();
        }
        // The left island folds when it doesn't fit open left of the dock as it'll be.
        let left = self.left_section();
        let dock_width = self.width_folding(&wanted).unwrap_or(self.rest_width);
        if !self.sections[left].collapsed && !self.left_fits(dock_width, 0.0) {
            wanted.push(left);
        }
        if wanted == self.auto_folded {
            return false;
        }
        self.auto_folded = wanted;
        self.refolded = true;
        true
    }

    /// Did sections fold or open by themselves since the last call? Then widgets may have
    /// come into view: the app re-runs the widget scheduler (it only arms a timer for widgets
    /// that can be seen).
    pub fn take_refolded(&mut self) -> bool {
        std::mem::take(&mut self.refolded)
    }

    /// The width the dock may take: from the screen's left edge margin to the island's gap
    /// (unlimited without an island).
    fn room(&self) -> f32 {
        self.right_limit
            .map_or(f32::INFINITY, |limit| limit - self.dock_min_left())
    }

    /// The fewest sections, from the last one backwards, to fold so the dock fits. Only ones
    /// that would get narrower (a folder is one icon wide), not the user's collapsed ones
    /// (already folded) nor the one held open by a click.
    fn sections_to_fold(&self) -> Vec<usize> {
        let mut fold = Vec::new();
        let room = self.room();
        for s in self.dock_sections().rev() {
            if self.width_folding(&fold).is_none_or(|w| w <= room) {
                break;
            }
            let held = self.opened == Some(s) || self.sections[s].collapsed;
            if !held && self.section_width(s) > ICON + SPACING {
                fold.push(s);
            }
        }
        fold
    }

    /// Section `s`'s tiles' width when open, at their final size (rest layout, slot each).
    fn section_width(&self, s: usize) -> f32 {
        self.tiles
            .iter()
            .filter(|g| g.section == s && g.folder.is_none() && !g.leaving)
            .map(|g| g.width() + SPACING)
            .sum()
    }

    /// The dock's rest width (as `place` computes it, at final sizes) with the user's
    /// collapsed sections and `fold` folded. `None` before the dock knows its tiles.
    fn width_folding(&self, fold: &[usize]) -> Option<f32> {
        self.width_with(
            |s| self.sections[s].collapsed || fold.contains(&s),
            (0, 0.0),
        )
    }

    /// The dock's rest width with the sections `folded` says folded, and `extra` = (section,
    /// width) more in a section (a widget about to be added; that section counts as open).
    fn width_with(&self, folded: impl Fn(usize) -> bool, extra: (usize, f32)) -> Option<f32> {
        let mut width = SIDE_PAD * 2.0 + SLOT + SEARCH_W;
        let mut runs = 0; // sections that take room: one divider between each two
        for s in self.dock_sections() {
            let open = self.section_width(s) + if extra.0 == s { extra.1 } else { 0.0 };
            if folded(s) {
                width += ICON + SPACING;
            } else if open > 0.0 {
                width += open;
            } else {
                continue;
            }
            runs += 1;
        }
        (runs > 0).then_some(width + DIVIDER * (runs - 1) as f32)
    }

    /// Would section `s` fit open, with every other section that can fold folded?
    pub(super) fn can_open(&self, s: usize) -> bool {
        self.fits_with_open(s, 0.0)
    }

    /// Would a new widget `width` wide fit in section `s` ("Add widget ▸", 6.0)? Counting
    /// that section open (adding opens it) and every other section that can fold folded.
    pub(super) fn fits_widget(&self, s: usize, width: f32) -> bool {
        self.fits_with_open(s, width + SPACING)
    }

    fn fits_with_open(&self, s: usize, extra: f32) -> bool {
        if self.is_left(s) {
            // Next to the dock as it is now (the dock comes first, 6.7b).
            let dock_width = self
                .width_folding(&self.auto_folded)
                .unwrap_or(self.rest_width);
            return self.left_fits(dock_width, extra);
        }
        let foldable =
            |t: usize| self.sections[t].collapsed || self.section_width(t) > ICON + SPACING;
        let folded = |t: usize| t != s && foldable(t);
        self.width_with(folded, (s, extra))
            .is_none_or(|w| w <= self.room())
    }

    /// Before painting: each folder's pictures = the first four tiles of its section (icons;
    /// `None` for widgets and icon-less apps). Their icons are loaded by then (`load_icons`).
    pub(super) fn fill_folders(&mut self) {
        for f in 0..self.tiles.len() {
            if self.tiles[f].folder.is_none() || self.tiles[f].leaving {
                continue;
            }
            let section = self.tiles[f].section;
            let minis: Vec<Option<ID2D1Bitmap1>> = self
                .tiles
                .iter()
                .filter(|g| g.section == section && g.folded && !g.leaving)
                .take(4)
                .map(|g| g.icon.clone()) // a COM pointer: cloning just adds a reference
                .collect();
            if let Some(folder) = &mut self.tiles[f].folder {
                folder.minis = minis;
            }
        }
    }
}

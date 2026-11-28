//! Collapsed sections (4.3): a section folds into one *folder tile* — a mini grid of its first
//! four icons — and opens again when that's clicked. Its tiles stay in the list (`folded`,
//! presence 0), so they shrink into the folder and grow back out of it, and keep their icons,
//! windows and widget state meanwhile. The folder stands in for them: their running / focused
//! pill and their attention glow show on it (see `set_targets`, `flash`).
//!
//! Also the section names on hover: over a folder, its section's name; over a divider, the
//! names on both sides ("Apps | Dev"), in the hover preview's label.

use super::*;

impl Dock {
    /// Collapse or expand the section of the tile at `index` (its right-click menu). Returns
    /// the sections to save.
    pub fn toggle_section(&mut self, index: usize) -> Option<Vec<Section>> {
        let s = self.tiles.get(index).filter(|g| !g.hidden())?.section;
        let section = self.sections.get_mut(s)?;
        section.collapsed = !section.collapsed;
        self.rebuild();
        Some(self.sections.clone())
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
            (name(g.section)?.to_owned(), x)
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

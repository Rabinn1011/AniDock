//! Where the dock's anime effects go (6.3+, anim/fx). The app plays them (one player for the
//! dock and the status island); the dock says where: a clicked tile, Start, the Search pill —
//! and, every frame, where that thing is now, so an effect follows an icon that is still
//! magnifying, sliding or bouncing.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::anim::fx::Anchor;

/// Where an effect plays: what it's anchored to, where that is now (surface coordinates),
/// and how big the effect is there (1 = an app icon).
pub type FxSpot = (Anchor, (f32, f32), f32);

/// Effect sizes: app icons get the full effect; wider or smaller things a smaller one.
const APP_FX: f32 = 1.0;
const WIDGET_FX: f32 = 0.8;
const BUTTON_FX: f32 = 0.75;

impl Dock {
    /// The tile at `index` was clicked: where its click effect plays.
    pub fn fx_spot(&self, index: usize) -> Option<FxSpot> {
        let tile = self
            .tiles
            .get(index)
            .filter(|t| !t.drop_slot && !t.folded && !t.leaving)?;
        let anchor = anchor_of(&tile.app_id);
        let scale = if tile.widget.is_some() {
            WIDGET_FX
        } else {
            APP_FX
        };
        Some((anchor, self.locate_fx(anchor)?, scale))
    }

    /// The Start button (`start`) or the Search pill was clicked: where its effect plays.
    pub fn shell_fx_spot(&self, start: bool) -> Option<FxSpot> {
        let anchor = anchor_of(if start { START } else { SEARCH });
        Some((anchor, self.locate_fx(anchor)?, BUTTON_FX))
    }

    /// Where the thing `anchor` names is drawn now: its middle (surface coordinates). `None`
    /// = not the dock's, or gone.
    pub fn locate_fx(&self, anchor: Anchor) -> Option<(f32, f32)> {
        let (ox, oy) = self.bar_origin();
        let middle = ICON_TOP + ICON / 2.0;
        if anchor == anchor_of(START) {
            let s = &self.start;
            return Some((ox + s.left + s.size / 2.0, oy + middle));
        }
        if anchor == anchor_of(SEARCH) {
            return Some((ox + self.search_left + SEARCH_W / 2.0, oy + middle));
        }
        let (_, place) = self
            .tiles
            .iter()
            .zip(&self.shown)
            .find(|(t, _)| !t.leaving && anchor_of(&t.app_id) == anchor)?;
        let (l, t, r, b) = place.drawn();
        Some((ox + (l + r) / 2.0, oy + (t + b) / 2.0))
    }
}

/// Anchor names of the two shell buttons (no app id can look like these).
const START: &str = "\u{0}start";
const SEARCH: &str = "\u{0}search";

/// An effect anchor for a tile (its app id) or a shell button, hashed: the same id gives the
/// same number, so the tile is found again after the list was rebuilt.
pub fn anchor_of(id: &str) -> Anchor {
    let mut h = DefaultHasher::new();
    id.hash(&mut h);
    h.finish()
}

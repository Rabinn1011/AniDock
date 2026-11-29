//! The dock's click feedback: what squashes while pressed (6.4), and where the anime effects
//! go (6.3+, anim/fx). The app plays the effects (one player for the dock and the status
//! island); the dock says where: a clicked tile, Start, the Search pill — and, every frame,
//! where that thing is now, so an effect follows an icon that is still magnifying, sliding or
//! bouncing.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::anim::fx::{self, Anchor};
use crate::theme::Preset;

/// What the mouse button went down on (it squashes while held, 6.4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Press {
    Tile(usize),
    Start,
    Search,
}

/// Where an effect plays: what it's anchored to, where that is now (surface coordinates),
/// and how big the effect is there (1 = an app icon).
pub type FxSpot = (Anchor, (f32, f32), f32);

/// Effect sizes: app icons get the full effect; wider or smaller things a smaller one.
const APP_FX: f32 = 1.0;
const WIDGET_FX: f32 = 0.8;
const BUTTON_FX: f32 = 0.75;

impl Dock {
    /// The mouse button went down on `what`: it squashes (at the *subtle* effect level and
    /// up). Returns true if that needs a frame.
    pub fn press(&mut self, what: Press) -> bool {
        if !fx::allows(Preset::Subtle) {
            return false;
        }
        let squash = match what {
            Press::Tile(i) => match self.tiles.get_mut(i) {
                Some(t) if !t.drop_slot && !t.hidden() => &mut t.squash,
                _ => return false,
            },
            Press::Start => &mut self.start_squash,
            Press::Search => &mut self.search_squash,
        };
        squash.press();
        true
    }

    /// The button came up, or the press became a drag: whatever was pressed springs back.
    /// Returns true if something was (it needs frames).
    pub fn release(&mut self) -> bool {
        let shell = [&mut self.start_squash, &mut self.search_squash];
        let tiles = self.tiles.iter_mut().map(|t| &mut t.squash);
        let mut any = false;
        for s in tiles.chain(shell).filter(|s| s.is_held()) {
            s.release();
            any = true;
        }
        any
    }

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

    /// Where the effect for something that happened to `hwnd` plays: on its app's icon (`None`
    /// if no shown icon has it).
    pub fn window_fx_spot(&self, hwnd: HWND) -> Option<FxSpot> {
        let index = self.tiles.iter().position(|t| t.windows.contains(&hwnd))?;
        self.fx_spot(index)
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
        let (tile, place) = self
            .tiles
            .iter()
            .zip(&self.shown)
            .find(|(t, _)| !t.leaving && anchor_of(&t.app_id) == anchor)?;
        if tile.widget.is_some() {
            // A widget is as wide as it needs but always icon-row tall (paint_widget): its
            // middle is the row's, not that of a square as wide as it (which put the effect
            // ~10 px too high on a widget widened by its graph, user).
            return Some((ox + place.left + place.size / 2.0, oy + middle));
        }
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

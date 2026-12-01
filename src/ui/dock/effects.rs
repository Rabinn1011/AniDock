//! The dock's click feedback: what squashes while pressed (6.4), and where the anime effects
//! go (6.3+, anim/fx). The app plays the effects (one player for the dock and the status
//! island); the dock says where: a clicked tile, Start, the Search pill — and, every frame,
//! where that thing is now, so an effect follows an icon that is still magnifying, sliding or
//! bouncing.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::anim::fx::{self, Anchor};
use crate::apps::tracker;
use crate::theme::Preset;

/// Effects the dock asks the app to play (6.5), each on a tile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DockFx {
    /// One of its app's windows opened, not from the dock (desktop, Search, Start, another
    /// app, the app itself): it lands with a squash and kicks up dust, in a green aura.
    Opened,
    /// A window launched from the dock showed up (the click already played its effect): the
    /// landing squash and dust only.
    Launched,
    /// One of its windows closed: a puff of smoke.
    Closed,
    /// It was dropped back into the dock (a drag): landing dust.
    Landed,
    /// One of its windows started flashing for attention (6.7): "!".
    Attention,
    /// Its launch went wrong (6.7): Windows refused to start it, or no window came by the
    /// time the bounce gave up — it lands, with a sweat drop.
    GaveUp,
    /// The CPU widget saw the CPU flat out (6.7): anger vein (and ゴゴゴ at manga).
    Spike,
}

/// A window that shows up this soon after its icon was clicked to launch counts as launched
/// from the dock (seconds; slow apps take a while, even after the bounce gave up).
const LAUNCH_WAIT: f32 = 20.0;

/// Most effects one rebuild asks for (session restore can open a dozen windows at once).
const MOST_EVENTS: usize = 4;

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

/// Opening and landing dust starts this far above the icon's bottom edge (logical px).
const FOOT: f32 = 3.0;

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

    /// Which icon (by anchor) has which window now: `note_window_changes` compares against it.
    pub(super) fn window_snapshot(&self) -> Vec<(HWND, Anchor)> {
        let mut had = Vec::new();
        for t in &self.tiles {
            let anchor = anchor_of(&t.app_id);
            had.extend(t.windows.iter().map(|&h| (h, anchor)));
        }
        had
    }

    /// After a rebuild: windows that are new since `had` puff on their icon as they open
    /// (and the icon lands with a squash), windows that are gone puff smoke where their icon
    /// is. One per icon; a window moving to another icon (pinned, unpinned) is neither, and
    /// nor is one going to or coming back from another virtual desktop (`parked`).
    pub(super) fn note_window_changes(&mut self, had: &[(HWND, Anchor)]) {
        // Forget parked windows that have since closed (on their desktop: no puff here).
        self.parked.retain(|&h| tracker::exists(h));
        for &(hwnd, anchor) in had {
            if self.windows.iter().any(|w| w.hwnd == hwnd) {
                continue; // still here
            }
            if tracker::is_parked(hwnd) {
                self.parked.push(hwnd);
                continue;
            }
            let noted = self.fx_events.contains(&(anchor, DockFx::Closed));
            if !noted && self.fx_events.len() < MOST_EVENTS {
                self.fx_events.push((anchor, DockFx::Closed));
            }
        }
        let squash = fx::allows(Preset::Subtle);
        for t in &mut self.tiles {
            if t.folded || t.leaving || self.fx_events.len() >= MOST_EVENTS {
                continue;
            }
            let mut opened = false;
            for w in &t.windows {
                if had.iter().any(|(h, _)| h == w) {
                    continue;
                }
                // Back from another desktop: it didn't open.
                match self.parked.iter().position(|h| h == w) {
                    Some(i) => {
                        self.parked.swap_remove(i);
                    }
                    None => opened = true,
                }
            }
            if !opened {
                continue;
            }
            // A launch bounce lands first: its dust comes then (`tick`).
            if t.bounce.is_some() {
                continue;
            }
            if squash {
                t.squash.land();
            }
            // Launched from the dock a moment ago: the click had its effect.
            let launched = t
                .launched_at
                .take()
                .is_some_and(|at| at.elapsed().as_secs_f32() < LAUNCH_WAIT);
            let kind = if launched {
                DockFx::Launched
            } else {
                DockFx::Opened
            };
            self.fx_events.push((anchor_of(&t.app_id), kind));
        }
    }

    /// The dragged icon of `app_id` landed back in its slot: a squash and landing dust.
    pub(super) fn landed(&mut self, app_id: &str) {
        let Some(tile) = self.tiles.iter_mut().find(|t| t.app_id == app_id) else {
            return;
        };
        if fx::allows(Preset::Subtle) {
            tile.squash.land();
        }
        self.fx_events.push((anchor_of(app_id), DockFx::Landed));
    }

    /// The effects asked for since the last call, with where each plays now: the icon's
    /// middle, and the y of its foot (where dust is kicked up). (No allocation when there are
    /// none — nearly every frame.)
    pub fn take_fx(&mut self) -> Vec<(FxSpot, f32, DockFx)> {
        let events = std::mem::take(&mut self.fx_events);
        let (ox, oy) = self.bar_origin();
        events
            .into_iter()
            .filter_map(|(anchor, kind)| {
                // Closing apps are shrinking away (`leaving`): still where they were.
                let (_, place) = self
                    .tiles
                    .iter()
                    .zip(&self.shown)
                    .find(|(t, _)| !t.folded && anchor_of(&t.app_id) == anchor)?;
                let (l, t, r, b) = place.drawn();
                let middle = (ox + (l + r) / 2.0, oy + (t + b) / 2.0);
                Some(((anchor, middle, APP_FX), oy + b - FOOT, kind))
            })
            .collect()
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

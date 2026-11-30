//! The effects core (6.3): what every anime effect (6.4–6.7) is built from.
//!
//!  - pool.rs      fixed-capacity pools (nothing allocated while effects play) + random numbers
//!  - particle.rs  one particle: drift, drag, gravity, spin, pop in, shrink away
//!  - timeline.rs  an effect = a script of timed cues, played on an anchor (a tile)
//!  - sprites.rs   particles drawn once into small images, pasted each frame
//!  - library.rs   the effects themselves
//!  - lettering.rs onomatopoeia words (manga level), drawn once from a font's outlines
//!  - emotes.rs    emote marks: "!", sweat drop, anger vein (anime level)
//!
//! The app keeps one `Fx` for the dock and the status island: `play` starts an effect, `step` moves everything once
//! per frame and says whether anything is still playing (the frame loop stops drawing when
//! nothing is — zero frames at idle), `paint` draws, `bounds` says where the window region must
//! let it show.
//!
//! **Effect level** (`set_level`): none / subtle / anime / manga — the theme's preset, or the user's
//! pick in the Kiradock menu → Effects, and *none* whenever Windows' "Animation effects" are off
//! (Settings → Accessibility → Visual effects: the user asked for less motion). Each effect says
//! which level it needs; the hover trail and the unpin poof need *subtle*. Functional motion —
//! magnification, slides, pop-ins, the launch bounce — isn't an effect and always plays.

mod aura;
mod emotes;
mod lettering;
mod library;
mod particle;
mod pool;
mod sprites;
mod timeline;
mod trail;

#[cfg(test)]
mod tests;

use std::cell::Cell;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;

pub use library::{
    CLOSE_SMOKE, CLOSE_SPARKLE, EMOTE_ALERT, EMOTE_SWEAT, EMOTE_VEIN, IMPACT, LAND_DUST,
    LAND_SPARKLE, LAUNCH, MINIMIZE, OPEN_AURA, OPEN_DUST, WORD_CLOSE, WORD_LAND, WORD_LAUNCH,
    WORD_MINIMIZE, WORD_OPEN, WORD_RUMBLE,
};
pub use pool::{Pool, Rng, Spent};
pub use timeline::{Anchor, Effect};
pub use trail::TrailBolts;

use particle::Particle;
use timeline::Play;

use crate::anim::dust::Puffs;
use crate::theme::Preset;

/// Most particles alive at once (the impact uses 40; quick clicks reuse the oldest).
const PARTICLES: usize = 128;
/// Most effects playing at once (a launch is up to four: impact, dust, aura, word).
const PLAYS: usize = 12;

thread_local! {
    /// The effect level in use (see module docs). Painting and the dock live on the UI thread.
    static LEVEL: Cell<Preset> = const { Cell::new(Preset::Subtle) };
}

/// Set the effect level (theme or menu changed, Windows' animation setting changed).
pub fn set_level(level: Preset) {
    LEVEL.set(level);
}

pub fn level() -> Preset {
    LEVEL.get()
}

/// Does the level in use allow something that needs `needs`?
pub fn allows(needs: Preset) -> bool {
    needs != Preset::None && level() >= needs
}

/// One owner's effects: the particles out and the effects playing.
pub struct Fx {
    particles: Pool<Particle, PARTICLES>,
    /// Cloud bursts: the dust trail's outlined puffs (anim/dust.rs), drawn behind the rest.
    clouds: Puffs,
    plays: Pool<Play, PLAYS>,
    rng: Rng,
}

impl Default for Fx {
    fn default() -> Self {
        Self {
            particles: Pool::new(Particle::default()),
            clouds: Puffs::default(),
            plays: Pool::new(Play::default()),
            rng: Rng::default(),
        }
    }
}

impl Fx {
    /// Start `effect` on `anchor`, which is at `at` now (surface coordinates), at `scale`
    /// (1 = full size). Returns false if the effect level doesn't allow it (nothing to draw).
    pub fn play(
        &mut self,
        effect: &'static Effect,
        anchor: Anchor,
        at: (f32, f32),
        scale: f32,
    ) -> bool {
        if !allows(effect.needs) {
            return false;
        }
        if cfg!(debug_assertions) {
            eprintln!("fx: {} at ({:.0}, {:.0}) ×{scale}", effect.name, at.0, at.1);
        }
        self.plays.spawn(Play::new(effect, anchor, at, scale));
        true
    }

    /// Did an effect on `anchor` start less than `secs` ago?
    pub fn started_within(&self, anchor: Anchor, secs: f32) -> bool {
        self.plays.live().any(|p| p.anchor == anchor && p.t < secs)
    }

    /// How many effects are playing.
    pub fn playing(&self) -> usize {
        self.plays.live().count()
    }

    /// Advance by `dt` seconds: fire the cues that are due, move the particles. `locate`
    /// finds an anchor's spot now (`None` = gone: the effect stays where it last was).
    /// Returns true while anything still plays (keep drawing).
    pub fn step(&mut self, dt: f32, locate: impl Fn(Anchor) -> Option<(f32, f32)>) -> bool {
        // Particles first, so the ones a cue fires now start at their spawn point this frame.
        for p in self.particles.live_mut() {
            p.step(dt);
        }
        self.clouds.step(dt);
        // (Different fields of `self` can be borrowed separately at the same time.)
        for play in self.plays.live_mut() {
            if let Some(at) = locate(play.anchor) {
                play.at = at;
            }
            play.fire_due(&mut self.particles, &mut self.clouds, &mut self.rng);
            play.t += dt;
        }
        self.any()
    }

    /// The effect level changed (`set_level`): if something playing isn't allowed any more,
    /// everything stops at once.
    pub fn level_changed(&mut self) {
        let barred = self
            .plays
            .live()
            .any(|p| p.effect.is_some_and(|e| !allows(e.needs)));
        if barred || !allows(Preset::Subtle) {
            self.clear();
        }
    }

    /// Anything playing or flying?
    pub fn any(&self) -> bool {
        self.plays.any() || self.particles.any() || self.clouds.any()
    }

    /// Stop everything at once (effects switched off).
    pub fn clear(&mut self) {
        self.plays.clear();
        self.particles.clear();
        self.clouds.clear();
    }

    /// Where the playing effects may draw: one box around them all (surface coordinates), or
    /// `None`. Changes only when an effect starts or ends (see `Play::origin`).
    pub fn bounds(&self) -> Option<D2D_RECT_F> {
        self.plays
            .live()
            .filter_map(|p| Some((p.effect?.reach * p.scale, p.origin)))
            .map(|(reach, (x, y))| D2D_RECT_F {
                left: x - reach,
                top: y - reach,
                right: x + reach,
                bottom: y + reach,
            })
            .reduce(|a, b| D2D_RECT_F {
                left: a.left.min(b.left),
                top: a.top.min(b.top),
                right: a.right.max(b.right),
                bottom: a.bottom.max(b.bottom),
            })
    }

    pub fn paint(&self, dc: &ID2D1DeviceContext) {
        if self.clouds.any()
            && let Ok(brush) =
                unsafe { dc.CreateSolidColorBrush(&crate::render::rgba(0xFFFFFF, 1.0), None) }
        {
            self.clouds.paint_gpu(dc, &brush);
        }
        if self.particles.any() {
            sprites::paint(dc, self.particles.live());
        }
    }
}

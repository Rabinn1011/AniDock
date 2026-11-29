//! Effect timelines: an effect is a short script of cues ("at 0 s: burst of 7 sparks; at
//! 0.07 s: 5 small glints"), written as constant data (fx/library.rs). Playing one = a `Play`
//! in the player's pool, walking its cues as time passes and firing each when its moment comes.
//!
//! An effect is pinned to an *anchor* (for the dock: one tile), not to a point: its cues fire
//! wherever the tile is at that moment, so an effect follows an icon that is still magnifying
//! or bouncing. Particles, once out, fly on their own.

use super::particle::{Kind, Particle, Tint};
use super::pool::{Pool, Rng, Spent};
use crate::anim::dust::Puffs;
use crate::theme::Preset;

/// What an effect is played on: an id its owner can find again each frame (the dock hashes
/// a tile's app id; see `Dock::fx_anchor`).
pub type Anchor = u64;

pub struct Effect {
    /// For logs and tests.
    pub name: &'static str,
    /// Plays only at this effect level or above (`fx::allows`).
    pub needs: Preset,
    /// Nothing of it gets further than this from its anchor (logical px, at scale 1): the
    /// window region opens a box this big around the anchor while it plays (else it'd be
    /// clipped).
    pub reach: f32,
    /// In time order.
    pub cues: &'static [Cue],
}

pub struct Cue {
    /// Seconds after the start.
    pub at: f32,
    pub what: Do,
}

/// What a cue does. 6.4+ add more: squash an icon, flash, speed lines, lettering, emotes.
pub enum Do {
    Burst(Burst),
    /// A billowing cloud of the dust trail's puffs (anim/dust.rs).
    Clouds(Clouds),
}

/// `count` cloud puffs fanned over `angles` (degrees), `start` px out, flying out at `speed`
/// px/s plus `lift` px/s upwards, `size` × a trail puff, living `life` seconds.
pub struct Clouds {
    pub count: u32,
    pub angles: (f32, f32),
    pub start: (f32, f32),
    pub speed: (f32, f32),
    pub size: (f32, f32),
    pub life: (f32, f32),
    pub lift: f32,
}

/// Throw `count` particles out from the anchor, fanned evenly over `angles` (with a bit of
/// jitter so it doesn't look like a clock face). Every (lo, hi) pair is a random range.
pub struct Burst {
    pub kind: Kind,
    pub count: u32,
    /// Directions, degrees: 0 = right, −90 = up (screen y points down), 90 = down.
    pub angles: (f32, f32),
    /// Starting this far out from the anchor (logical px), along its direction.
    pub start: (f32, f32),
    /// Px per second, before drag.
    pub speed: (f32, f32),
    /// Radius (logical px).
    pub size: (f32, f32),
    /// Seconds.
    pub life: (f32, f32),
    /// Degrees per second, either way.
    pub spin: (f32, f32),
    pub drag: f32,
    pub gravity: f32,
    /// Point the way it flies (shards, speed lines) instead of a random turn.
    pub face: bool,
    /// Colours of aura shapes and flashes (6.5).
    pub tint: Tint,
}

impl Do {
    /// How long after its cue this action still shows something (seconds).
    fn lasts(&self) -> f32 {
        match self {
            Do::Burst(b) => b.life.1,
            Do::Clouds(c) => c.life.1,
        }
    }
}

impl Effect {
    /// Seconds from the start until its last particle is gone.
    pub fn length(&self) -> f32 {
        self.cues
            .iter()
            .map(|c| c.at + c.what.lasts())
            .fold(0.0, f32::max)
    }
}

/// One effect being played.
#[derive(Clone, Copy)]
pub struct Play {
    pub effect: Option<&'static Effect>,
    pub anchor: Anchor,
    /// Where the anchor was at the start: the region's box stays put around it (moving it
    /// every frame would mean re-setting the window region every frame — ~1.3 ms each).
    pub origin: (f32, f32),
    /// Where the anchor is now (follows it while it can be found).
    pub at: (f32, f32),
    /// Seconds since the start.
    pub t: f32,
    /// The next cue to fire.
    pub next: usize,
    pub length: f32,
    /// Size of this play: distances, speeds, sizes and gravity are multiplied by it (small
    /// buttons get a smaller burst than app icons).
    pub scale: f32,
}

impl Default for Play {
    fn default() -> Self {
        Self {
            effect: None,
            anchor: 0,
            origin: (0.0, 0.0),
            at: (0.0, 0.0),
            t: 0.0,
            next: 0,
            length: 0.0,
            scale: 1.0,
        }
    }
}

impl Spent for Play {
    fn progress(&self) -> f32 {
        match self.effect {
            Some(_) if self.length > 0.0 => self.t / self.length,
            _ => 1.0,
        }
    }

    fn end(&mut self) {
        self.effect = None;
    }
}

impl Play {
    pub fn new(effect: &'static Effect, anchor: Anchor, at: (f32, f32), scale: f32) -> Self {
        Self {
            effect: Some(effect),
            anchor,
            origin: at,
            at,
            t: 0.0,
            next: 0,
            length: effect.length(),
            scale,
        }
    }

    /// Fire every cue whose moment has come (by `t`), at the anchor's current spot.
    pub fn fire_due<const N: usize>(
        &mut self,
        particles: &mut Pool<Particle, N>,
        puffs: &mut Puffs,
        rng: &mut Rng,
    ) {
        let Some(effect) = self.effect else { return };
        while let Some(cue) = effect.cues.get(self.next).filter(|c| c.at <= self.t) {
            match &cue.what {
                Do::Burst(b) => burst(b, self.at, self.scale, particles, rng),
                Do::Clouds(c) => {
                    let k = self.scale;
                    let times = |(lo, hi): (f32, f32)| (lo * k, hi * k);
                    puffs.billow(
                        self.at,
                        c.count,
                        c.angles,
                        times(c.start),
                        times(c.speed),
                        times(c.size),
                        c.life,
                        c.lift * k,
                    );
                }
            }
            self.next += 1;
        }
    }
}

fn burst<const N: usize>(
    b: &Burst,
    (x, y): (f32, f32),
    k: f32,
    particles: &mut Pool<Particle, N>,
    rng: &mut Rng,
) {
    let n = b.count.max(1) as f32;
    let step = (b.angles.1 - b.angles.0) / n;
    for i in 0..b.count {
        // The middle of its share of the fan, jittered within it.
        let deg = b.angles.0 + step * (i as f32 + 0.5 + rng.range(-0.35, 0.35));
        let (sin, cos) = deg.to_radians().sin_cos();
        let start = rng.pick(b.start) * k;
        let speed = rng.pick(b.speed) * k;
        let spin = rng.pick(b.spin) * if rng.range(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 };
        let angle = if b.face { deg } else { rng.range(0.0, 90.0) };
        particles.spawn(Particle {
            kind: b.kind,
            tint: b.tint,
            x: x + cos * start,
            y: y + sin * start,
            vx: cos * speed,
            vy: sin * speed,
            angle,
            spin,
            size: rng.pick(b.size) * k,
            age: 0.0,
            life: rng.pick(b.life),
            drag: b.drag,
            gravity: b.gravity * k,
            seed: rng.next_u32(),
        });
    }
}

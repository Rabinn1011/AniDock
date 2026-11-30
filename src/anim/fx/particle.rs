//! One particle: a little shape flying, spinning, growing in and shrinking away.
//!
//! Every effect particle is the same plain struct (its kind picks the picture and how it grows
//! and fades over its life), so one pool holds them all and one loop moves them: straight-line
//! drift slowed by drag, pulled by gravity, spinning.

use super::pool::Spent;
use crate::anim::{ease_out_back, ease_out_cubic};

/// What a particle looks like and how it lives (fx/sprites.rs draws them). Our own designs
/// from general manga visual language (PROJECT_SCOPE §8).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A four-point star with curved-in sides, ink-outlined, a white-hot core.
    #[default]
    Star,
    /// A long crystal shard (cel-shaded diamond), pointing the way it flies.
    Shard,
    /// A speed line: a tapered ink stroke shooting outwards, gone in a blink.
    Line,
    /// A thin white twinkle: grows and shrinks once.
    Glint,
    /// The aura ring: a crackling shockwave — red rim and glow around a black core — that
    /// grows fast, thins out and fades.
    Ring,
    /// A light halo: a second shockwave ring, lavender and white (the clouds' colours).
    Halo,
    /// The aura ring backwards (6.4, minimize): starts wide and faint, closes in on the
    /// icon faster and faster, thickening and darkening as it goes.
    Implode,
    /// Black lightning: a jagged forked bolt with a red rim, shooting out from the middle and
    /// flickering between shapes. `angle` = its direction, `size` = its length.
    Bolt,
    /// The impact flash: a white disc over the icon for a split second.
    Flash,
    /// Onomatopoeia lettering (6.6, manga level): a word slammed down big, held, then snapped
    /// away. `size` = its letters' height (logical px); drawn on top of everything
    /// (fx/lettering.rs), tilted a little by `seed`.
    Word(Word),
    /// An emote mark (6.7, anime level) beside an icon, like the marks manga draw beside a
    /// character's head. Drawn from pre-made pictures (fx/emotes.rs), over the effects and
    /// under the lettering.
    Emote(Emote),
}

/// The emote marks (6.7). Our own drawings of general manga symbols.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Emote {
    /// "!" — an app wants your attention (its window flashed): pops up above the icon and
    /// wobbles.
    Alert,
    /// A sweat drop — a launch went wrong (Windows refused, or no window after the bounce):
    /// beside the icon, sliding down a little.
    Sweat,
    /// An anger vein (the cross of bulging veins) — the CPU has been flat out: throbs on the
    /// CPU widget.
    Vein,
}

impl Emote {
    pub const ALL: [Emote; 3] = [Emote::Alert, Emote::Sweat, Emote::Vein];
}

/// The sound-effect words (katakana, as manga letter them). PROJECT_SCOPE §8's effect map.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Word {
    /// バン！ — "bang": launching an app.
    Ban,
    /// シュッ — "whoosh": a window appears.
    Shu,
    /// ポン — "pop": a window goes away.
    Pon,
    /// ズシャ — "thud-skid": a dragged icon lands.
    Zusha,
    /// ヒュン — "fwoop", something zipping away: a window minimizes (user, 2026-11-30).
    Hyun,
    /// ゴゴゴ — a low, menacing rumble: the CPU has been flat out (with the anger vein, 6.7).
    Gogo,
}

impl Word {
    pub const ALL: [Word; 6] = [
        Word::Ban,
        Word::Shu,
        Word::Pon,
        Word::Zusha,
        Word::Hyun,
        Word::Gogo,
    ];

    pub fn text(self) -> &'static str {
        match self {
            Word::Ban => "バン！",
            Word::Shu => "シュッ",
            Word::Pon => "ポン",
            Word::Zusha => "ズシャ",
            Word::Hyun => "ヒュン",
            Word::Gogo => "ゴゴゴ",
        }
    }
}

impl Kind {
    /// The kinds drawn from pre-drawn pictures (in the order of `Sprites::images`); rings and
    /// the flash are drawn as shapes (a couple per click: cheap).
    pub const SPRITES: [Kind; 4] = [Kind::Star, Kind::Shard, Kind::Line, Kind::Glint];

    /// Drawing order, back to front: rings and lines behind, the flash on top.
    pub const LAYERS: [Kind; 9] = [
        Kind::Halo,
        Kind::Ring,
        Kind::Implode,
        Kind::Bolt,
        Kind::Line,
        Kind::Shard,
        Kind::Star,
        Kind::Glint,
        Kind::Flash,
    ];
}

/// Which colours an aura shape (ring, halo, bolt) or a flash is drawn in (6.5). Sprites
/// (stars, shards, lines, glints) always use the dust clouds' colours.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Tint {
    /// The click impact's: dark aura (red rim, black core), violet-white halo, lavender flash.
    #[default]
    Dark,
    /// A window opening other than from the dock: green aura and halo, pale yellow-green core
    /// and flash (theme `open_aura*`).
    Open,
    /// Gold embers (theme `embers`): flashes only.
    Ember,
    /// A window closing: dark purple aura (violet rim and glow, black core; theme
    /// `close_aura*`). Rings and bolts; anything else draws as `Dark`.
    Close,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Particle {
    pub kind: Kind,
    pub tint: Tint,
    /// Centre (surface coordinates, logical px).
    pub x: f32,
    pub y: f32,
    /// Speed (px per second).
    pub vx: f32,
    pub vy: f32,
    /// Turned by this many degrees, and turning this many degrees per second.
    pub angle: f32,
    pub spin: f32,
    /// Radius at full size (logical px; for shards and lines: half their length).
    pub size: f32,
    /// Seconds since spawned, and how many it lives.
    pub age: f32,
    pub life: f32,
    /// How quickly the speed dies down (per second): speed × e^(−drag·t).
    pub drag: f32,
    /// Downward pull (px/s²; negative = floats up).
    pub gravity: f32,
    /// Picks its shape among variations (jagged rings, bolts); they flicker by moving on
    /// from it as they age.
    pub seed: u32,
}

impl Spent for Particle {
    fn progress(&self) -> f32 {
        if self.life > 0.0 {
            self.age / self.life
        } else {
            1.0 // a default (never spawned) particle is dead
        }
    }

    fn end(&mut self) {
        self.age = self.life;
    }
}

/// Pop in until `pop`, full size until `shrink` (fractions of the life), then shrink to
/// nothing — faster and faster: it lingers, then is gone.
fn pop_hold_shrink(t: f32, pop: f32, shrink: f32) -> f32 {
    if t < pop {
        ease_out_back(t / pop)
    } else if t < shrink {
        1.0
    } else {
        let k = (t - shrink) / (1.0 - shrink);
        1.0 - k * k
    }
}

impl Particle {
    /// Advance by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        self.x += self.vx * dt;
        self.y += self.vy * dt;
        self.vy += self.gravity * dt;
        let slow = (-self.drag * dt).exp();
        self.vx *= slow;
        self.vy *= slow;
        self.angle += self.spin * dt;
        self.age += dt;
    }

    /// Current size as a multiple of `size`.
    pub fn scale(&self) -> f32 {
        let t = self.progress().clamp(0.0, 1.0);
        match self.kind {
            Kind::Star => pop_hold_shrink(t, 0.15, 0.55),
            Kind::Shard => pop_hold_shrink(t, 0.08, 0.6),
            // Out at full length, then thinning to nothing as it flies.
            Kind::Line => 1.0 - t,
            Kind::Glint => (t * std::f32::consts::PI).sin(),
            // The shockwave: shoots out, slowing down.
            Kind::Ring | Kind::Halo => 0.2 + 0.8 * ease_out_cubic(t),
            // Closing in: slow at first, then rushing to the middle (ease-in).
            Kind::Implode => 1.0 - 0.88 * t * t * t,
            Kind::Flash => 0.85 + 0.3 * t,
            // Shoots out to full length in the first moments (its thinning is in `fx/sprites`).
            Kind::Bolt => ease_out_cubic((t / 0.15).min(1.0)),
            // Slammed down: starts 1.6× big and lands at full size in a blink, holds, then
            // snaps away (shrinks to nothing, faster and faster).
            Kind::Word(_) => {
                const SLAM: f32 = 0.09;
                const SNAP: f32 = 0.8;
                if t < SLAM {
                    let k = 1.0 - t / SLAM;
                    1.0 + 0.6 * k * k
                } else if t < SNAP {
                    1.0
                } else {
                    let k = (t - SNAP) / (1.0 - SNAP);
                    1.0 - k * k
                }
            }
            // Pops up with an overshoot, holds, shrinks away.
            Kind::Emote(Emote::Alert | Emote::Sweat) => pop_hold_shrink(t, 0.14, 0.82),
            // Pops, then throbs twice (a pulsing vein), then shrinks away.
            Kind::Emote(Emote::Vein) => {
                let throb = if t < 0.6 {
                    0.18 * (t / 0.3 * std::f32::consts::PI).sin().abs()
                } else {
                    0.0
                };
                pop_hold_shrink(t, 0.12, 0.82) * (1.0 + throb)
            }
        }
    }

    /// Current opacity, 0..1. Most kinds shrink away instead of fading (manga effects pop,
    /// they don't dissolve); rings and the flash fade.
    pub fn opacity(&self) -> f32 {
        let t = self.progress().clamp(0.0, 1.0);
        match self.kind {
            Kind::Ring | Kind::Halo => 1.0 - t * t,
            Kind::Implode => (0.35 + 1.3 * t).min(1.0),
            Kind::Flash => 0.9 * (1.0 - t) * (1.0 - t),
            _ => 1.0,
        }
    }

    /// Radius right now (logical px).
    pub fn radius(&self) -> f32 {
        self.size * self.scale()
    }
}

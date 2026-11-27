//! Effects. For now one: the hover trail — little cartoon dust clouds kicked up behind the
//! mouse as it sweeps along the dock, like a character dashing across a manga panel.
//!
//! Our own design (see PROJECT_SCOPE §8: originality rule). Each puff is a small cluster of
//! overlapping circles with an ink outline around the *whole* trail: all outlines are drawn
//! first, then all fills on top, so the fills cover every inner line and only the cluster's
//! silhouette keeps its outline — neighbouring puffs merge into one cloud. Fills are two-tone
//! (cel shading): each lobe in a cool shadow tone, then a smaller light disc shifted up-left
//! on top, leaving a shadow crescent at the bottom right. Puffs pop in with
//! a little overshoot, drift backwards and up while slowing down, then shrink away (no
//! fading: fading would let the hidden inner outlines show through).
//!
//! Memory: a fixed array of puffs made once — nothing is allocated while effects play
//! (PROJECT_SCOPE §4). When it's full, the oldest puff is reused.

use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, ID2D1RenderTarget, ID2D1SolidColorBrush};
use windows_numerics::Vector2;

use crate::render::rgba;

/// Most puffs alive at once. A fast sweep spawns ~55 a second, each lives ~0.4 s.
const CAPACITY: usize = 24;
/// Seconds a puff lives.
const LIFE: f32 = 0.42;
/// Main lobe radius of a full-size puff (logical px).
const RADIUS: f32 = 5.5;
/// Ink outline width (logical px); half of it shows outside the fill.
const OUTLINE: f32 = 2.4;
/// How quickly drift slows down (per second): velocity × e^(−DRAG·t).
const DRAG: f32 = 5.0;

// Colours (theme engine comes in 6.1): an off-white cloud, cool shadow, dark ink line.
const LIGHT: (u32, f32) = (0xF4F6FB, 1.0);
const SHADE: (u32, f32) = (0xA9B4CC, 1.0);
const INK: (u32, f32) = (0x0E0E16, 1.0);
/// The light disc: this fraction of the lobe's radius, shifted up-left by `HIGHLIGHT_SHIFT`
/// of it.
const HIGHLIGHT: f32 = 0.78;
const HIGHLIGHT_SHIFT: f32 = 0.2;

#[derive(Clone, Copy, Default)]
struct Puff {
    /// Centre (surface coordinates, logical px).
    x: f32,
    y: f32,
    /// Drift speed (px per second).
    vx: f32,
    vy: f32,
    /// Seconds since spawned; the puff is alive while `age < LIFE`.
    age: f32,
    /// Size multiplier (faster sweeps make bigger puffs).
    size: f32,
    /// The circles making up this puff: (x offset, y offset, radius), in multiples of
    /// `RADIUS × size`. Varied per puff so they don't look stamped.
    lobes: [(f32, f32, f32); 3],
}

impl Puff {
    fn alive(&self) -> bool {
        self.age < LIFE
    }

    /// Current scale, 0..~1.15: pop in with overshoot, swell a little, shrink away.
    fn scale(&self) -> f32 {
        let t = self.age / LIFE;
        if t < 0.18 {
            ease_out_back(t / 0.18)
        } else if t < 0.55 {
            1.0 + 0.12 * (t - 0.18) / 0.37
        } else {
            let k = (t - 0.55) / 0.45;
            1.12 * (1.0 - k * k) // accelerating shrink: lingers, then pops away
        }
    }
}

/// Overshoots slightly past 1 before settling there: things "pop" into existence.
fn ease_out_back(t: f32) -> f32 {
    let c = 1.7;
    let u = t - 1.0;
    1.0 + (c + 1.0) * u * u * u + c * u * u
}

/// Hover trail (2.3): sweeps slower than this (logical px/s) leave no puffs...
const TRAIL_MIN_SPEED: f32 = 220.0;
/// ...and puffs reach full size this much faster than that.
const TRAIL_FULL_SPEED: f32 = 900.0;
/// One puff per this many px swept.
const TRAIL_STEP: f32 = 15.0;
/// Puffs start this far behind the pointer...
const TRAIL_BEHIND: f32 = 8.0;
/// ...at this height in a bar (from its top): along the "floor" by the pills, where dust gets
/// kicked up.
pub const TRAIL_Y: f32 = 39.0;

/// Turns a sweeping pointer into a hover trail. Used by the dock and the status island (3.7),
/// each with its own `Puffs`.
#[derive(Default)]
pub struct Sweep {
    /// Pointer x at the previous frame, while over the bar: how far it moved since.
    from: Option<f32>,
    /// Distance swept since the last puff.
    dist: f32,
}

impl Sweep {
    /// Once per frame: `pointer` = the mouse's x now (`None` = not over the bar, or trail
    /// off). If it swept fast enough since the last frame, drop puffs at height `y` along the
    /// way, one per `TRAIL_STEP` px, just behind it. Returns whether any were added.
    pub fn kick(&mut self, pointer: Option<f32>, dt: f32, y: f32, puffs: &mut Puffs) -> bool {
        let from = std::mem::replace(&mut self.from, pointer);
        let (Some(from), Some(now)) = (from, pointer) else {
            self.dist = 0.0;
            return false;
        };
        let moved = now - from;
        let speed = moved.abs() / dt.max(0.001); // logical px per second
        if speed < TRAIL_MIN_SPEED {
            self.dist = 0.0; // slow, careful moves leave no trail
            return false;
        }
        let dir = moved.signum();
        // Faster sweep = bigger puffs.
        let size = 0.7 + 0.6 * ((speed - TRAIL_MIN_SPEED) / TRAIL_FULL_SPEED).min(1.0);
        self.dist += moved.abs();
        let mut spawned = false;
        while self.dist >= TRAIL_STEP {
            self.dist -= TRAIL_STEP;
            // Where the sweep crossed the step mark: `dist` behind the pointer now.
            let x = now - dir * (self.dist + TRAIL_BEHIND);
            puffs.spawn(x, y, dir, size);
            spawned = true;
        }
        spawned
    }
}

pub struct Puffs {
    slots: [Puff; CAPACITY],
    /// Tiny random-number generator state (xorshift; quality doesn't matter here).
    rng: u32,
}

impl Default for Puffs {
    fn default() -> Self {
        Self {
            // `LIFE` as the age = "dead": every slot starts free.
            slots: [Puff {
                age: LIFE,
                ..Default::default()
            }; CAPACITY],
            rng: 0x9E37_79B9,
        }
    }
}

impl Puffs {
    /// A random number in `lo..hi`.
    fn random(&mut self, lo: f32, hi: f32) -> f32 {
        // xorshift32: shift-and-xor scrambling, a classic 3-line generator.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        lo + (hi - lo) * (self.rng >> 8) as f32 / (1u32 << 24) as f32
    }

    /// Kick up a puff at (`x`, `y`). `dir` = which way the mouse is going (−1 left, +1 right);
    /// the puff drifts the other way. `size` ≈ 0.7..1.3.
    pub fn spawn(&mut self, x: f32, y: f32, dir: f32, size: f32) {
        let vx = -dir * self.random(25.0, 55.0) * size;
        let vy = -self.random(18.0, 34.0);
        self.spawn_moving(x, y, vx, vy, size);
    }

    /// The unpin "poof" (2.5): a ring of bigger puffs bursting outwards from (`x`, `y`), the
    /// icon vanishing in a cloud of dust. Same puffs as the trail, so they merge into one
    /// outlined cloud.
    pub fn burst(&mut self, x: f32, y: f32) {
        const COUNT: usize = 9;
        for i in 0..COUNT {
            // Evenly round the circle, jittered so it doesn't look like a clock face.
            let angle = i as f32 / COUNT as f32 * std::f32::consts::TAU + self.random(-0.25, 0.25);
            let (sin, cos) = angle.sin_cos();
            let start = self.random(6.0, 10.0);
            let speed = self.random(70.0, 120.0);
            let size = self.random(1.1, 1.5);
            self.spawn_moving(
                x + cos * start,
                y + sin * start,
                cos * speed,
                // A little lift: dust rises.
                sin * speed - 20.0,
                size,
            );
        }
    }

    /// A puff at (`x`, `y`) drifting at (`vx`, `vy`) px/s (slowed down by drag).
    fn spawn_moving(&mut self, x: f32, y: f32, vx: f32, vy: f32, size: f32) {
        // A free slot, or else the oldest puff (it's nearly gone anyway).
        let i = (0..CAPACITY)
            .find(|&i| !self.slots[i].alive())
            .unwrap_or_else(|| {
                (0..CAPACITY)
                    .max_by(|&a, &b| self.slots[a].age.total_cmp(&self.slots[b].age))
                    .unwrap_or(0)
            });
        let lobes = [
            (0.0, 0.0, 1.0),
            (
                self.random(-1.0, -0.6),
                self.random(0.1, 0.45),
                self.random(0.6, 0.8),
            ),
            (
                self.random(0.55, 0.95),
                self.random(0.15, 0.5),
                self.random(0.5, 0.7),
            ),
        ];
        self.slots[i] = Puff {
            x: x + self.random(-1.5, 1.5),
            y: y + self.random(-1.5, 1.5),
            vx,
            vy,
            age: 0.0,
            size: size * self.random(0.85, 1.1),
            lobes,
        };
    }

    /// Advance by `dt` seconds. Returns true while any puff is alive (keep drawing).
    pub fn step(&mut self, dt: f32) -> bool {
        let slow = (-DRAG * dt).exp(); // drag over this frame
        let mut any = false;
        for p in self.slots.iter_mut().filter(|p| p.alive()) {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vx *= slow;
            p.vy *= slow;
            p.age += dt;
            any |= p.alive();
        }
        any
    }

    /// Forget every puff (effect switched off).
    pub fn clear(&mut self) {
        for p in &mut self.slots {
            p.age = LIFE;
        }
    }

    /// Any puffs alive (still to be drawn)?
    pub fn any(&self) -> bool {
        self.slots.iter().any(Puff::alive)
    }

    /// Draw the live puffs: every outline first, then every fill on top (see module docs).
    ///
    /// Takes any Direct2D render target: the dock's GPU context (an `ID2D1DeviceContext` *is*
    /// a render target — Rust converts the reference automatically) or the drag window's
    /// software one (ghost.rs).
    pub fn paint(&self, dc: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush) {
        let live = || self.slots.iter().filter(|p| p.alive());
        // Each lobe as a circle: (centre x, centre y, radius).
        let circles = |p: &Puff| {
            let r = RADIUS * p.size * p.scale();
            p.lobes
                .map(|(dx, dy, k)| (p.x + dx * r, p.y + dy * r, k * r))
        };
        let ellipse = |(x, y, r): (f32, f32, f32)| D2D1_ELLIPSE {
            point: Vector2 { X: x, Y: y },
            radiusX: r,
            radiusY: r,
        };
        unsafe {
            brush.SetColor(&rgba(INK.0, INK.1));
            for p in live() {
                for c in circles(p) {
                    // Outline grows with the puff, so tiny new puffs don't look all ink.
                    let width = OUTLINE * p.scale().min(1.0);
                    dc.DrawEllipse(&ellipse(c), brush, width, None);
                }
            }
            brush.SetColor(&rgba(SHADE.0, SHADE.1));
            for p in live() {
                for c in circles(p) {
                    dc.FillEllipse(&ellipse(c), brush);
                }
            }
            brush.SetColor(&rgba(LIGHT.0, LIGHT.1));
            for p in live() {
                for (x, y, r) in circles(p) {
                    let shift = r * HIGHLIGHT_SHIFT;
                    dc.FillEllipse(&ellipse((x - shift, y - shift, r * HIGHLIGHT)), brush);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puffs_live_then_vanish() {
        let mut puffs = Puffs::default();
        assert!(!puffs.step(1.0 / 60.0), "nothing alive at the start");
        puffs.spawn(100.0, 40.0, 1.0, 1.0);
        let mut frames = 0;
        while puffs.step(1.0 / 60.0) {
            frames += 1;
        }
        // ~0.42 s at 60 fps, then the frame loop may go idle.
        assert!((24..=26).contains(&frames), "{frames} frames");
    }

    #[test]
    fn full_pool_reuses_the_oldest() {
        let mut puffs = Puffs::default();
        for i in 0..CAPACITY {
            puffs.spawn(i as f32, 0.0, 1.0, 1.0);
            puffs.step(0.01);
        }
        puffs.spawn(999.0, 0.0, 1.0, 1.0);
        // Slot 0 (the oldest) now holds the new puff.
        assert_eq!(puffs.slots[0].age, 0.0);
        assert!((puffs.slots[0].x - 999.0).abs() < 2.0);
    }

    #[test]
    fn drift_goes_against_the_sweep() {
        let mut puffs = Puffs::default();
        puffs.spawn(100.0, 40.0, 1.0, 1.0); // mouse going right
        puffs.step(0.1);
        assert!(puffs.slots[0].x < 100.0, "drifts left (behind)");
        assert!(puffs.slots[0].y < 40.0, "drifts up");
    }

    #[test]
    fn scale_pops_in_and_shrinks_to_nothing() {
        let mut p = Puff::default();
        assert!(p.scale().abs() < 1e-6);
        p.age = LIFE * 0.12;
        assert!(p.scale() > 1.0, "overshoot while popping in");
        p.age = LIFE;
        assert!(p.scale().abs() < 1e-6);
    }

    #[test]
    fn burst_spreads_out_all_around() {
        let mut puffs = Puffs::default();
        puffs.burst(100.0, 100.0);
        puffs.step(0.15);
        let live: Vec<&Puff> = puffs.slots.iter().filter(|p| p.alive()).collect();
        assert_eq!(live.len(), 9);
        // Some left, some right, some above, some below the centre.
        assert!(live.iter().any(|p| p.x < 90.0) && live.iter().any(|p| p.x > 110.0));
        assert!(live.iter().any(|p| p.y < 90.0) && live.iter().any(|p| p.y > 105.0));
        while puffs.step(1.0 / 60.0) {}
        assert!(!puffs.any());
    }
}

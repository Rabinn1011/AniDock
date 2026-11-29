//! Effects. For now one: the hover trail — little cartoon dust clouds kicked up behind the
//! mouse as it sweeps along the dock, like a character dashing across a manga panel.
//!
//! Our own design (see PROJECT_SCOPE §8: originality rule). Each puff is a small cluster of
//! overlapping circles with an ink outline around the *whole* trail: all outlines are drawn
//! first, then all fills on top, so the fills cover every inner line and only the cluster's
//! silhouette keeps its outline — neighbouring puffs merge into one cloud. Fills are two-tone
//! (cel shading): each lobe in a shadow tone, then a smaller light disc shifted up-left
//! on top, leaving a shadow crescent at the bottom right. Colours come from the theme (6.2:
//! lavender with a violet shade, user). Puffs pop in with a little overshoot, drift backwards
//! and clearly upwards while slowing down — so the trail behind the pointer rises like a
//! slope, kicked up and flying off (6.2, user) — then shrink away (no fading: fading would
//! let the hidden inner outlines show through).
//!
//! Memory: a fixed pool of puffs made once (anim/fx's `Pool`) — nothing is allocated while
//! effects play (PROJECT_SCOPE §4). When it's full, the oldest puff is reused.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1, ID2D1DeviceContext,
    ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows_numerics::Vector2;

use super::ease_out_back;
use super::fx::{self, Pool, Rng, Spent, TrailBolts};
use crate::render::{cache, rgba};
use crate::theme;
use crate::theme::Preset;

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

/// Upward drift of a trail puff (px/s, before drag), lowest and highest. With the drag a puff
/// rises ~0.18 s × this over its life: ~16–21 px, from the floor of the bar to about its
/// middle. User (6.2): "incline it, like it flies upwards" — was 18–34 (a flat trail,
/// ~4 px); 55–80 (~12 px) was "good, a bit more".
const RISE: (f32, f32) = (90.0, 120.0);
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
    /// Seconds since spawned, and how many it lives (`LIFE` for the trail and the poof).
    age: f32,
    life: f32,
    /// Size multiplier (faster sweeps make bigger puffs).
    size: f32,
    /// The circles making up this puff: (x offset, y offset, radius), in multiples of
    /// `RADIUS × size`. Varied per puff so they don't look stamped.
    lobes: [(f32, f32, f32); 3],
}

impl Spent for Puff {
    fn progress(&self) -> f32 {
        if self.life > 0.0 {
            self.age / self.life
        } else {
            1.0
        }
    }

    fn end(&mut self) {
        self.age = self.life;
    }
}

impl Puff {
    /// Current scale, 0..~1.15: pop in with overshoot, swell a little, shrink away.
    fn scale(&self) -> f32 {
        let t = self.progress().min(1.0);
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

/// Hover trail (2.3): sweeps slower than this (logical px/s) leave no puffs...
const TRAIL_MIN_SPEED: f32 = 220.0;
/// ...and puffs reach full size this much faster than that.
const TRAIL_FULL_SPEED: f32 = 900.0;
/// One puff per this many px swept.
const TRAIL_STEP: f32 = 15.0;
/// At the anime effect level, a little dark-aura bolt among the puffs per this many px swept
/// (6.3, user; anim/fx/trail.rs).
const BOLT_STEP: f32 = 50.0;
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
    /// Distance swept since the last puff, and since the last bolt.
    dist: f32,
    bolt_dist: f32,
}

impl Sweep {
    /// Once per frame: `pointer` = the mouse's x now (`None` = not over the bar, or trail
    /// off). If it swept fast enough since the last frame, drop puffs at height `y` along the
    /// way, one per `TRAIL_STEP` px, just behind it. Returns whether any were added.
    pub fn kick(&mut self, pointer: Option<f32>, dt: f32, y: f32, puffs: &mut Puffs) -> bool {
        let from = std::mem::replace(&mut self.from, pointer);
        let (Some(from), Some(now)) = (from, pointer) else {
            self.dist = 0.0;
            self.bolt_dist = 0.0;
            return false;
        };
        let moved = now - from;
        let speed = moved.abs() / dt.max(0.001); // logical px per second
        if speed < TRAIL_MIN_SPEED {
            self.dist = 0.0; // slow, careful moves leave no trail
            self.bolt_dist = 0.0;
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
        if fx::allows(Preset::Anime) {
            self.bolt_dist += moved.abs();
            while self.bolt_dist >= BOLT_STEP {
                self.bolt_dist -= BOLT_STEP;
                let x = now - dir * (self.bolt_dist + TRAIL_BEHIND + 4.0);
                puffs.bolts.spawn(x, y, dir, size);
                spawned = true;
            }
        }
        spawned
    }
}

pub struct Puffs {
    pool: Pool<Puff, CAPACITY>,
    rng: Rng,
    /// The trail's dark-aura bolts (anime level only), drawn over the puffs.
    bolts: TrailBolts,
}

impl Default for Puffs {
    fn default() -> Self {
        Self {
            // `LIFE` as the age = "dead": every slot starts free.
            pool: Pool::new(Puff {
                age: LIFE,
                life: LIFE,
                ..Default::default()
            }),
            rng: Rng::default(),
            bolts: TrailBolts::default(),
        }
    }
}

impl Puffs {
    /// A random number in `lo..hi`.
    fn random(&mut self, lo: f32, hi: f32) -> f32 {
        self.rng.range(lo, hi)
    }

    /// Kick up a puff at (`x`, `y`). `dir` = which way the mouse is going (−1 left, +1 right);
    /// the puff drifts the other way. `size` ≈ 0.7..1.3.
    pub fn spawn(&mut self, x: f32, y: f32, dir: f32, size: f32) {
        let vx = -dir * self.random(25.0, 55.0) * size;
        let vy = -self.random(RISE.0, RISE.1);
        self.spawn_moving(x, y, vx, vy, size, LIFE);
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
                LIFE,
            );
        }
    }

    /// A billowing cloud (6.3's click impact): `count` puffs fanned over `angles` (degrees,
    /// −90 = up) from (`x`, `y`), starting `start` px out, flying at `speed` px/s with `lift`
    /// px/s extra upwards, each `size` big (× the trail's) and living `life` seconds. Every pair
    /// is a random range. They merge into one outlined cloud like the trail's puffs.
    #[allow(clippy::too_many_arguments)] // one call site, reading like a recipe
    pub fn billow(
        &mut self,
        (x, y): (f32, f32),
        count: u32,
        angles: (f32, f32),
        start: (f32, f32),
        speed: (f32, f32),
        size: (f32, f32),
        life: (f32, f32),
        lift: f32,
    ) {
        let step = (angles.1 - angles.0) / count.max(1) as f32;
        for i in 0..count {
            let deg = angles.0 + step * (i as f32 + 0.5 + self.random(-0.3, 0.3));
            let (sin, cos) = deg.to_radians().sin_cos();
            let out = self.random(start.0, start.1);
            let v = self.random(speed.0, speed.1);
            let size = self.random(size.0, size.1);
            let life = self.random(life.0, life.1);
            self.spawn_moving(
                x + cos * out,
                y + sin * out,
                cos * v,
                sin * v - lift,
                size,
                life,
            );
        }
    }

    /// A puff at (`x`, `y`) drifting at (`vx`, `vy`) px/s (slowed down by drag).
    fn spawn_moving(&mut self, x: f32, y: f32, vx: f32, vy: f32, size: f32, life: f32) {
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
        // A free slot, or else the oldest puff (it's nearly gone anyway).
        let puff = Puff {
            x: x + self.random(-1.5, 1.5),
            y: y + self.random(-1.5, 1.5),
            vx,
            vy,
            age: 0.0,
            life,
            size: size * self.random(0.85, 1.1),
            lobes,
        };
        self.pool.spawn(puff);
    }

    /// Advance by `dt` seconds. Returns true while any puff is alive (keep drawing).
    pub fn step(&mut self, dt: f32) -> bool {
        let slow = (-DRAG * dt).exp(); // drag over this frame
        let mut any = false;
        for p in self.pool.live_mut() {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.vx *= slow;
            p.vy *= slow;
            p.age += dt;
            any |= p.alive();
        }
        any | self.bolts.step(dt)
    }

    /// Forget every puff (effect switched off).
    pub fn clear(&mut self) {
        self.pool.clear();
        self.bolts.clear();
    }

    /// Any puffs (or trail bolts) alive (still to be drawn)?
    pub fn any(&self) -> bool {
        self.pool.any() || self.bolts.any()
    }

    /// Every disc of every live puff, in drawing order: all ink outlines first, then all
    /// shade fills, then all light discs (see module docs). `f` gets (layer 0..3 = ink /
    /// shade / light, centre x, centre y, radius).
    fn each_disc(&self, mut f: impl FnMut(usize, f32, f32, f32)) {
        let live = || self.pool.live();
        // Each lobe as a circle: (centre x, centre y, radius).
        let circles = |p: &Puff| {
            let r = RADIUS * p.size * p.scale();
            p.lobes
                .map(|(dx, dy, k)| (p.x + dx * r, p.y + dy * r, k * r))
        };
        // The ink outline, as a *filled* disc reaching half an outline width past the lobe: the
        // shade fill on top covers its inner part, which leaves exactly the outline a stroke
        // would — and a stroked ellipse is the expensive kind (6.0a).
        for p in live() {
            // Outline grows with the puff, so tiny new puffs don't look all ink.
            let half = OUTLINE * p.scale().min(1.0) / 2.0;
            for (x, y, r) in circles(p) {
                f(0, x, y, r + half);
            }
        }
        for p in live() {
            for (x, y, r) in circles(p) {
                f(1, x, y, r);
            }
        }
        for p in live() {
            for (x, y, r) in circles(p) {
                let shift = r * HIGHLIGHT_SHIFT;
                f(2, x - shift, y - shift, r * HIGHLIGHT);
            }
        }
    }

    /// Draw the live puffs as Direct2D ellipses, on any render target — used by the drag
    /// window (ghost.rs), whose software target can't use the GPU discs of `paint_gpu`.
    pub fn paint(&self, dc: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush) {
        let colours = theme::dust();
        let mut layer = usize::MAX;
        self.each_disc(|l, x, y, r| unsafe {
            if l != layer {
                layer = l;
                brush.SetColor(&rgba(colours[l], 1.0));
            }
            let ellipse = D2D1_ELLIPSE {
                point: Vector2 { X: x, Y: y },
                radiusX: r,
                radiusY: r,
            };
            dc.FillEllipse(&ellipse, brush);
        });
    }

    /// Draw the live puffs on the dock's GPU context (dock and island): each disc is a
    /// pre-drawn disc image pasted at its size (6.0a). Up to 24 puffs × 3 lobes × 3 layers =
    /// 216 ellipses a frame were ~40% of the dock's CPU while sweeping; pasted images cost
    /// the CPU next to nothing (Direct2D batches them). Same colours, same order, same look.
    pub fn paint_gpu(&self, dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush) {
        if !self.any() {
            return;
        }
        DISCS.with(|d| {
            let mut discs = d.borrow_mut();
            // Made once, and again when the theme's dust colours change.
            let colours = theme::dust();
            if discs.as_ref().is_none_or(|d| d.colours != colours) {
                *discs = Discs::new(dc, colours)
                    .inspect_err(|e| eprintln!("dust discs: {e}"))
                    .ok();
            }
            let Some(discs) = &*discs else {
                return self.paint(dc, brush); // couldn't make them: ellipses still work
            };
            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            unsafe { dc.GetDpi(&mut dpi, &mut _dpi_y) };
            let k = dpi / 96.0;
            self.each_disc(|l, x, y, r| unsafe {
                // The smallest disc at least this big (in screen pixels): shrinking by less
                // than 2x keeps the edge smooth; one big disc shrunk 6x looked jagged.
                let level = DISC_RADII
                    .iter()
                    .position(|&radius| radius >= r * k)
                    .unwrap_or(DISC_RADII.len() - 1);
                // The image is a bit bigger than its disc (room for the antialiased edge).
                let h = r * disc_side(level) as f32 / 2.0 / DISC_RADII[level];
                let rect = D2D_RECT_F {
                    left: x - h,
                    top: y - h,
                    right: x + h,
                    bottom: y + h,
                };
                dc.DrawBitmap(
                    &discs.images[level][l],
                    Some(&rect),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            });
        });
        self.bolts.paint(dc); // over the clouds
    }
}

/// The disc images' radii in pixels, smallest first (like a texture's mipmaps): puff discs
/// are 2–15 px on screen, each drawn from the next bigger image.
const DISC_RADII: [f32; 4] = [2.5, 5.0, 10.0, 20.0];

/// A disc image's side in pixels: the disc plus a pixel of room for its antialiased edge.
fn disc_side(level: usize) -> u32 {
    (DISC_RADII[level] * 2.0).ceil() as u32 + 2
}

/// Antialiased disc images, per size and layer colour, made once on the dock's GPU context
/// (12 images, ~7 KB in all) — per set of colours (`theme::dust`: outline, shade, light).
struct Discs {
    images: [[ID2D1Bitmap1; 3]; DISC_RADII.len()],
    colours: [u32; 3],
}

impl Discs {
    fn new(dc: &ID2D1DeviceContext, colours: [u32; 3]) -> windows::core::Result<Self> {
        let disc = |level: usize, colour: u32| -> windows::core::Result<ID2D1Bitmap1> {
            let side = disc_side(level);
            // 96 DPI: one logical unit = one pixel of the image.
            let bitmap = cache::target_bitmap(dc, (side, side), 96.0)?;
            cache::paint_into(dc, &bitmap, |dc| unsafe {
                let brush = dc.CreateSolidColorBrush(&rgba(colour, 1.0), None)?;
                let c = side as f32 / 2.0;
                let ellipse = D2D1_ELLIPSE {
                    point: Vector2 { X: c, Y: c },
                    radiusX: DISC_RADII[level],
                    radiusY: DISC_RADII[level],
                };
                dc.FillEllipse(&ellipse, &brush);
                Ok(())
            })?;
            Ok(bitmap)
        };
        let level = |l| -> windows::core::Result<[ID2D1Bitmap1; 3]> {
            Ok([
                disc(l, colours[0])?,
                disc(l, colours[1])?,
                disc(l, colours[2])?,
            ])
        };
        Ok(Self {
            images: [level(0)?, level(1)?, level(2)?, level(3)?],
            colours,
        })
    }
}

thread_local! {
    /// Shared by the dock's and the island's trails (they draw on the same GPU context).
    static DISCS: RefCell<Option<Discs>> = const { RefCell::new(None) };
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
        assert_eq!(puffs.pool.slot(0).age, 0.0);
        assert!((puffs.pool.slot(0).x - 999.0).abs() < 2.0);
    }

    #[test]
    fn drift_goes_against_the_sweep() {
        let mut puffs = Puffs::default();
        puffs.spawn(100.0, 40.0, 1.0, 1.0); // mouse going right
        puffs.step(0.1);
        assert!(puffs.pool.slot(0).x < 100.0, "drifts left (behind)");
        assert!(puffs.pool.slot(0).y < 40.0, "drifts up");
        // Over its life it rises clearly, more than it falls behind: the trail slopes up (6.2).
        for _ in 0..20 {
            puffs.step(0.02);
        }
        let p = *puffs.pool.slot(0);
        assert!(40.0 - p.y > 8.0, "rose {}", 40.0 - p.y);
        assert!(40.0 - p.y > 100.0 - p.x, "rises more than it trails");
    }

    #[test]
    fn scale_pops_in_and_shrinks_to_nothing() {
        let mut p = Puff {
            life: LIFE,
            ..Default::default()
        };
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
        let live: Vec<&Puff> = puffs.pool.live().collect();
        assert_eq!(live.len(), 9);
        // Some left, some right, some above, some below the centre.
        assert!(live.iter().any(|p| p.x < 90.0) && live.iter().any(|p| p.x > 110.0));
        assert!(live.iter().any(|p| p.y < 90.0) && live.iter().any(|p| p.y > 105.0));
        while puffs.step(1.0 / 60.0) {}
        assert!(!puffs.any());
    }

    #[test]
    fn discs_come_ink_then_shade_then_light() {
        let mut puffs = Puffs::default();
        puffs.spawn(100.0, 40.0, 1.0, 1.0);
        puffs.spawn(140.0, 40.0, 1.0, 1.0);
        puffs.step(0.1); // grown in
        let mut discs = Vec::new();
        puffs.each_disc(|layer, x, y, r| discs.push((layer, x, y, r)));
        // 2 puffs x 3 lobes, per layer, layers in order (so fills cover inner outlines).
        assert_eq!(discs.len(), 18);
        let layers: Vec<usize> = discs.iter().map(|d| d.0).collect();
        assert!(layers.is_sorted(), "{layers:?}");
        // The ink disc reaches past its lobe's shade disc by half an outline: that ring is
        // the outline left showing.
        let (ink, shade) = (discs[0], discs[6]);
        assert_eq!((ink.1, ink.2), (shade.1, shade.2));
        assert!(ink.3 > shade.3 && ink.3 - shade.3 <= OUTLINE / 2.0 + 1e-4);
    }
}

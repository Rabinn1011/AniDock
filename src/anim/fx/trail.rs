//! Hover-trail bolts (6.3, user: "subtle red rods along with the clouds"): at the *anime*
//! effect level, small dark-aura bolts flicker among the dust trail's clouds: two red, then
//! one in the closing rings' dark purple, over and over (user, pre-6.6; green was tried and
//! "doesn't really match").
//!
//! Cheap by design: four bolt pictures per colour (the click impact's bolt shapes, fx/aura.rs)
//! are drawn once into small images, and each frame only pastes a few of them — turned and scaled,
//! flickering by switching picture every `FLICKER` seconds. Same shapes, no new geometry per
//! bolt (user: "it doesn't have to be a new shape like the click one"). Up to `CAPACITY` live
//! at once; nothing is allocated while they play.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_INTERPOLATION_MODE_LINEAR, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1StrokeStyle,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::aura::{bolt, round_stroke};
use super::pool::{Pool, Rng, Spent};
use crate::anim::ease_out_cubic;
use crate::render::{cache, rgba};
use crate::theme;

const CAPACITY: usize = 8;
/// Pictures to flicker between.
const VARIANTS: usize = 4;
const FLICKER: f32 = 0.05;
/// Seconds a bolt lives.
const LIFE: (f32, f32) = (0.22, 0.3);
/// On-screen length of a full-size bolt (logical px), before the sweep's size factor.
const LENGTH: f32 = 17.0;
/// The picture: `SIDE` px square at 96 DPI, the bolt `IMAGE_LENGTH` px long across its middle
/// (drawn ~2× bigger than shown, so it shrinks down smoothly).
const SIDE: u32 = 64;
const IMAGE_LENGTH: f32 = 48.0;
/// Stroke widths in the picture (px): black core, red rim around it, soft red glow.
const CORE: f32 = 3.2;
const RIM: f32 = CORE + 5.0;
const GLOW: f32 = CORE + 12.0;
/// The bolts point back along the trail and up its slope (degrees off horizontal), ± jitter.
const SLANT: f32 = 25.0;
const JITTER: f32 = 18.0;

#[derive(Clone, Copy, Default)]
struct TrailBolt {
    /// Middle (surface coordinates, logical px), speed (px/s), direction (degrees).
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    angle: f32,
    /// Seconds since spawned / to live.
    age: f32,
    life: f32,
    size: f32,
    seed: u32,
    /// In the closing rings' dark purple, not the red aura's.
    purple: bool,
}

impl Spent for TrailBolt {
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

impl TrailBolt {
    /// Size 0..1: snaps out, holds, shrinks away at the end.
    fn scale(&self) -> f32 {
        let t = self.progress().clamp(0.0, 1.0);
        if t < 0.15 {
            ease_out_cubic(t / 0.15)
        } else if t < 0.6 {
            1.0
        } else {
            let k = (t - 0.6) / 0.4;
            1.0 - k * k
        }
    }
}

pub struct TrailBolts {
    pool: Pool<TrailBolt, CAPACITY>,
    rng: Rng,
    /// Bolts spawned so far, mod `PATTERN`: says the next one's colour.
    turn: u8,
}

impl Default for TrailBolts {
    fn default() -> Self {
        Self {
            pool: Pool::new(TrailBolt::default()),
            rng: Rng::seeded(0xB017_7A11),
            turn: 0,
        }
    }
}

/// The colours go round in this many bolts: red, red, purple.
const PATTERN: u8 = 3;

/// How quickly their drift slows down (per second), like the dust's.
const DRAG: f32 = 5.0;

impl TrailBolts {
    /// A bolt at (`x`, `y`) behind a pointer going `dir` (−1 left, +1 right); `size` = the
    /// sweep's size factor (~0.7..1.3, faster = bigger).
    pub fn spawn(&mut self, x: f32, y: f32, dir: f32, size: f32) {
        // Pointing back along the trail (away from the pointer) and up its slope.
        let back = if dir > 0.0 { 180.0 + SLANT } else { -SLANT };
        let angle = back + self.rng.range(-JITTER, JITTER);
        let bolt = TrailBolt {
            x: x + self.rng.range(-2.0, 2.0),
            y: y + self.rng.range(-4.0, 0.0),
            vx: -dir * self.rng.range(20.0, 40.0),
            // Rising with the clouds.
            vy: -self.rng.range(50.0, 80.0),
            angle,
            age: 0.0,
            life: self.rng.range(LIFE.0, LIFE.1),
            size: size * self.rng.range(0.85, 1.15),
            seed: self.rng.next_u32(),
            purple: self.turn == PATTERN - 1,
        };
        self.turn = (self.turn + 1) % PATTERN;
        self.pool.spawn(bolt);
    }

    /// Advance by `dt`. Returns whether any still play.
    pub fn step(&mut self, dt: f32) -> bool {
        let slow = (-DRAG * dt).exp();
        for b in self.pool.live_mut() {
            b.x += b.vx * dt;
            b.y += b.vy * dt;
            b.vx *= slow;
            b.vy *= slow;
            b.age += dt;
        }
        self.pool.any()
    }

    pub fn any(&self) -> bool {
        self.pool.any()
    }

    pub fn clear(&mut self) {
        self.pool.clear();
    }

    /// Paste the live bolts (on the dock's GPU context).
    pub fn paint(&self, dc: &ID2D1DeviceContext) {
        if !self.any() {
            return;
        }
        IMAGES.with(|i| {
            let mut images = i.borrow_mut();
            // Made once, and again when the theme's aura colours change.
            let colours = [theme::aura(), theme::close_aura()];
            if images.as_ref().is_none_or(|i| i.colours != colours) {
                *images = Images::new(dc, colours)
                    .inspect_err(|e| eprintln!("trail bolts: {e}"))
                    .ok();
            }
            let Some(images) = &*images else { return };
            unsafe {
                let mut base = Matrix3x2::identity();
                dc.GetTransform(&mut base);
                for b in self.pool.live() {
                    let length = LENGTH * b.size * b.scale();
                    if length < 0.5 {
                        continue;
                    }
                    // Picture px → logical px.
                    let half = SIDE as f32 / 2.0 * length / IMAGE_LENGTH;
                    let rect = D2D_RECT_F {
                        left: b.x - half,
                        top: b.y - half,
                        right: b.x + half,
                        bottom: b.y + half,
                    };
                    let centre = Vector2 { X: b.x, Y: b.y };
                    dc.SetTransform(&(Matrix3x2::rotation_around(b.angle, centre) * base));
                    let flick = b.seed.wrapping_add((b.age / FLICKER) as u32) as usize;
                    let set = if b.purple {
                        &images.purple
                    } else {
                        &images.red
                    };
                    dc.DrawBitmap(
                        &set[flick % VARIANTS],
                        Some(&rect),
                        1.0,
                        D2D1_INTERPOLATION_MODE_LINEAR,
                        None,
                        None,
                    );
                }
                dc.SetTransform(&base);
            }
        });
    }
}

/// The bolt pictures, red and purple, for the theme's aura colours.
struct Images {
    red: [ID2D1Bitmap1; VARIANTS],
    purple: [ID2D1Bitmap1; VARIANTS],
    /// (rim / glow, core) of the red aura, then the purple one.
    colours: [[u32; 2]; 2],
}

thread_local! {
    /// Shared by the dock's and the island's trails (same GPU context).
    static IMAGES: RefCell<Option<Images>> = const { RefCell::new(None) };
}

impl Images {
    fn new(dc: &ID2D1DeviceContext, colours: [[u32; 2]; 2]) -> Result<Self> {
        let round = round_stroke(dc)?;
        // The same seed for both colours: the same four shapes, in red or purple.
        let set = |[rim, core]: [u32; 2]| -> Result<[ID2D1Bitmap1; VARIANTS]> {
            let mut rng = Rng::seeded(0x7EA1_B017);
            let mut picture = || picture(dc, &round, &mut rng, rim, core);
            Ok([picture()?, picture()?, picture()?, picture()?])
        };
        Ok(Self {
            red: set(colours[0])?,
            purple: set(colours[1])?,
            colours,
        })
    }
}

/// One bolt picture: a soft glow and rim in `rim`, the core in `core`.
fn picture(
    dc: &ID2D1DeviceContext,
    round: &ID2D1StrokeStyle,
    rng: &mut Rng,
    rim: u32,
    core: u32,
) -> Result<ID2D1Bitmap1> {
    let shape = bolt(dc, rng)?;
    let bitmap = cache::target_bitmap(dc, (SIDE, SIDE), 96.0)?;
    cache::paint_into(dc, &bitmap, |dc| unsafe {
        let brush = dc.CreateSolidColorBrush(&rgba(rim, 1.0), None)?;
        // The unit bolt runs from (0, 0) to (1, 0): centre it across the picture.
        let left = (SIDE as f32 - IMAGE_LENGTH) / 2.0;
        let mid = SIDE as f32 / 2.0;
        dc.SetTransform(
            &(Matrix3x2::scale(IMAGE_LENGTH, IMAGE_LENGTH) * Matrix3x2::translation(left, mid)),
        );
        // Widths in picture px, divided by the scale the shape is drawn at.
        for (colour, a, width) in [(rim, 0.28, GLOW), (rim, 1.0, RIM), (core, 1.0, CORE)] {
            brush.SetColor(&rgba(colour, a));
            dc.DrawGeometry(&shape, &brush, width / IMAGE_LENGTH, round);
        }
        Ok(())
    })?;
    Ok(bitmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bolts_point_back_up_the_trail_and_end() {
        let mut bolts = TrailBolts::default();
        bolts.spawn(100.0, 40.0, 1.0, 1.0); // pointer going right
        let b = *bolts.pool.slot(0);
        // Pointing left and up: 180° + slant (± jitter), clockwise = up on screen.
        assert!(
            (180.0..=180.0 + SLANT + JITTER).contains(&b.angle),
            "{}",
            b.angle
        );
        bolts.spawn(100.0, 40.0, -1.0, 1.0);
        assert!(bolts.pool.slot(1).angle <= 0.0);
        bolts.spawn(100.0, 40.0, 1.0, 1.0);
        bolts.spawn(100.0, 40.0, 1.0, 1.0);
        // Red, red, purple, and round again.
        let purple: Vec<bool> = (0..4).map(|i| bolts.pool.slot(i).purple).collect();
        assert_eq!(purple, [false, false, true, false]);
        let mut frames = 0;
        while bolts.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 30, "never ended");
        }
        let b = bolts.pool.slot(0);
        assert!(b.y < 40.0, "rose with the clouds");
    }
}

//! The click impact's dark aura (6.3, user): a crackling shockwave ring and black lightning
//! bolts, each a near-black core with a blood-red rim and a soft red glow (theme `aura`,
//! `aura_core`). Our own design from general manga visual language (dark crackling energy);
//! no shapes or recipes from anywhere else.
//!
//! The jagged shapes are made once — a few variations of a unit-size ring and bolt — and each
//! frame only stroked, scaled and turned into place. A bolt or ring *flickers* by switching to
//! another variation every `FLICKER` seconds, like crackling electricity. Strokes keep their
//! on-screen width under the scaling: the width is divided by the scale.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_DASH_STYLE_SOLID, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, ID2D1DeviceContext, ID2D1PathGeometry, ID2D1SolidColorBrush,
    ID2D1StrokeStyle,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::particle::{Kind, Particle, Tint};
use super::pool::{Rng, Spent};
use crate::render::rgba;
use crate::theme;

/// Seconds between a bolt's (or ring's) shape changes.
const FLICKER: f32 = 0.05;
const BOLTS: usize = 8;
const RINGS: usize = 4;
/// Points around a ring.
const RING_POINTS: usize = 40;
/// The main ring's size in the impact: thicker rings above it, thinner below.
const RING_REFERENCE: f32 = 44.0;
/// A bolt's black core this wide (logical px) at a reference length...
const BOLT_WIDTH: f32 = 2.6;
const BOLT_REFERENCE: f32 = 46.0;

pub struct Aura {
    bolts: [ID2D1PathGeometry; BOLTS],
    rings: [ID2D1PathGeometry; RINGS],
    /// Round ends and corners: the bolts' zigzags stay blobby, like inked strokes.
    round: ID2D1StrokeStyle,
}

impl Aura {
    pub fn new(dc: &ID2D1DeviceContext) -> Result<Self> {
        let mut rng = Rng::seeded(0x5EED_A0A0);
        let bolt = |rng: &mut Rng| bolt(dc, rng);
        let ring = |rng: &mut Rng| ring(dc, rng);
        let round = round_stroke(dc)?;
        Ok(Self {
            bolts: [
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
                bolt(&mut rng)?,
            ],
            rings: [
                ring(&mut rng)?,
                ring(&mut rng)?,
                ring(&mut rng)?,
                ring(&mut rng)?,
            ],
            round,
        })
    }

    /// Draw a ring or bolt particle (anything else: nothing).
    pub unsafe fn draw(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        p: &Particle,
        base: &Matrix3x2,
    ) {
        let t = p.progress().clamp(0.0, 1.0);
        // The shape now: its own variation, moving on every FLICKER seconds.
        let variant = p.seed.wrapping_add((p.age / FLICKER) as u32) as usize;
        let at = Matrix3x2::translation(p.x, p.y);
        let (shape, scale, transform, core, alpha) = match p.kind {
            Kind::Ring | Kind::Halo | Kind::Implode => {
                let r = p.radius();
                // Thick while small, thinning as it spreads (or thickening as it closes in).
                let thick = if p.kind == Kind::Implode { t } else { 1.0 - t };
                let core = (1.3 + 5.0 * thick) * (p.size / RING_REFERENCE).sqrt();
                let transform = Matrix3x2::scale(r, r) * at;
                (
                    &self.rings[variant % RINGS],
                    r,
                    transform,
                    core,
                    p.opacity(),
                )
            }
            Kind::Bolt => {
                let length = p.radius(); // grows to full length at the start
                // Full width, then thinning away over the second half of its life.
                let thin = if t < 0.45 {
                    1.0
                } else {
                    let k = (t - 0.45) / 0.55;
                    1.0 - k * k
                };
                let core = BOLT_WIDTH * thin * (p.size / BOLT_REFERENCE).sqrt().max(0.5);
                let turn = Matrix3x2::rotation(p.angle);
                let transform = Matrix3x2::scale(length, length) * turn * at;
                (&self.bolts[variant % BOLTS], length, transform, core, 1.0)
            }
            _ => return,
        };
        if scale < 0.5 || core < 0.05 {
            return;
        }
        let (glow, core_colour) = match (p.tint, p.kind) {
            // The halo in the clouds' colours instead: violet glow and rim, white core.
            (Tint::Dark | Tint::Close, Kind::Halo) => (theme::dust()[1], 0xFFFFFF),
            (Tint::Close, _) => {
                let [violet, black] = theme::close_aura();
                (violet, black)
            }
            (Tint::Dark | Tint::Ember, _) => {
                let [red, black] = theme::aura();
                (red, black)
            }
            // Green glow and rim; the halo's core white, the rest pale yellow-green.
            (Tint::Open, kind) => {
                let [green, pale] = theme::open_aura();
                (green, if kind == Kind::Halo { 0xFFFFFF } else { pale })
            }
        };
        let colour = |hex: u32, a: f32| -> D2D1_COLOR_F { rgba(hex, a * alpha) };
        unsafe {
            dc.SetTransform(&(transform * *base));
            // Back to front: soft red glow, red rim, black core. Widths are on-screen px,
            // divided by the scale the shape is drawn at.
            for (hex, a, width) in [
                (glow, 0.28, core + 9.0),
                (glow, 1.0, core + 3.5),
                (core_colour, 1.0, core),
            ] {
                brush.SetColor(&colour(hex, a));
                dc.DrawGeometry(shape, brush, width / scale, &self.round);
            }
        }
    }
}

/// Round ends and corners for strokes: zigzags stay blobby, like inked strokes.
pub(super) fn round_stroke(dc: &ID2D1DeviceContext) -> Result<ID2D1StrokeStyle> {
    unsafe {
        dc.GetFactory()?.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            },
            None,
        )
    }
}

/// A unit bolt: from (0, 0) out to about (1, 0), zigzagging, with a fork off its middle (and
/// sometimes a second, smaller one near its end).
pub(super) fn bolt(dc: &ID2D1DeviceContext, rng: &mut Rng) -> Result<ID2D1PathGeometry> {
    const STEPS: usize = 6;
    let mut main = [(0.0f32, 0.0f32); STEPS + 1];
    let mut side = if rng.range(0.0, 1.0) < 0.5 { 1.0 } else { -1.0 };
    for (i, p) in main.iter_mut().enumerate().skip(1) {
        let x = i as f32 / STEPS as f32 + rng.range(-0.03, 0.03);
        // Sharp zigzags: each kink to the other side of the line.
        *p = (x.min(1.0), side * rng.range(0.04, 0.12));
        side = -side;
    }
    let fork = |rng: &mut Rng, from: (f32, f32), length: f32| {
        let turn =
            rng.range(25.0, 45.0).to_radians() * if rng.range(0.0, 1.0) < 0.5 { -1.0 } else { 1.0 };
        let (sin, cos) = turn.sin_cos();
        let mut points = [from; 4];
        for (k, p) in points.iter_mut().enumerate().skip(1) {
            let d = length * k as f32 / 3.0;
            let wobble = rng.range(-0.04, 0.04);
            *p = (
                from.0 + cos * d - sin * wobble,
                from.1 + sin * d + cos * wobble,
            );
        }
        points
    };
    // (Each random number in its own line: `rng` can only be lent out once at a time.)
    let (at, length) = (rng.range(2.0, 3.99) as usize, rng.range(0.32, 0.48));
    let first = fork(rng, main[at], length);
    let second = if rng.range(0.0, 1.0) < 0.5 {
        let length = rng.range(0.18, 0.26);
        Some(fork(rng, main[4], length))
    } else {
        None
    };
    let point = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        let line = |points: &[(f32, f32)]| {
            sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            for &p in &points[1..] {
                sink.AddLine(point(p));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        };
        line(&main);
        line(&first);
        if let Some(second) = &second {
            line(second);
        }
        sink.Close()?;
        Ok(geometry)
    }
}

/// A unit ring that crackles: its radius wavers a little all round, with a few spikes.
fn ring(dc: &ID2D1DeviceContext, rng: &mut Rng) -> Result<ID2D1PathGeometry> {
    let spikes = [
        rng.range(0.0, RING_POINTS as f32) as usize,
        rng.range(0.0, RING_POINTS as f32) as usize,
        rng.range(0.0, RING_POINTS as f32) as usize,
    ];
    let point = |i: usize, r: f32| {
        let a = i as f32 / RING_POINTS as f32 * std::f32::consts::TAU;
        Vector2 {
            X: a.cos() * r,
            Y: a.sin() * r,
        }
    };
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(0, 1.0), D2D1_FIGURE_BEGIN_HOLLOW);
        for i in 1..RING_POINTS {
            let spike = if spikes.contains(&i) {
                rng.range(0.08, 0.14)
            } else {
                0.0
            };
            sink.AddLine(point(i, 1.0 + rng.range(-0.04, 0.04) + spike));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

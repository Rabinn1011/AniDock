//! Emote marks (6.7, anime level): "!", a sweat drop and an anger vein beside an icon — the
//! marks manga draw beside a character's head. Our own drawings of those general symbols.
//!
//! Like the other sprites, each is drawn once into a small image and only pasted per frame.
//! Same ink as the lettering (fx/lettering.rs): a violet drop shadow, a thick ink outline, then
//! the mark's own colour — the theme's attention colour for "!", sky blue for sweat, the
//! aura's red for the vein. Re-made when the theme or the display scale changes; nothing is
//! made until the first mark shows.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
    D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINE_JOIN_ROUND,
    D2D1_QUADRATIC_BEZIER_SEGMENT, D2D1_STROKE_STYLE_PROPERTIES, ID2D1Bitmap1, ID2D1DeviceContext,
    ID2D1PathGeometry, ID2D1StrokeStyle,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::particle::{Emote, Particle};
use crate::render::{cache, rgba};
use crate::theme::{self, Role};

/// The marks' radius the images are drawn for (logical px); others are pasted scaled.
const RADIUS: f32 = 12.0;
/// Drawn this much sharper than needed (the pop overshoots; throbbing grows them a bit).
const SHARPNESS: f32 = 1.5;
/// Room around the unit shape (radius 1) for the outline and the shadow, as a fraction.
const MARGIN: f32 = 0.35;
/// Ink outline width and shadow offset, as fractions of the radius.
const OUTLINE: f32 = 0.2;
const SHADOW: f32 = 0.12;
/// Sweat is sky blue in every theme (a drop of water; no theme colour means that).
const SWEAT: u32 = 0x8FD6FF;

struct Marks {
    /// In `Emote::ALL` order; `None` if one couldn't be drawn.
    images: Vec<Option<ID2D1Bitmap1>>,
    stamp: u32,
    scale: f32,
}

thread_local! {
    static MARKS: RefCell<Option<Marks>> = const { RefCell::new(None) };
}

/// Draw the emote particles in `marks`. `base` = the context's transform, `scale` = the
/// display scale.
pub fn paint<'a>(
    dc: &ID2D1DeviceContext,
    marks: impl Iterator<Item = &'a Particle>,
    base: &Matrix3x2,
    scale: f32,
) {
    MARKS.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell
            .as_ref()
            .is_none_or(|m| m.stamp != theme::stamp() || m.scale != scale)
        {
            *cell = Some(Marks {
                images: Emote::ALL
                    .iter()
                    .map(|&e| {
                        draw(dc, e, scale)
                            .inspect_err(|err| eprintln!("emote {e:?}: {err}"))
                            .ok()
                    })
                    .collect(),
                stamp: theme::stamp(),
                scale,
            });
        }
        let Some(all) = &*cell else { return };
        for p in marks {
            let super::particle::Kind::Emote(emote) = p.kind else {
                continue;
            };
            let i = Emote::ALL.iter().position(|&e| e == emote).unwrap_or(0);
            let Some(image) = all.images.get(i).and_then(Option::as_ref) else {
                continue;
            };
            let r = p.radius();
            if r < 0.1 {
                continue;
            }
            let h = r * (1.0 + MARGIN);
            let rect = D2D_RECT_F {
                left: p.x - h,
                top: p.y - h,
                right: p.x + h,
                bottom: p.y + h,
            };
            let turn = match emote {
                // A surprised wobble that dies down.
                Emote::Alert => 14.0 * (p.age * 22.0).sin() * (-p.age * 3.5).exp(),
                // The drop leans away from the icon.
                Emote::Sweat => 18.0,
                Emote::Vein => 0.0,
            };
            let centre = Vector2 { X: p.x, Y: p.y };
            unsafe {
                dc.SetTransform(&(Matrix3x2::rotation_around(turn, centre) * *base));
                dc.DrawBitmap(
                    image,
                    Some(&rect),
                    1.0,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    None,
                    None,
                );
            }
        }
        unsafe { dc.SetTransform(base) };
    });
}

/// One mark's image: shadow, ink outline, colour (and a highlight on the drop).
fn draw(dc: &ID2D1DeviceContext, emote: Emote, scale: f32) -> Result<ID2D1Bitmap1> {
    let k = scale * SHARPNESS;
    let side = 2.0 * RADIUS * (1.0 + MARGIN);
    let px = (side * k).ceil() as u32;
    let bitmap = cache::target_bitmap(dc, (px, px), 96.0 * k)?;
    let [ink, violet, _] = theme::dust();
    let colour = |c: u32| -> D2D1_COLOR_F { rgba(c, 1.0) };
    unsafe {
        let factory = dc.GetFactory()?;
        let round: ID2D1StrokeStyle = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            },
            None,
        )?;
        let mid = side / 2.0;
        // Unit shapes (radius 1) → RADIUS px around the image's middle, nudged by (dx, dy).
        let place = |dc: &ID2D1DeviceContext, dx: f32, dy: f32| {
            dc.SetTransform(
                &(Matrix3x2::scale(RADIUS, RADIUS) * Matrix3x2::translation(mid + dx, mid + dy)),
            );
        };
        let shadow = SHADOW * RADIUS;
        // Stroke widths are in unit-shape units (the transform scales them too).
        let outline = OUTLINE;
        cache::paint_into(dc, &bitmap, |dc| {
            let brush = dc.CreateSolidColorBrush(&colour(violet), None)?;
            match emote {
                Emote::Alert | Emote::Sweat => {
                    let shapes = if emote == Emote::Alert {
                        alert(dc)?
                    } else {
                        vec![drop(dc)?]
                    };
                    let fill = if emote == Emote::Alert {
                        theme::rgb(Role::Warn)
                    } else {
                        SWEAT
                    };
                    for (dx, dy, c, line) in [
                        (shadow, shadow, violet, true),
                        (0.0, 0.0, ink, true),
                        (0.0, 0.0, fill, false),
                    ] {
                        place(dc, dx, dy);
                        brush.SetColor(&colour(c));
                        for s in &shapes {
                            if line {
                                dc.DrawGeometry(s, &brush, outline * 2.0, &round);
                            }
                            dc.FillGeometry(s, &brush, None);
                        }
                    }
                    if emote == Emote::Sweat {
                        // A glint of light on the drop's left side.
                        place(dc, 0.0, 0.0);
                        brush.SetColor(&colour(0xFFFFFF));
                        dc.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: Vector2 { X: -0.26, Y: 0.38 },
                                radiusX: 0.11,
                                radiusY: 0.2,
                            },
                            &brush,
                        );
                    }
                }
                Emote::Vein => {
                    // Thick strokes: violet shadow, ink rim, red core.
                    let veins = vein(dc)?;
                    const CORE: f32 = 0.26;
                    for (dx, dy, c, width) in [
                        (shadow, shadow, violet, CORE + outline * 2.0),
                        (0.0, 0.0, ink, CORE + outline * 2.0),
                        (0.0, 0.0, theme::aura()[0], CORE),
                    ] {
                        place(dc, dx, dy);
                        brush.SetColor(&colour(c));
                        dc.DrawGeometry(&veins, &brush, width, &round);
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(bitmap)
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// "!": a bar wide and rounded at the top, narrowing down, and a dot below.
fn alert(dc: &ID2D1DeviceContext) -> Result<Vec<ID2D1PathGeometry>> {
    unsafe {
        let factory = dc.GetFactory()?;
        let bar = factory.CreatePathGeometry()?;
        let sink = bar.Open()?;
        sink.BeginFigure(point(-0.27, -0.82), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
            point1: point(0.0, -1.08),
            point2: point(0.27, -0.82),
        });
        sink.AddLine(point(0.11, 0.3));
        sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
            point1: point(0.0, 0.4),
            point2: point(-0.11, 0.3),
        });
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        let dot = factory.CreatePathGeometry()?;
        let sink = dot.Open()?;
        // A circle as two half-circle curves (path geometries have no circle figure).
        let (cy, r) = (0.7, 0.17);
        sink.BeginFigure(point(-r, cy), D2D1_FIGURE_BEGIN_FILLED);
        for (c1, c2, end) in [
            ((-r, cy - r * 1.33), (r, cy - r * 1.33), (r, cy)),
            ((r, cy + r * 1.33), (-r, cy + r * 1.33), (-r, cy)),
        ] {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point(c1.0, c1.1),
                point2: point(c2.0, c2.1),
                point3: point(end.0, end.1),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(vec![bar, dot])
    }
}

/// A teardrop, point up.
fn drop(dc: &ID2D1DeviceContext) -> Result<ID2D1PathGeometry> {
    unsafe {
        let shape = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = shape.Open()?;
        sink.BeginFigure(point(0.0, -1.0), D2D1_FIGURE_BEGIN_FILLED);
        for (c1, c2, end) in [
            ((0.22, -0.55), (0.62, -0.1), (0.62, 0.32)),
            ((0.62, 0.74), (0.33, 0.98), (0.0, 0.98)),
            ((-0.33, 0.98), (-0.62, 0.74), (-0.62, 0.32)),
            ((-0.62, -0.1), (-0.22, -0.55), (0.0, -1.0)),
        ] {
            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                point1: point(c1.0, c1.1),
                point2: point(c2.0, c2.1),
                point3: point(end.0, end.1),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(shape)
    }
}

/// The anger vein: four curved strokes, one per corner, each bowing in towards the middle —
/// together a broken cross.
fn vein(dc: &ID2D1DeviceContext) -> Result<ID2D1PathGeometry> {
    unsafe {
        let shape = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = shape.Open()?;
        // The top-right one; the others are it turned by 90°, 180°, 270°.
        let (from, bend, to) = ((0.16, -0.78), (0.26, -0.26), (0.78, -0.16));
        for quarter in 0..4 {
            let turn = |(x, y): (f32, f32)| match quarter {
                0 => point(x, y),
                1 => point(-y, x),
                2 => point(-x, -y),
                _ => point(y, -x),
            };
            sink.BeginFigure(turn(from), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: turn(bend),
                point2: turn(to),
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(shape)
    }
}

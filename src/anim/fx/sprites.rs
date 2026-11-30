//! Drawing particles. Stars, shards, speed lines and glints are drawn once into small images
//! (at a few sizes, like a texture's mipmaps), and each frame only *pasted* — turned and
//! scaled. 6.0a found that pasted images cost the CPU next to nothing (Direct2D batches them),
//! while the same shapes drawn as geometry each frame were ~40% of a sweep's CPU. The aura's
//! rings and bolts (fx/aura.rs) are stroked shapes, and the flash a plain disc: they change
//! thickness as they grow, which a scaled picture can't (a few per click).
//!
//! Look (our own, from general manga language): thick dark ink outlines (the dust clouds'
//! outline colour), the clouds' violet and lavender, white-hot cores, cel-shaded facets. The images are
//! re-made when the theme's colours (or the light/dark content flip, 6.2b) change:
//! `theme::stamp`.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_QUADRATIC_BEZIER_SEGMENT, ID2D1Bitmap1,
    ID2D1DeviceContext, ID2D1PathGeometry, ID2D1SolidColorBrush,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use super::aura::Aura;
use super::particle::{Kind, Particle, Tint};
use crate::render::{cache, rgba};
use crate::theme;

/// The images' radii in pixels, smallest first. Particles are ~1–25 px on screen; each is
/// pasted from the smallest image at least its size (shrinking by less than 2× stays smooth).
const RADII: [f32; 4] = [4.0, 8.0, 16.0, 32.0];

/// An image's side in pixels: the shape plus a pixel of room for its antialiased edge.
fn side(level: usize) -> u32 {
    (RADII[level] * 2.0).ceil() as u32 + 2
}

/// The colours effects are drawn in, for the theme in use.
#[derive(Clone, Copy)]
struct Colours {
    ink: D2D1_COLOR_F,
    /// The body of stars and shards, the glints' rim: the dust clouds' violet shade (user:
    /// purple-white, like the hover trail's clouds).
    violet: D2D1_COLOR_F,
    white: D2D1_COLOR_F,
    /// The cel-shaded light facet of shards (the dust clouds' light tone).
    light: D2D1_COLOR_F,
}

impl Colours {
    fn now() -> Self {
        let [outline, violet, light] = theme::dust();
        Self {
            ink: rgba(outline, 1.0),
            violet: rgba(violet, 1.0),
            white: rgba(0xFFFFFF, 1.0),
            light: rgba(light, 1.0),
        }
    }
}

struct Sprites {
    /// Per kind (in `Kind::SPRITES` order), per size.
    images: [[ID2D1Bitmap1; RADII.len()]; Kind::SPRITES.len()],
    /// The aura's ring and bolt shapes (fx/aura.rs).
    aura: Aura,
    stamp: u32,
}

thread_local! {
    static SPRITES: RefCell<Option<Sprites>> = const { RefCell::new(None) };
}

/// Shapes of radius ~1 around (0, 0), long axis along +x (the way shards and lines fly).
struct Shapes {
    star: ID2D1PathGeometry,
    thin_star: ID2D1PathGeometry,
    diamond: ID2D1PathGeometry,
    facet: ID2D1PathGeometry,
    spindle: ID2D1PathGeometry,
}

impl Shapes {
    fn new(dc: &ID2D1DeviceContext) -> Result<Self> {
        Ok(Self {
            star: star(dc, 0.16)?,
            thin_star: star(dc, 0.06)?,
            // A long crystal, and its upper (lit) half.
            diamond: polygon(dc, &[(1.0, 0.0), (0.0, 0.38), (-1.0, 0.0), (0.0, -0.38)])?,
            facet: polygon(dc, &[(0.8, -0.02), (0.0, -0.26), (-0.8, -0.02)])?,
            // A speed line: sharp tip outwards (+x), fattest a little behind it, tapering back.
            spindle: polygon(
                dc,
                &[
                    (1.0, 0.0),
                    (0.35, 0.15),
                    (-0.4, 0.09),
                    (-1.0, 0.0),
                    (-0.4, -0.09),
                    (0.35, -0.15),
                ],
            )?,
        })
    }
}

impl Sprites {
    fn new(dc: &ID2D1DeviceContext) -> Result<Self> {
        let shapes = Shapes::new(dc)?;
        let c = Colours::now();
        let image = |kind: Kind, level: usize| -> Result<ID2D1Bitmap1> {
            let px = side(level);
            // 96 DPI: one logical unit = one pixel of the image.
            let bitmap = cache::target_bitmap(dc, (px, px), 96.0)?;
            let mid = px as f32 / 2.0;
            let r = RADII[level];
            cache::paint_into(dc, &bitmap, |dc| unsafe {
                let brush = dc.CreateSolidColorBrush(&c.ink, None)?;
                // Fill `shape` scaled by (`sx`, `sy`) of the radius, in `colour`.
                let fill = |shape: &ID2D1PathGeometry, sx: f32, sy: f32, colour: &D2D1_COLOR_F| {
                    brush.SetColor(colour);
                    dc.SetTransform(
                        &(Matrix3x2::scale(r * sx, r * sy) * Matrix3x2::translation(mid, mid)),
                    );
                    dc.FillGeometry(shape, &brush, None);
                };
                match kind {
                    // Ink outline, violet body, white-hot core.
                    Kind::Star => {
                        fill(&shapes.star, 1.0, 1.0, &c.ink);
                        fill(&shapes.star, 0.76, 0.76, &c.violet);
                        fill(&shapes.star, 0.36, 0.36, &c.white);
                    }
                    // Ink outline, violet crystal, lavender facet on its upper half.
                    Kind::Shard => {
                        fill(&shapes.diamond, 1.0, 1.0, &c.ink);
                        fill(&shapes.diamond, 0.84, 0.66, &c.violet);
                        fill(&shapes.facet, 1.0, 1.0, &c.light);
                    }
                    // Ink stroke with a white core: reads over dark and light backdrops.
                    Kind::Line => {
                        fill(&shapes.spindle, 1.0, 1.0, &c.ink);
                        fill(&shapes.spindle, 0.86, 0.5, &c.white);
                    }
                    // Light only: a twinkle, violet rim, white cross.
                    Kind::Glint => {
                        fill(&shapes.thin_star, 1.0, 1.0, &c.violet);
                        fill(&shapes.thin_star, 0.8, 0.8, &c.white);
                    }
                    Kind::Ring
                    | Kind::Halo
                    | Kind::Implode
                    | Kind::Bolt
                    | Kind::Flash
                    | Kind::Word(_)
                    | Kind::Emote(_) => {}
                }
                Ok(())
            })?;
            Ok(bitmap)
        };
        let sizes = |kind| -> Result<[ID2D1Bitmap1; RADII.len()]> {
            Ok([
                image(kind, 0)?,
                image(kind, 1)?,
                image(kind, 2)?,
                image(kind, 3)?,
            ])
        };
        Ok(Self {
            images: [
                sizes(Kind::Star)?,
                sizes(Kind::Shard)?,
                sizes(Kind::Line)?,
                sizes(Kind::Glint)?,
            ],
            aura: Aura::new(dc)?,
            stamp: theme::stamp(),
        })
    }

    fn of(&self, kind: Kind) -> Option<&[ID2D1Bitmap1; RADII.len()]> {
        let i = Kind::SPRITES.iter().position(|&k| k == kind)?;
        Some(&self.images[i])
    }
}

/// A four-point star of radius 1, its sides curving in (`pinch`: the curves' control point
/// as a fraction of the radius; smaller = thinner arms).
fn star(dc: &ID2D1DeviceContext, pinch: f32) -> Result<ID2D1PathGeometry> {
    let point = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let k = pinch;
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(0.0, -1.0), D2D1_FIGURE_BEGIN_FILLED);
        // Top → right → bottom → left → top, each side a curve pulled in towards the centre.
        let sides = [
            ((k, -k), (1.0, 0.0)),
            ((k, k), (0.0, 1.0)),
            ((-k, k), (-1.0, 0.0)),
            ((-k, -k), (0.0, -1.0)),
        ];
        for ((cx, cy), (x, y)) in sides {
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: point(cx, cy),
                point2: point(x, y),
            });
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

/// A closed straight-sided shape through `points`.
fn polygon(dc: &ID2D1DeviceContext, points: &[(f32, f32)]) -> Result<ID2D1PathGeometry> {
    let point = |(x, y): (f32, f32)| Vector2 { X: x, Y: y };
    unsafe {
        let geometry = dc.GetFactory()?.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_FILLED);
        for &p in &points[1..] {
            sink.AddLine(point(p));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

/// Draw `particles` (all of them; the pool hands over its live ones), back to front by kind.
pub fn paint<'a>(dc: &ID2D1DeviceContext, particles: impl Iterator<Item = &'a Particle> + Clone) {
    SPRITES.with(|s| {
        let mut sprites = s.borrow_mut();
        if sprites.as_ref().is_none_or(|s| s.stamp != theme::stamp()) {
            *sprites = Sprites::new(dc)
                .inspect_err(|e| eprintln!("fx sprites: {e}"))
                .ok();
        }
        let Some(sprites) = &*sprites else { return };
        unsafe {
            let Ok(brush) = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None) else {
                return;
            };
            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _dpi_y);
            let k = dpi / 96.0;
            let mut base = Matrix3x2::identity();
            dc.GetTransform(&mut base);
            let colours = Colours::now();
            for kind in Kind::LAYERS {
                for p in particles.clone().filter(|p| p.kind == kind) {
                    let r = p.radius();
                    if r < 0.1 {
                        continue; // (popping in from nothing, or nearly gone)
                    }
                    match (kind, sprites.of(kind)) {
                        (_, Some(images)) => paste(dc, images, p, r, k, &base),
                        (Kind::Ring | Kind::Halo | Kind::Implode | Kind::Bolt, None) => {
                            sprites.aura.draw(dc, &brush, p, &base)
                        }
                        _ => flash(dc, &brush, &colours, p, r, &base),
                    }
                }
            }
            // Emote marks over the effects (6.7)...
            let marks = particles
                .clone()
                .filter(|p| matches!(p.kind, Kind::Emote(_)));
            if marks.clone().next().is_some() {
                super::emotes::paint(dc, marks, &base, k);
            }
            // ...and lettering last: manga letters sit on top of the action.
            let words = particles.filter(|p| matches!(p.kind, Kind::Word(_)));
            if words.clone().next().is_some() {
                super::lettering::paint(dc, words, &base, k);
            }
            dc.SetTransform(&base);
        }
    });
}

/// Paste a sprite particle: the smallest image at least its size, turned to its angle.
unsafe fn paste(
    dc: &ID2D1DeviceContext,
    images: &[ID2D1Bitmap1; RADII.len()],
    p: &Particle,
    r: f32,
    k: f32,
    base: &Matrix3x2,
) {
    let level = RADII
        .iter()
        .position(|&radius| radius >= r * k)
        .unwrap_or(RADII.len() - 1);
    // The image is a bit bigger than its shape (room for the antialiased edge).
    let h = r * side(level) as f32 / 2.0 / RADII[level];
    let rect = D2D_RECT_F {
        left: p.x - h,
        top: p.y - h,
        right: p.x + h,
        bottom: p.y + h,
    };
    let centre = Vector2 { X: p.x, Y: p.y };
    unsafe {
        // Turn first, then whatever the context already does.
        dc.SetTransform(&(Matrix3x2::rotation_around(p.angle, centre) * *base));
        dc.DrawBitmap(
            &images[level],
            Some(&rect),
            1.0,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
}

/// Draw the flash: a lavender-white disc fading out.
unsafe fn flash(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    c: &Colours,
    p: &Particle,
    r: f32,
    base: &Matrix3x2,
) {
    let alpha = p.opacity();
    let ellipse = D2D1_ELLIPSE {
        point: Vector2 { X: p.x, Y: p.y },
        radiusX: r,
        radiusY: r,
    };
    let with = |colour: D2D1_COLOR_F, a: f32| D2D1_COLOR_F {
        a: colour.a * a,
        ..colour
    };
    // Lavender-white, like the clouds' light top; or the opening aura's pale core, or gold.
    let colour = match p.tint {
        Tint::Dark | Tint::Close => c.light,
        Tint::Open => rgba(theme::open_aura()[1], 1.0),
        Tint::Ember => rgba(theme::embers(), 1.0),
    };
    unsafe {
        dc.SetTransform(base);
        brush.SetColor(&with(colour, alpha));
        dc.FillEllipse(&ellipse, brush);
    }
}

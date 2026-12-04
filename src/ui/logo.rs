//! The app's logo, "Lens" (P.1b, the user's pick of four original marks): a dock bar with its
//! middle icon grown into a bubble — what the dock does. It replaced a four-point sparkle that
//! read as a generic "AI assistant" glyph.
//!
//! The shape is described once here, as plain data: a few circles and one pill, layered. Three
//! painters read it: the Start button (ui/dock/paint.rs, Direct2D shapes, made once), the tray
//! icon (shell/trayicon.rs, `pixels` below: no Direct2D there) and, at build time, the exe's
//! icon (tools/exe_icon.rs). A `Hole` really cuts through what's under it, so what's behind
//! (the tray, the icon's plate) shows in the gaps.

/// How a layer is painted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Paint {
    /// The logo's colour (the accent).
    Accent,
    /// Cut out of the layers before it.
    Hole,
    /// The bubble's small highlight (white).
    Highlight,
}

/// A layer's shape, in the logo's unit box (−1..1; the logo is wider than tall).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    /// A rounded bar: rounded by half its height at both ends.
    Pill {
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    },
    Circle {
        x: f32,
        y: f32,
        r: f32,
    },
}

impl Shape {
    pub fn contains(self, px: f32, py: f32) -> bool {
        match self {
            Shape::Pill {
                left,
                top,
                right,
                bottom,
            } => {
                let r = (bottom - top) / 2.0;
                // The nearest point on the bar's middle line; inside = within r of it.
                let cx = px.clamp(left + r, right - r);
                let cy = top + r;
                (px - cx).powi(2) + (py - cy).powi(2) <= r * r
            }
            Shape::Circle { x, y, r } => (px - x).powi(2) + (py - y).powi(2) <= r * r,
        }
    }
}

/// The layers, back to front: the bar, its two small icons and a ring cut out of it, then the
/// big icon (the "magnified" one) in the ring, and its highlight. Centred in the box. (User,
/// after seeing it in the dock: "a bit more height" — a thicker bar and a bigger bubble.)
pub const LAYERS: [(Shape, Paint); 6] = [
    (
        Shape::Pill {
            left: -0.96,
            top: -0.03,
            right: 0.96,
            bottom: 0.71,
        },
        Paint::Accent,
    ),
    (
        Shape::Circle {
            x: -0.63,
            y: 0.38,
            r: 0.15,
        },
        Paint::Hole,
    ),
    (
        Shape::Circle {
            x: 0.63,
            y: 0.38,
            r: 0.15,
        },
        Paint::Hole,
    ),
    (
        Shape::Circle {
            x: 0.0,
            y: -0.23,
            r: 0.6,
        },
        Paint::Hole,
    ),
    (
        Shape::Circle {
            x: 0.0,
            y: -0.23,
            r: 0.49,
        },
        Paint::Accent,
    ),
    (
        Shape::Circle {
            x: -0.17,
            y: -0.39,
            r: 0.13,
        },
        Paint::Highlight,
    ),
];

/// The highlight's colour (0xRRGGBB): white whatever the theme, it sits on the accent.
pub const HIGHLIGHT: u32 = 0xFFFFFF;

/// The app icon's mark colour (the default theme's accent): the exe's icon (tools/exe_icon.rs,
/// on its navy plate), the Start button (user, 8.5: same colour, Start keeps its size and has
/// no plate) and the tray icon on a dark taskbar.
pub const MARK: u32 = 0x8AB4FF;
/// The mark on a light background (the light one would fade into it): the Start button over a
/// light backdrop or in a light theme, the tray icon on a light taskbar.
pub const MARK_LIGHT: u32 = 0x2F55B8;

/// The logo as `size`×`size` pixels, top row first, each 0xAARRGGBB (how Windows stores 32-bit
/// images in memory), the logo filling `fill` of the width. Edges are smoothed by testing 4×4
/// points per pixel.
pub fn pixels(size: usize, accent: u32, fill: f32) -> Vec<u32> {
    const N: usize = 4;
    let half = size as f32 / 2.0;
    let k = half * fill; // pixels per logo unit
    let channel = |rgb: u32, shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    (0..size * size)
        .map(|i| {
            let (px, py) = ((i % size) as f32, (i / size) as f32);
            // Colour so far, "premultiplied" (each channel already times its opacity): then
            // painting over and cutting out are both simple blends.
            let (mut cr, mut cg, mut cb, mut ca) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (shape, paint) in LAYERS {
                let hits = (0..N * N)
                    .filter(|s| {
                        let sx = px + ((s % N) as f32 + 0.5) / N as f32;
                        let sy = py + ((s / N) as f32 + 0.5) / N as f32;
                        shape.contains((sx - half) / k, (sy - half) / k)
                    })
                    .count();
                let cover = hits as f32 / (N * N) as f32;
                match paint {
                    Paint::Hole => {
                        // Cut out ("destination out"): what's there fades where it's covered.
                        cr *= 1.0 - cover;
                        cg *= 1.0 - cover;
                        cb *= 1.0 - cover;
                        ca *= 1.0 - cover;
                    }
                    Paint::Accent | Paint::Highlight => {
                        let rgb = if paint == Paint::Accent {
                            accent
                        } else {
                            HIGHLIGHT
                        };
                        // This layer over what's there ("source over").
                        cr = channel(rgb, 16) * cover + cr * (1.0 - cover);
                        cg = channel(rgb, 8) * cover + cg * (1.0 - cover);
                        cb = channel(rgb, 0) * cover + cb * (1.0 - cover);
                        ca = cover + ca * (1.0 - cover);
                    }
                }
            }
            if ca <= 0.0 {
                return 0;
            }
            // Icons want plain (not premultiplied) colour: divide the opacity back out.
            let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
            byte(ca) << 24 | byte(cr / ca) << 16 | byte(cg / ca) << 8 | byte(cb / ca)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENT: u32 = 0x8AB4FF;

    /// The pixel whose centre is at logo point (x, y), for a logo filling the whole width.
    fn at(px: &[u32], size: usize, x: f32, y: f32) -> u32 {
        let half = size as f32 / 2.0;
        let (col, row) = ((half + x * half) as usize, (half + y * half) as usize);
        px[row * size + col]
    }

    #[test]
    fn the_parts_land_where_they_should() {
        let size = 64;
        let px = pixels(size, ACCENT, 1.0);
        assert_eq!(px.len(), size * size);
        // The bubble's body and the bar's end: solid accent.
        assert_eq!(at(&px, size, 0.2, -0.05), 0xFF00_0000 | ACCENT);
        assert_eq!(at(&px, size, -0.85, 0.34), 0xFF00_0000 | ACCENT);
        // The highlight: white.
        assert_eq!(at(&px, size, -0.17, -0.39), 0xFF00_0000 | HIGHLIGHT);
        // The small icons and the ring are cut out of the bar: see-through.
        assert_eq!(at(&px, size, -0.63, 0.38) >> 24, 0);
        assert_eq!(at(&px, size, 0.0, 0.3) >> 24, 0);
        // Corners and above the bubble: empty.
        for (x, y) in [(-0.95, -0.95), (0.95, 0.95), (0.0, -0.8)] {
            assert_eq!(at(&px, size, x, y) >> 24, 0, "({x}, {y}) not clear");
        }
    }

    #[test]
    fn edges_are_smoothed() {
        let px = pixels(20, ACCENT, 1.0);
        assert!(px.iter().any(|p| (1..255).contains(&(p >> 24))));
    }

    #[test]
    fn it_fits_the_box() {
        for (shape, _) in LAYERS {
            for (x, y) in [(-1.0, -1.0), (1.0, 1.0), (-1.0, 1.0), (1.0, -1.0)] {
                assert!(!shape.contains(x, y));
            }
        }
    }
}

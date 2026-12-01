//! Ink outlines around app icons (6.8b): the icon's shape, spread outwards by a few pixels,
//! filled with ink and put behind the icon — a cel drawing's outline. Done once per icon on the
//! CPU from its pixels (the dock keeps them anyway, for the drag window), not per frame.
//!
//! How: for every pixel of the bigger picture, the outline's coverage is the most any icon
//! pixel within `radius` covers it — that's "spreading the shape" (a *dilation*). The edge of
//! that reach is soft over one pixel, so the outline is smooth, not stair-stepped. Then the
//! icon is laid over it ("source over", in premultiplied colour).

use crate::apps::icons::Pixels;

/// The picture with an outline `radius` pixels wide in `rgb` (0xRRGGBB), and how many pixels it
/// grew on each side (the outline sticks out of the icon's square).
pub fn outlined(icon: &Pixels, radius: f32, rgb: u32) -> (Pixels, u32) {
    let pad = radius.ceil().max(0.0) as u32;
    let (w, h) = (icon.width, icon.height);
    let (ow, oh) = (w + 2 * pad, h + 2 * pad);
    let alpha = |x: i64, y: i64| -> f32 {
        if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
            return 0.0;
        }
        icon.bgra[(y as usize * w as usize + x as usize) * 4 + 3] as f32 / 255.0
    };
    // The disk's offsets and how much of each counts (soft over its last pixel).
    let reach = pad as i64;
    let disk: Vec<(i64, i64, f32)> = (-reach..=reach)
        .flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy)))
        .filter_map(|(dx, dy)| {
            let d = ((dx * dx + dy * dy) as f32).sqrt();
            let weight = (radius + 0.5 - d).clamp(0.0, 1.0);
            (weight > 0.0).then_some((dx, dy, weight))
        })
        .collect();
    let (r, g, b) = (
        ((rgb >> 16) & 0xFF) as f32,
        ((rgb >> 8) & 0xFF) as f32,
        (rgb & 0xFF) as f32,
    );
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh as i64 {
        for x in 0..ow as i64 {
            // Where this pixel is in the icon.
            let (ix, iy) = (x - reach, y - reach);
            let mut edge = 0.0f32;
            for &(dx, dy, weight) in &disk {
                edge = edge.max(alpha(ix + dx, iy + dy) * weight);
                if edge >= 1.0 {
                    break;
                }
            }
            let at = ((y * ow as i64 + x) * 4) as usize;
            // The icon's own pixel (premultiplied), over the ink.
            let src: [f32; 4] = if ix >= 0 && iy >= 0 && ix < w as i64 && iy < h as i64 {
                let i = (iy as usize * w as usize + ix as usize) * 4;
                let p = &icon.bgra[i..i + 4];
                [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
            } else {
                [0.0; 4]
            };
            let keep = 1.0 - src[3] / 255.0; // how much of the ink shows through
            let ink = [b * edge, g * edge, r * edge, 255.0 * edge]; // premultiplied BGRA
            for c in 0..4 {
                out[at + c] = (src[c] + ink[c] * keep).round().min(255.0) as u8;
            }
        }
    }
    (
        Pixels {
            width: ow,
            height: oh,
            bgra: out,
        },
        pad,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white square of `n` × `n` in the middle of a transparent `size` × `size` picture.
    fn square(size: u32, n: u32) -> Pixels {
        let mut bgra = vec![0u8; (size * size * 4) as usize];
        let start = (size - n) / 2;
        for y in start..start + n {
            for x in start..start + n {
                let i = ((y * size + x) * 4) as usize;
                bgra[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        Pixels {
            width: size,
            height: size,
            bgra,
        }
    }

    fn px(p: &Pixels, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * p.width + x) * 4) as usize;
        [p.bgra[i], p.bgra[i + 1], p.bgra[i + 2], p.bgra[i + 3]]
    }

    #[test]
    fn the_icon_stays_and_ink_surrounds_it() {
        let icon = square(10, 4); // white at 3..7
        let (out, pad) = outlined(&icon, 2.0, 0x102030);
        assert_eq!(pad, 2);
        assert_eq!((out.width, out.height), (14, 14));
        // The icon's middle: still white.
        assert_eq!(px(&out, 7, 7), [255, 255, 255, 255]);
        // Right next to it (one pixel out): solid ink, BGRA.
        assert_eq!(px(&out, 4, 7), [0x30, 0x20, 0x10, 255]);
        // Far away: nothing.
        assert_eq!(px(&out, 0, 0)[3], 0);
        assert_eq!(
            px(&out, 0, 7)[3],
            0,
            "5 px from the shape: outside a 2 px outline"
        );
    }

    #[test]
    fn no_radius_no_change() {
        let icon = square(8, 4);
        let (out, pad) = outlined(&icon, 0.0, 0);
        assert_eq!(pad, 0);
        assert_eq!(out.bgra, icon.bgra);
    }
}

//! The bar's surface (6.8): one painter for the dock's bar, the left island and the status
//! island, so they always look alike. The look (look.rs) gives the fill and the thin edge;
//! the theme's `[surface]` adds the manga treatment on top — all off in the default theme:
//!
//!   fill    the fill covers at least this much of the backdrop (a paper bar stays paper over
//!           Acrylic's blur)
//!   tone    screentone: halftone dots in the ink colour over the lower half, growing towards
//!           the bottom, like a printed gradient tone (the top half stays clean for text)
//!   shade   cel shading: a hard-edged darker band over the lower part
//!   edge    a thick ink edge instead of the look's thin one
//!
//! **Cost.** The dots are drawn once into a narrow strip (one dot column wide, the bar's
//! height) and the bar is filled with that strip repeated sideways — one fill per surface per
//! frame, like the plain fill. The strip is re-made only when the theme, the content colour
//! (6.2b) or the screen's DPI change. The shade is a solid fill clipped to a rectangle.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::render::cache::{paint_into, target_bitmap};
use crate::render::ink::ink;
use crate::render::rgba;
use crate::theme::{self, Role};

/// Where the cel shade band starts, as a share of the bar's height from the top.
const SHADE_FROM: f32 = 0.62;
/// Screentone dots: the biggest radius (at the bottom) is this share of the spacing...
const DOT_MAX: f32 = 0.36;
/// ...and where they start this share of that (a gradient tone, not a flat one).
const DOT_TOP: f32 = 0.25;
/// Dots only from here down (share of the bar's height): the top half, where widget text and
/// most of the icons are, stays clean (user, 6.8a: dots behind small text read "trippy").
const TONE_FROM: f32 = 0.5;

/// What a screentone strip was made for: (theme stamp, DPI, bar height).
type ToneKey = (u32, f32, f32);

thread_local! {
    /// The screentone strip as a brush, and what it was made for.
    static TONE: RefCell<Option<(ToneKey, ID2D1BitmapBrush1)>> = const { RefCell::new(None) };
}

/// Paint a bar surface filling `rect` (surface coordinates, logical px): the dock's bar, the
/// left island or the status island. `brush` is any solid brush (recoloured here).
pub fn paint(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, rect: D2D_RECT_F) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w < 0.5 || h < 0.5 {
        return;
    }
    let look = crate::render::look::style();
    let s = theme::surface();
    // Rounder than wide (the left island growing in from nothing): keep the corners inside.
    let radius = theme::bar_radius().min(w / 2.0).min(h / 2.0);
    let inset = 0.5; // keeps a 1 px edge inside the rect, crisp
    let shape = |by: f32| D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.left + by,
            top: rect.top + by,
            right: rect.right - by,
            bottom: rect.bottom - by,
        },
        radiusX: (radius - by).max(0.0),
        radiusY: (radius - by).max(0.0),
    };
    let body = shape(inset);
    unsafe {
        let mut fill = look.fill;
        fill.a = fill.a.max(s.fill);
        brush.SetColor(&fill);
        dc.FillRoundedRectangle(&body, brush);

        if s.tone > 0.0
            && let Some(tone) = tone_brush(dc, h)
        {
            // Strip top on the bar's top, on a whole pixel (the dots stay crisp).
            let (mut dpi, mut _y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _y);
            let k = dpi / 96.0;
            let top = (rect.top * k).round() / k;
            tone.SetTransform(&Matrix3x2::translation(0.0, top));
            tone.SetOpacity(s.tone);
            dc.FillRoundedRectangle(&body, &tone);
        }

        if s.shade > 0.0 {
            // Hard edge: the band is the body clipped to its lower part.
            let band = D2D_RECT_F {
                top: rect.top + h * SHADE_FROM,
                ..rect
            };
            dc.PushAxisAlignedClip(&band, D2D1_ANTIALIAS_MODE_ALIASED);
            brush.SetColor(&rgba(0x000000, s.shade));
            dc.FillRoundedRectangle(&body, brush);
            dc.PopAxisAlignedClip();
        }

        if s.edge_width > 0.0 {
            // A thick ink edge, its stroke inside the rect (the window region clips outside).
            let edge = shape(s.edge_width / 2.0);
            brush.SetColor(&rgba(s.edge, 1.0));
            dc.DrawRoundedRectangle(&edge, brush, s.edge_width, None);
            // And the look's thin light line just inside it, like the paper's edge inside a
            // panel border: the ink edge alone vanishes against a dark wallpaper.
            brush.SetColor(&look.outline);
            dc.DrawRoundedRectangle(&shape(s.edge_width + 0.5), brush, 1.0, None);
        } else {
            brush.SetColor(&look.outline);
            dc.DrawRoundedRectangle(&body, brush, 1.0, None);
        }
    }
}

/// Paint the top bar's strip (8.0a): the same fill as the bar, edge to edge with square corners,
/// and the look's thin line (or the theme's ink edge) along the bottom only. No screentone or
/// cel shade: the strip is all text and small icons, and it stays calm (readability first).
/// `look`: the top bar's style (its own look, or the dock's).
pub fn paint_strip(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    rect: D2D_RECT_F,
    look: crate::render::look::Style,
) {
    let s = theme::surface();
    unsafe {
        let mut fill = look.fill;
        fill.a = fill.a.max(s.fill);
        brush.SetColor(&fill);
        dc.FillRectangle(&rect, brush);
        let (colour, width) = if s.edge_width > 0.0 {
            (rgba(s.edge, 1.0), s.edge_width.min(2.0))
        } else {
            (look.outline, 1.0)
        };
        brush.SetColor(&colour);
        let edge = D2D_RECT_F {
            top: rect.bottom - width,
            ..rect
        };
        dc.FillRectangle(&edge, brush);
    }
}

/// The screentone strip as a brush, made (or re-made) for a bar `height` tall.
fn tone_brush(dc: &ID2D1DeviceContext, height: f32) -> Option<ID2D1BitmapBrush1> {
    let (mut dpi, mut _y) = (96.0, 96.0);
    unsafe { dc.GetDpi(&mut dpi, &mut _y) };
    let key = (theme::stamp(), dpi, height);
    let cached = TONE.with(|t| {
        t.borrow()
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, b)| b.clone())
    });
    if cached.is_some() {
        return cached;
    }
    let made = make_tone(dc, dpi, height)
        .inspect_err(|e| eprintln!("screentone: {e}"))
        .ok()?;
    TONE.with(|t| *t.borrow_mut() = Some((key, made.clone())));
    Some(made)
}

/// Draw the strip: one column of the dot pattern (two dots across: rows alternate between the
/// middle and the edges, like real halftone), dots growing from top to bottom, in the ink
/// colour at full strength (the brush's opacity sets the tone's).
fn make_tone(dc: &ID2D1DeviceContext, dpi: f32, height: f32) -> Result<ID2D1BitmapBrush1> {
    let spacing = theme::surface().tone_spacing;
    let k = dpi / 96.0;
    // A whole number of pixels across, so the repeats line up without seams.
    let px_w = (spacing * k).round().max(2.0);
    let width = px_w / k; // logical
    let px = (px_w as u32, (height * k).ceil() as u32);
    let bitmap = target_bitmap(dc, px, dpi)?;
    paint_into(dc, &bitmap, |dc| unsafe {
        let brush = dc.CreateSolidColorBrush(&ink(Role::Ink, 1.0), None)?;
        let rows = (height / spacing).ceil() as i32;
        for row in 0..=rows {
            let y = row as f32 * spacing + spacing / 2.0;
            let t = ((y / height - TONE_FROM) / (1.0 - TONE_FROM)).min(1.0);
            if t <= 0.0 {
                continue;
            }
            let r = spacing * DOT_MAX * (DOT_TOP + (1.0 - DOT_TOP) * t);
            // Odd rows sit on the strip's edges (half a dot each side, joined by the repeat).
            let xs: &[f32] = if row % 2 == 0 {
                &[width / 2.0]
            } else {
                &[0.0, width]
            };
            for &x in xs {
                let dot = D2D1_ELLIPSE {
                    point: windows_numerics::Vector2 { X: x, Y: y },
                    radiusX: r,
                    radiusY: r,
                };
                dc.FillEllipse(&dot, &brush);
            }
        }
        Ok(())
    })?;
    let props = D2D1_BITMAP_BRUSH_PROPERTIES1 {
        extendModeX: D2D1_EXTEND_MODE_WRAP,
        extendModeY: D2D1_EXTEND_MODE_CLAMP,
        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
    };
    unsafe { dc.CreateBitmapBrush(&bitmap, Some(&props), None) }
}

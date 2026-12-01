//! Cached drawings (6.0a): draw something once into a small GPU bitmap, then paste that
//! bitmap every frame until what it shows changes.
//!
//! Why: while the dock animates (hover magnification, ~60 frames a second) everything is
//! redrawn each frame, but widget readouts, the island's clock and icons and the Search pill
//! change at most once a second. Drawing text is the expensive part of a frame — `DrawText`
//! lays the string out (DirectWrite shaping) on every call, and the island's Wi-Fi / speaker /
//! battery shapes are built from geometry each time. Measured before this (spin, user's dock):
//! a frame cost 3–3.9 ms of CPU, an empty one 1.0–1.5 ms. Pasting a bitmap is one textured
//! rectangle for the GPU and next to nothing for the CPU.
//!
//! **Crispness.** The bitmap has the screen's DPI and is pasted at a whole-pixel position, so
//! it lands 1:1 on the screen's pixels — the same pixels as drawing directly. The price: a
//! cached drawing slides in whole-pixel steps (0.8 logical px at 125%) instead of sub-pixel
//! ones while neighbours magnify — invisible at 60 fps.
//!
//! **When to redraw** is decided by a *key* the owner passes in each frame: anything that
//! `PartialEq`s, e.g. a widget's revision counter or the island's (time, date, quick state).
//! Same key, same size, same DPI → paste; otherwise redraw first. No invalidation calls to
//! forget. The theme and the content colour (6.1, 6.2b) are part of every key automatically.

use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;
use windows_numerics::Matrix3x2;

use crate::render::rgba;

/// Room around the drawing's rect, in physical pixels: antialiased edges and glyphs that
/// overhang their box still fit. Whole pixels, so the bitmap stays pixel-aligned.
const MARGIN_PX: f32 = 3.0;

/// One cached drawing. `K` = the key type (see the module notes).
pub struct Cached<K> {
    bitmap: Option<ID2D1Bitmap1>,
    /// The bitmap's size in pixels and DPI (it's re-made only when these change).
    format: (u32, u32, f32),
    /// What the bitmap shows: the key, the rect's size, the DPI it was drawn at, and the
    /// theme stamp (6.1: another theme, or the content colour flipping over a light backdrop).
    drawn: Option<(K, (f32, f32), f32, u32)>,
}

impl<K> Default for Cached<K> {
    fn default() -> Self {
        Self {
            bitmap: None,
            format: (0, 0, 0.0),
            drawn: None,
        }
    }
}

impl<K: PartialEq> Cached<K> {
    /// Draw the picture of `rect` (logical px, surface coordinates) that `paint` makes —
    /// from the cache if `key` (and the rect's size, and the DPI) are what they were last
    /// time, else let `paint` redraw it first.
    ///
    /// `paint` draws as it would straight onto the surface, inside the rect it's given (the
    /// same size as `rect`, moved into the bitmap). The context's current transform (e.g. a
    /// widget's pop-in scale) applies to the paste, not to the cached drawing.
    pub fn draw(
        &mut self,
        dc: &ID2D1DeviceContext,
        rect: D2D_RECT_F,
        key: K,
        paint: impl FnOnce(&ID2D1DeviceContext, D2D_RECT_F) -> Result<()>,
    ) -> Result<()> {
        self.draw_sharp_at(dc, rect, key, 1.0, paint)
    }

    /// `draw`, with the picture drawn `zoom` times finer than the screen's pixels (same
    /// logical size): sharp when the context's transform blows it up to `zoom` (a magnified
    /// widget, 6.7c), and shrunk smoothly below that.
    pub fn draw_sharp_at(
        &mut self,
        dc: &ID2D1DeviceContext,
        rect: D2D_RECT_F,
        key: K,
        zoom: f32,
        paint: impl FnOnce(&ID2D1DeviceContext, D2D_RECT_F) -> Result<()>,
    ) -> Result<()> {
        let (mut screen_dpi, mut _dpi_y) = (96.0, 96.0);
        unsafe { dc.GetDpi(&mut screen_dpi, &mut _dpi_y) };
        let screen_k = screen_dpi / 96.0;
        let dpi = screen_dpi * zoom.max(1.0); // the bitmap's
        let k = dpi / 96.0;
        let size = (rect.right - rect.left, rect.bottom - rect.top);
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Ok(());
        }
        let margin = MARGIN_PX / screen_k; // logical px
        let stamp = crate::theme::stamp();
        let fresh = self.bitmap.is_some()
            && matches!(&self.drawn, Some((was, s, d, i))
                if *was == key && *s == size && *d == dpi && *i == stamp);
        if !fresh {
            // Forget the old picture first: if painting fails we draw nothing, not a stale one.
            self.drawn = None;
            let pixels = |v: f32| ((v + 2.0 * margin) * k).ceil() as u32;
            self.repaint(dc, (pixels(size.0), pixels(size.1)), dpi, |dc| {
                paint(
                    dc,
                    D2D_RECT_F {
                        left: margin,
                        top: margin,
                        right: margin + size.0,
                        bottom: margin + size.1,
                    },
                )
            })?;
            self.drawn = Some((key, size, dpi, stamp));
        }
        let Some(bitmap) = &self.bitmap else {
            return Ok(());
        };
        // Whole-pixel top-left, so the bitmap's pixels land exactly on the screen's.
        let snap = |v: f32| (v * screen_k).round() / screen_k;
        let (left, top) = (snap(rect.left) - margin, snap(rect.top) - margin);
        let (w, h, _) = self.format;
        let dest = D2D_RECT_F {
            left,
            top,
            right: left + w as f32 / k,
            bottom: top + h as f32 / k,
        };
        unsafe {
            dc.DrawBitmap(
                bitmap,
                Some(&dest),
                1.0,
                // 1:1 when unscaled (identical to nearest-neighbour); smooth when a transform
                // scales it. A finer picture shrunk onto the screen: averaged, not skipped.
                if dpi > screen_dpi {
                    D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR
                } else {
                    D2D1_INTERPOLATION_MODE_LINEAR
                },
                None,
                None,
            );
        }
        Ok(())
    }

    /// Draw into our bitmap (made or re-made at `pixels` × `dpi` if needed) with `paint`.
    fn repaint(
        &mut self,
        dc: &ID2D1DeviceContext,
        pixels: (u32, u32),
        dpi: f32,
        paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
    ) -> Result<()> {
        if self.bitmap.is_none() || self.format != (pixels.0, pixels.1, dpi) {
            self.bitmap = None;
            self.bitmap = Some(target_bitmap(dc, pixels, dpi)?);
            self.format = (pixels.0, pixels.1, dpi);
        }
        match &self.bitmap {
            Some(bitmap) => paint_into(dc, bitmap, paint),
            None => Ok(()),
        }
    }
}

/// A transparent bitmap of `pixels` that Direct2D can draw into (and paste), at `dpi` (the
/// screen's: logical units in it = logical units on screen; 96: one unit = one pixel).
pub fn target_bitmap(
    dc: &ID2D1DeviceContext,
    pixels: (u32, u32),
    dpi: f32,
) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: dpi,
        dpiY: dpi,
        // TARGET = something we can draw into, not just an image to draw.
        bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
        ..Default::default()
    };
    let size = D2D_SIZE_U {
        width: pixels.0,
        height: pixels.1,
    };
    unsafe { dc.CreateBitmap(size, None, 0, &props) }
}

/// Point the context at `bitmap`, clear it, let `paint` draw, then put the context's target
/// and transform back. Direct2D allows switching targets in the middle of a frame.
pub fn paint_into(
    dc: &ID2D1DeviceContext,
    bitmap: &ID2D1Bitmap1,
    paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>,
) -> Result<()> {
    unsafe {
        let target = dc.GetTarget()?;
        let mut transform = Matrix3x2::identity();
        dc.GetTransform(&mut transform);
        // The context keeps its own DPI when its target changes: switch it to the bitmap's,
        // or a 96-DPI bitmap gets drawn 25% too big at 125% scaling (and clipped).
        let (mut dpi, mut dpi_y) = (96.0, 96.0);
        dc.GetDpi(&mut dpi, &mut dpi_y);
        let (mut own, mut own_y) = (96.0, 96.0);
        bitmap.GetDpi(&mut own, &mut own_y);
        dc.SetTarget(bitmap);
        dc.SetDpi(own, own_y);
        dc.SetTransform(&Matrix3x2::identity());
        dc.Clear(Some(&rgba(0x000000, 0.0)));
        let painted = paint(dc);
        // Always put things back, even if painting failed.
        dc.SetTarget(&target);
        dc.SetDpi(dpi, dpi_y);
        dc.SetTransform(&transform);
        painted
    }
}

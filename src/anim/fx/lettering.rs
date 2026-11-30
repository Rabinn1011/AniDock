//! Onomatopoeia lettering (6.6, manga level): バン！, シュッ, ポン, ズシャ, ヒュン slammed over
//! an icon.
//!
//! Each word is drawn once into a small image, like the other sprites (fx/sprites.rs), and
//! each frame only pasted: scaled, turned a little. To draw it, DirectWrite hands us the
//! *outlines* of the letters (a bold Japanese system font, Yu Gothic) as a Direct2D shape;
//! we lean that shape forward (a skew, like italics but stronger), jiggle the letters up and
//! down, and paint it in three layers, back to front — our own look from general manga
//! lettering: a violet drop shadow, a thick ink outline, white letters.
//!
//! Nothing here is set up until the first word plays, so below the manga level the font is
//! never even opened. The images are re-made when the theme's colours or the display scale
//! change, and the font is let go again once they're drawn (only the images stay: ~4 small
//! textures on the GPU).

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_ROUND, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LINE_JOIN_ROUND,
    D2D1_STROKE_STYLE_PROPERTIES, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Geometry,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD, DWRITE_GLYPH_METRICS, DWRITE_GLYPH_OFFSET,
    DWriteCreateFactory, IDWriteFactory, IDWriteFontFace,
};
use windows::core::{BOOL, Interface, PCWSTR, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::particle::{Particle, Word};
use crate::render::{cache, rgba};
use crate::theme;

/// The letters' height the images are drawn for (logical px); a word of another `size` is
/// pasted scaled.
const EM: f32 = 22.0;
/// Images are drawn this much bigger than `EM` (times the display scale), so the slam —
/// which starts 1.6× big (particle.rs) — never blows a picture up past its pixels.
const SHARPNESS: f32 = 1.6;
/// The forward lean: how far right the top of a letter goes per unit of height (tan ~14°).
const LEAN: f32 = 0.25;
/// Letters overlap a little (manga crams sound effects): advance = this × the font's.
const TIGHT: f32 = 0.86;
/// Every other letter is nudged up / down by this much of the em: a jaunty, hand-lettered line.
const JIGGLE: f32 = 0.06;
/// The ink outline's width, and the drop shadow's offset, as fractions of the em.
const OUTLINE: f32 = 0.22;
const SHADOW: f32 = 0.13;
/// Fonts to try, in order: Yu Gothic comes with every Windows 10 / 11; the others are older
/// fallbacks. None found → no lettering (nothing breaks).
const FONTS: [PCWSTR; 3] = [w!("Yu Gothic"), w!("Meiryo"), w!("MS Gothic")];

/// One word's picture and its size in logical px at `EM`.
struct Image {
    bitmap: ID2D1Bitmap1,
    size: (f32, f32),
}

struct Words {
    /// In `Word::ALL` order; `None` if it couldn't be drawn (no font).
    images: Vec<Option<Image>>,
    stamp: u32,
    /// Display scale (DPI ÷ 96) they were drawn for.
    scale: f32,
}

thread_local! {
    static WORDS: RefCell<Option<Words>> = const { RefCell::new(None) };
}

/// Draw the word particles in `words`, on top of everything. `base` = the transform the
/// context had (the dock's), `scale` = the display scale.
pub fn paint<'a>(
    dc: &ID2D1DeviceContext,
    words: impl Iterator<Item = &'a Particle>,
    base: &Matrix3x2,
    scale: f32,
) {
    WORDS.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell
            .as_ref()
            .is_none_or(|w| w.stamp != theme::stamp() || w.scale != scale)
        {
            *cell = Some(Words {
                images: draw_all(dc, scale),
                stamp: theme::stamp(),
                scale,
            });
        }
        let Some(all) = &*cell else { return };
        for p in words {
            let super::particle::Kind::Word(word) = p.kind else {
                continue;
            };
            let i = Word::ALL.iter().position(|&w| w == word).unwrap_or(0);
            let Some(image) = all.images.get(i).and_then(Option::as_ref) else {
                continue;
            };
            let k = p.size / EM * p.scale();
            if k < 0.02 {
                continue;
            }
            let (w, h) = (image.size.0 * k / 2.0, image.size.1 * k / 2.0);
            let rect = D2D_RECT_F {
                left: p.x - w,
                top: p.y - h,
                right: p.x + w,
                bottom: p.y + h,
            };
            // A slight tilt, different per word: up to the right, between −10° and −4°.
            let tilt = -10.0 + (p.seed % 1000) as f32 / 1000.0 * 6.0;
            let centre = Vector2 { X: p.x, Y: p.y };
            unsafe {
                dc.SetTransform(&(Matrix3x2::rotation_around(tilt, centre) * *base));
                dc.DrawBitmap(
                    &image.bitmap,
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

/// Every word's image; a word that can't be drawn is `None` (logged once).
fn draw_all(dc: &ID2D1DeviceContext, scale: f32) -> Vec<Option<Image>> {
    let face = match font() {
        Ok(Some(face)) => face,
        Ok(None) => {
            eprintln!("lettering: no Japanese font found");
            return Word::ALL.iter().map(|_| None).collect();
        }
        Err(e) => {
            eprintln!("lettering: font: {e}");
            return Word::ALL.iter().map(|_| None).collect();
        }
    };
    Word::ALL
        .iter()
        .map(|&word| {
            draw(dc, &face, word.text(), scale)
                .inspect_err(|e| eprintln!("lettering {word:?}: {e}"))
                .ok()
        })
        .collect()
}

/// The first of `FONTS` that is installed, bold.
fn font() -> Result<Option<IDWriteFontFace>> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let mut fonts = None;
        dwrite.GetSystemFontCollection(&mut fonts, false)?;
        let Some(fonts) = fonts else { return Ok(None) };
        for name in FONTS {
            let (mut index, mut exists) = (0, BOOL(0));
            fonts.FindFamilyName(name, &mut index, &mut exists)?;
            if !exists.as_bool() {
                continue;
            }
            let font = fonts.GetFontFamily(index)?.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )?;
            return Ok(Some(font.CreateFontFace()?));
        }
        Ok(None)
    }
}

/// `text`'s letters as one shape, leaning forward, at `EM` (logical px; baseline at y = 0).
fn outline(dc: &ID2D1DeviceContext, face: &IDWriteFontFace, text: &str) -> Result<ID2D1Geometry> {
    unsafe {
        let codepoints: Vec<u32> = text.chars().map(u32::from).collect();
        let n = codepoints.len();
        let mut glyphs = vec![0u16; n];
        face.GetGlyphIndices(codepoints.as_ptr(), n as u32, glyphs.as_mut_ptr())?;
        // Tighter than the font sets them.
        let mut font = DWRITE_FONT_METRICS::default();
        face.GetMetrics(&mut font);
        let mut metrics = vec![DWRITE_GLYPH_METRICS::default(); n];
        face.GetDesignGlyphMetrics(glyphs.as_ptr(), n as u32, metrics.as_mut_ptr(), false)?;
        let units = EM / font.designUnitsPerEm.max(1) as f32;
        let advances: Vec<f32> = metrics
            .iter()
            .map(|m| m.advanceWidth as f32 * units * TIGHT)
            .collect();
        let offsets: Vec<DWRITE_GLYPH_OFFSET> = (0..n)
            .map(|i| DWRITE_GLYPH_OFFSET {
                advanceOffset: 0.0,
                ascenderOffset: if i % 2 == 0 { JIGGLE } else { -JIGGLE } * EM,
            })
            .collect();
        let factory = dc.GetFactory()?;
        let letters = factory.CreatePathGeometry()?;
        let sink = letters.Open()?;
        face.GetGlyphRunOutline(
            EM,
            glyphs.as_ptr(),
            Some(advances.as_ptr()),
            Some(offsets.as_ptr()),
            n as u32,
            false,
            false,
            &sink,
        )?;
        sink.Close()?;
        // Lean: x moves right as y goes up (y is negative above the baseline).
        let lean = Matrix3x2 {
            M11: 1.0,
            M12: 0.0,
            M21: -LEAN,
            M22: 1.0,
            M31: 0.0,
            M32: 0.0,
        };
        factory.CreateTransformedGeometry(&letters, &lean)?.cast()
    }
}

/// Draw one word's image: shadow, outline, letters.
fn draw(dc: &ID2D1DeviceContext, face: &IDWriteFontFace, text: &str, scale: f32) -> Result<Image> {
    let shape = outline(dc, face, text)?;
    let outline = OUTLINE * EM;
    let shadow = SHADOW * EM;
    unsafe {
        let b = shape.GetBounds(None)?;
        // Room for half the outline all round, plus the shadow down-right, plus a pixel.
        let pad = outline / 2.0 + 1.0;
        let size = (
            b.right - b.left + 2.0 * pad + shadow,
            b.bottom - b.top + 2.0 * pad + shadow,
        );
        let k = scale * SHARPNESS;
        let pixels = ((size.0 * k).ceil() as u32, (size.1 * k).ceil() as u32);
        // At 96 × k DPI the image is `size` logical px big, drawn with k pixels per px.
        let bitmap = cache::target_bitmap(dc, pixels, 96.0 * k)?;
        let [ink, violet, _] = theme::dust();
        let colour = |c: u32| -> D2D1_COLOR_F { rgba(c, 1.0) };
        let factory = dc.GetFactory()?;
        let round = factory.CreateStrokeStyle(
            &D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            },
            None,
        )?;
        let origin = (pad - b.left, pad - b.top);
        cache::paint_into(dc, &bitmap, |dc| {
            let brush = dc.CreateSolidColorBrush(&colour(violet), None)?;
            let at = |dx: f32, dy: f32| {
                dc.SetTransform(&Matrix3x2::translation(origin.0 + dx, origin.1 + dy));
            };
            // 1. The drop shadow: the outlined word again, solid violet, down to the right.
            at(shadow, shadow);
            dc.DrawGeometry(&shape, &brush, outline, &round);
            dc.FillGeometry(&shape, &brush, None);
            // 2. The thick ink outline (half of it falls under the letters).
            at(0.0, 0.0);
            brush.SetColor(&colour(ink));
            dc.DrawGeometry(&shape, &brush, outline, &round);
            // 3. The letters, white.
            brush.SetColor(&colour(0xFFFFFF));
            dc.FillGeometry(&shape, &brush, None);
            Ok(())
        })?;
        Ok(Image { bitmap, size })
    }
}

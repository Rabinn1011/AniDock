//! Content colour (6.2b): light content over dark backdrops (the default), dark content over
//! light ones — a white PowerPoint slide behind the see-through bar made white icons and text
//! "literally unreadable" (user).
//!
//! Everything the dock, the status island and the widgets paint on the bar goes through
//! [`ink`] instead of `rgba`: white becomes a near-black ink, the bar's own colour becomes a
//! light one, and accent colours (blue focus pill, amber, green graphs, ...) get darker so
//! they still stand out on a light backdrop. The bar surface flips with it (look.rs): a
//! Tinted or Opaque bar turns light, the 1 px edge turns dark — free, the same draw calls
//! with other colours (user: "if it doesn't cost more, flip the surface too").
//!
//! **When it switches** is decided from one number, the brightness of what's behind the bar
//! (app/behind.rs samples it on scene changes, never per frame). Two thresholds, not one: a
//! backdrop right at the edge would otherwise flip the dock back and forth on every sample.
//!
//! The switch is instant, no fade (user: "whatever consumes less"): a fade would redraw every
//! cached drawing (render/cache.rs) on every frame of it; instant is exactly one redraw.

use std::cell::Cell;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

use crate::render::look::BAR_COLOUR;
use crate::render::rgba;

/// Dark content: a near-black with the bar's blue-grey hint.
pub const DARK_INK: u32 = 0x16161E;
/// The bar's fill over light backdrops (Tinted / Opaque looks).
pub const LIGHT_BAR: u32 = 0xF3F4F8;

/// Switch to dark content when the backdrop's luminance (0 = black, 1 = white; see
/// [`luminance`]) reaches `TO_DARK_INK`, and back once it's below `TO_LIGHT_INK`. White text
/// and `DARK_INK` text read equally well at ~0.19 (same contrast ratio either way); the band
/// around it keeps a borderline backdrop from flip-flopping, leaning towards the default
/// (light content) look.
const TO_DARK_INK: f32 = 0.30;
const TO_LIGHT_INK: f32 = 0.16;

/// Accent colours keep this much of their brightness over light backdrops.
const ACCENT_DARKEN: f32 = 0.72;

thread_local! {
    /// Dark content (the backdrop is light).
    static DARK: Cell<bool> = const { Cell::new(false) };
}

/// Content is dark right now (the backdrop is light).
pub fn dark() -> bool {
    DARK.get()
}

/// The backdrop's brightness was measured. Returns true if the content colour switched (=
/// redraw).
pub fn follow(luminance: f32) -> bool {
    let now = decide(DARK.get(), luminance);
    DARK.replace(now) != now
}

/// Dark content after a measurement of `luminance`, if it was `dark` before.
fn decide(dark: bool, luminance: f32) -> bool {
    if dark {
        luminance >= TO_LIGHT_INK
    } else {
        luminance >= TO_DARK_INK
    }
}

/// A content colour, like `rgba` (0xRRGGBB plus alpha) but following the backdrop: over a
/// light one, white turns into dark ink and the rest darkens.
pub fn ink(hex: u32, a: f32) -> D2D1_COLOR_F {
    rgba(if DARK.get() { swap(hex) } else { hex }, a)
}

/// What `hex` becomes over a light backdrop.
fn swap(hex: u32) -> u32 {
    match hex {
        0xFFFFFF => DARK_INK,
        BAR_COLOUR => LIGHT_BAR,
        _ => darken(hex, ACCENT_DARKEN),
    }
}

fn darken(hex: u32, k: f32) -> u32 {
    let channel = |shift: u32| ((((hex >> shift) & 0xFF) as f32 * k).round() as u32) << shift;
    channel(16) | channel(8) | channel(0)
}

/// How bright a colour looks (WCAG "relative luminance", 0 = black, 1 = white) from its sRGB
/// channels (0..1). The sampled backdrop is averaged first, like the bar's blur averages it.
pub fn luminance([r, g, b]: [f32; 3]) -> f32 {
    // sRGB values are gamma-encoded: undo that to get light intensity.
    let linear = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_with_a_band_in_between() {
        // Light content stays until the backdrop is clearly light...
        assert!(!decide(false, 0.2));
        assert!(decide(false, 0.3));
        // ...and dark content until it's clearly dark again.
        assert!(decide(true, 0.2));
        assert!(!decide(true, 0.1));
    }

    #[test]
    fn luminance_ends_and_middle() {
        assert_eq!(luminance([0.0; 3]), 0.0);
        assert!((luminance([1.0; 3]) - 1.0).abs() < 1e-5);
        // Mid-grey (sRGB 0.5) is ~0.21: about where white and dark text read equally well.
        let grey = luminance([0.5; 3]);
        assert!(grey > TO_LIGHT_INK && grey < TO_DARK_INK, "{grey}");
        // Green counts most, blue least.
        assert!(luminance([0.0, 1.0, 0.0]) > luminance([1.0, 0.0, 0.0]));
        assert!(luminance([1.0, 0.0, 0.0]) > luminance([0.0, 0.0, 1.0]));
    }

    #[test]
    fn colours_over_light_backdrops() {
        assert_eq!(swap(0xFFFFFF), DARK_INK);
        assert_eq!(swap(BAR_COLOUR), LIGHT_BAR);
        assert_eq!(darken(0x8AB4FF, 0.5), 0x455A80);
        // Thread-local state: this test's thread starts with light content.
        assert_eq!(ink(0xFFFFFF, 0.5), rgba(0xFFFFFF, 0.5));
        assert!(follow(0.9));
        assert_eq!(ink(0xFFFFFF, 0.5), rgba(DARK_INK, 0.5));
        assert!(!follow(0.9));
        assert!(follow(0.0));
        assert!(!dark());
    }
}

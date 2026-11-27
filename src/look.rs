//! The dock's look (3.7): how the bar and the status island are filled.
//!
//!   Acrylic  whatever is behind the bar, blurred (Windows' compositor does it, see render.rs).
//!            No tint on top (user: "get rid of that dark thing"). Default (user decision).
//!   Mica     the user's wallpaper, blurred — the same whatever windows are behind (Windows
//!            11's Mica material)
//!   Tinted   translucent dark fill, no blur (the look before 3.7)
//!   Clear    no fill at all, just a faint outline: icons float over the wallpaper
//!   Opaque   solid dark fill
//!
//! Windows switches blur off everywhere when "Transparency effects" is off (Settings →
//! Personalization → Colors) or Energy/Battery saver is on. Acrylic / Mica then quietly become
//! Tinted (`current` vs `chosen`), and come back when Windows allows blur again.

use std::cell::Cell;

use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::core::w;

use crate::render::rgba;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "lowercase")] // written as look = "acrylic" in config.toml
pub enum Look {
    #[default]
    Acrylic,
    Mica,
    Tinted,
    Clear,
    Opaque,
}

/// The bar's colour (a deep blue-grey); the look decides how much of it covers the backdrop.
const BAR_COLOUR: u32 = 0x1E1E2A;

impl Look {
    /// In menu order.
    pub const ALL: [Look; 5] = [
        Look::Acrylic,
        Look::Mica,
        Look::Tinted,
        Look::Clear,
        Look::Opaque,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Look::Acrylic => "Acrylic (blur behind)",
            Look::Mica => "Mica (blurred wallpaper)",
            Look::Tinted => "Tinted",
            Look::Clear => "Clear",
            Look::Opaque => "Opaque",
        }
    }

    /// Which blur goes under the bar, if any.
    pub fn blur(self) -> Option<Blur> {
        match self {
            Look::Acrylic => Some(Blur::Behind),
            Look::Mica => Some(Blur::Wallpaper),
            _ => None,
        }
    }

    /// The bar / island fill.
    pub fn fill(self) -> D2D1_COLOR_F {
        let alpha = match self {
            Look::Acrylic | Look::Mica => 0.0, // the blur alone
            Look::Tinted => 0.80,
            Look::Clear => 0.0,
            Look::Opaque => 1.0,
        };
        rgba(BAR_COLOUR, alpha)
    }

    /// The 1 px light edge around the bar / island.
    pub fn outline(self) -> D2D1_COLOR_F {
        let alpha = match self {
            Look::Clear => 0.10,
            _ => 0.16,
        };
        rgba(0xFFFFFF, alpha)
    }
}

/// The two kinds of blur Windows' compositor can put under the bar (render.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blur {
    /// Whatever is behind the window.
    Behind,
    /// The desktop wallpaper only.
    Wallpaper,
}

thread_local! {
    /// What the user picked.
    static CHOSEN: Cell<Look> = const { Cell::new(Look::Acrylic) };
    /// What's drawn: `CHOSEN`, unless Windows has blur switched off.
    static CURRENT: Cell<Look> = const { Cell::new(Look::Acrylic) };
    /// This Windows can blur the wallpaper (Windows 11; told by the renderer at startup).
    static WALLPAPER_OK: Cell<bool> = const { Cell::new(true) };
}

/// The look being drawn right now.
pub fn current() -> Look {
    CURRENT.get()
}

/// The look the user picked (for the menu's checkmark).
pub fn chosen() -> Look {
    CHOSEN.get()
}

/// The user picked a look. Returns true if what's drawn changed.
pub fn choose(look: Look) -> bool {
    CHOSEN.set(look);
    refresh()
}

/// The renderer found out whether the wallpaper blur exists here.
pub fn set_wallpaper_supported(ok: bool) {
    WALLPAPER_OK.set(ok);
    refresh();
}

/// Re-check whether Windows allows blur (call on settings / power changes). Returns true if
/// what's drawn changed.
pub fn refresh() -> bool {
    let chosen = CHOSEN.get();
    let unsupported = chosen.blur() == Some(Blur::Wallpaper) && !WALLPAPER_OK.get();
    let now = if unsupported || (chosen.blur().is_some() && !blur_allowed()) {
        Look::Tinted
    } else {
        chosen
    };
    CURRENT.replace(now) != now
}

/// Transparency effects on, and no energy saver.
fn blur_allowed() -> bool {
    transparency_on() && !energy_saver_on()
}

/// Settings → Personalization → Colors → Transparency effects. Missing = on (the default).
fn transparency_on() -> bool {
    let mut on = 1u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut on as *mut u32 as *mut _),
            Some(&mut size),
        );
    }
    on != 0
}

/// Energy saver (battery saver on older builds): `SystemStatusFlag` = 1.
fn energy_saver_on() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status).is_ok() && status.SystemStatusFlag == 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_order_from_see_through_to_solid() {
        assert_eq!(Look::Clear.fill().a, 0.0);
        assert!(Look::Acrylic.fill().a < Look::Tinted.fill().a);
        assert_eq!(Look::Opaque.fill().a, 1.0);
        let blurred: Vec<_> = Look::ALL.iter().filter_map(|l| l.blur()).collect();
        assert_eq!(blurred, [Blur::Behind, Blur::Wallpaper]);
    }

    #[test]
    fn config_spelling() {
        #[derive(Deserialize)]
        struct T {
            look: Look,
        }
        let t: T = toml::from_str("look = \"opaque\"").unwrap();
        assert_eq!(t.look, Look::Opaque);
    }
}

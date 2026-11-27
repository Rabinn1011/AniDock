//! The dock's look (3.7): how the bar and the status island are filled.
//!
//!   Acrylic  whatever is behind the bar, blurred (Windows' compositor does it, see render/mod.rs).
//!            No tint on top (user: "get rid of that dark thing"). Default (user decision).
//!   Mica     the user's wallpaper, blurred — the same whatever windows are behind (Windows
//!            11's Mica material)
//!   Tinted   translucent dark fill, no blur (the look before 3.7)
//!   Clear    no fill at all, just a faint outline: icons float over the wallpaper
//!   Opaque   solid dark fill
//!
//! **Per state (3.7b):** the look picked for the desktop is the base. Each `State` (a window
//! open, a maximized window, Start/Search, Task View, energy saver) can override it; by default
//! none does ("Don't change", user decision). When several states apply, the highest in
//! `State::PRIORITY` that has its own look wins, e.g. Start opened over a maximized window
//! shows Start's look. Switching looks fades over `FADE_SECS` (user decision).
//!
//! Windows switches blur off everywhere when "Transparency effects" is off (Settings →
//! Personalization → Colors) or Energy/Battery saver is on. Acrylic / Mica then quietly become
//! Tinted, and come back when Windows allows blur again.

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

/// How long switching from one look to another takes.
const FADE_SECS: f32 = 0.15;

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
    fn fill(self) -> D2D1_COLOR_F {
        let alpha = match self {
            Look::Acrylic | Look::Mica => 0.0, // the blur alone
            Look::Tinted => 0.80,
            Look::Clear => 0.0,
            Look::Opaque => 1.0,
        };
        rgba(BAR_COLOUR, alpha)
    }

    /// The 1 px light edge around the bar / island.
    fn outline(self) -> D2D1_COLOR_F {
        let alpha = match self {
            Look::Clear => 0.10,
            _ => 0.16,
        };
        rgba(0xFFFFFF, alpha)
    }

    /// Everything the painters and the renderer need to draw this look.
    fn style(self) -> Style {
        Style {
            fill: self.fill(),
            outline: self.outline(),
            blur: self.blur(),
            blur_opacity: if self.blur().is_some() { 1.0 } else { 0.0 },
        }
    }
}

/// The two kinds of blur Windows' compositor can put under the bar (render/mod.rs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blur {
    /// Whatever is behind the window.
    Behind,
    /// The desktop wallpaper only.
    Wallpaper,
}

/// What's drawn this frame: one look, or a mix of two while fading.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub fill: D2D1_COLOR_F,
    pub outline: D2D1_COLOR_F,
    /// Which blur layer to show (if any), and how strongly (0 = invisible, 1 = full).
    pub blur: Option<Blur>,
    pub blur_opacity: f32,
}

impl Style {
    /// How strong a readability halo the content needs (render/mod.rs `Halo`): full when the
    /// bar is see-through (Clear, Acrylic, Mica — whatever is behind may be white), fading
    /// out as the fill gets solid (Tinted: barely; Opaque: none).
    pub fn halo(&self) -> f32 {
        let solid = Look::Tinted.fill().a;
        ((solid - self.fill.a) / solid).clamp(0.0, 1.0)
    }
}

/// `a` → `b`, `t` from 0 to 1.
fn mix(a: Style, b: Style, t: f32) -> Style {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    let colour = |x: D2D1_COLOR_F, y: D2D1_COLOR_F| D2D1_COLOR_F {
        r: lerp(x.r, y.r),
        g: lerp(x.g, y.g),
        b: lerp(x.b, y.b),
        a: lerp(x.a, y.a),
    };
    Style {
        fill: colour(a.fill, b.fill),
        outline: colour(a.outline, b.outline),
        // Blur fading in: the new one; fading out: the old one. (Acrylic ↔ Mica just swaps.)
        blur: b.blur.or(a.blur),
        blur_opacity: lerp(a.blur_opacity, b.blur_opacity),
    }
}

/// The situations that can have their own look, highest priority first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    EnergySaver,
    TaskView,
    StartSearch,
    Maximized,
    WindowOpen,
}

impl State {
    /// Highest priority first (also the order `resolve` checks them in).
    pub const PRIORITY: [State; 5] = [
        State::EnergySaver,
        State::TaskView,
        State::StartSearch,
        State::Maximized,
        State::WindowOpen,
    ];

    /// In menu order (lowest priority first, under "Desktop").
    pub const MENU: [State; 5] = [
        State::WindowOpen,
        State::Maximized,
        State::StartSearch,
        State::TaskView,
        State::EnergySaver,
    ];

    pub fn label(self) -> &'static str {
        match self {
            State::WindowOpen => "Window open",
            State::Maximized => "Maximized window",
            // One state: on newer Windows 11 builds they're the same panel (3.1).
            State::StartSearch => "Start / Search open",
            State::TaskView => "Task View",
            State::EnergySaver => "Energy saver",
        }
    }

    /// The looks offered for this state. Energy saver turns blur off, so no blurred looks.
    pub fn looks(self) -> &'static [Look] {
        match self {
            State::EnergySaver => &Look::ALL[2..],
            _ => &Look::ALL,
        }
    }
}

/// Per-state looks, saved as `[dock.look_when]` in config.toml; a state left out (`None`) =
/// "Don't change".
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_open: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximized: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_search: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_view: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub energy_saver: Option<Look>,
}

impl Overrides {
    pub fn get(&self, state: State) -> Option<Look> {
        *self.slot(state)
    }

    pub fn set(&mut self, state: State, look: Option<Look>) {
        *self.slot_mut(state) = look;
    }

    fn slot(&self, state: State) -> &Option<Look> {
        match state {
            State::WindowOpen => &self.window_open,
            State::Maximized => &self.maximized,
            State::StartSearch => &self.start_search,
            State::TaskView => &self.task_view,
            State::EnergySaver => &self.energy_saver,
        }
    }

    // Rust won't turn a `&` into a `&mut`, so the same match once more for writing.
    fn slot_mut(&mut self, state: State) -> &mut Option<Look> {
        match state {
            State::WindowOpen => &mut self.window_open,
            State::Maximized => &mut self.maximized,
            State::StartSearch => &mut self.start_search,
            State::TaskView => &mut self.task_view,
            State::EnergySaver => &mut self.energy_saver,
        }
    }
}

/// What's on screen right now (scene.rs works it out; energy saver is read here).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Scene {
    /// A not-minimized app window on the dock's monitor.
    pub window_open: bool,
    /// ...and one of them is maximized.
    pub maximized: bool,
    pub start_search: bool,
    pub task_view: bool,
}

impl Scene {
    fn has(&self, state: State, energy_saver: bool) -> bool {
        match state {
            State::WindowOpen => self.window_open,
            State::Maximized => self.maximized,
            State::StartSearch => self.start_search,
            State::TaskView => self.task_view,
            State::EnergySaver => energy_saver,
        }
    }
}

/// The look for this scene: the highest-priority state that applies *and* has a look of its
/// own, else the base.
fn resolve(base: Look, overrides: &Overrides, scene: Scene, energy_saver: bool) -> Look {
    State::PRIORITY
        .into_iter()
        .filter(|&s| scene.has(s, energy_saver))
        .find_map(|s| overrides.get(s))
        .unwrap_or(base)
}

/// The look, after asking Windows what it can draw: no blur → Tinted.
fn drawable(look: Look, blur_allowed: bool, wallpaper_ok: bool) -> Look {
    match look.blur() {
        Some(Blur::Wallpaper) if !wallpaper_ok => Look::Tinted,
        Some(_) if !blur_allowed => Look::Tinted,
        _ => look,
    }
}

thread_local! {
    /// What the user picked for the desktop (the base look).
    static CHOSEN: Cell<Look> = const { Cell::new(Look::Acrylic) };
    /// What the user picked per state.
    static OVERRIDES: Cell<Overrides> = Cell::new(Overrides::default());
    /// What's on screen (told by the app).
    static SCENE: Cell<Scene> = Cell::new(Scene::default());
    /// The look being shown (or faded to): from all of the above.
    static CURRENT: Cell<Look> = const { Cell::new(Look::Acrylic) };
    /// A fade in progress: where it started, and how far it got (0..1).
    static FADE: Cell<Option<(Style, f32)>> = const { Cell::new(None) };
    /// Fades are allowed (Windows' "Animation effects" on).
    static ANIMATE: Cell<bool> = const { Cell::new(true) };
    /// This Windows can blur the wallpaper (Windows 11; told by the renderer at startup).
    static WALLPAPER_OK: Cell<bool> = const { Cell::new(true) };
}

/// What to draw this frame.
pub fn style() -> Style {
    let target = CURRENT.get().style();
    match FADE.get() {
        // Ease out: quick start, gentle landing.
        Some((from, t)) => mix(from, target, 1.0 - (1.0 - t) * (1.0 - t)),
        None => target,
    }
}

/// Move a fade along. Returns true while it's still going (= keep drawing frames).
pub fn tick(dt: f32) -> bool {
    let Some((from, t)) = FADE.get() else {
        return false;
    };
    let t = t + dt / FADE_SECS;
    FADE.set((t < 1.0).then_some((from, t)));
    t < 1.0
}

/// Fade between looks, or switch instantly (Windows' "Animation effects" off).
pub fn set_animate(on: bool) {
    ANIMATE.set(on);
}

/// The look the user picked for the desktop (for the menu's checkmark).
pub fn chosen() -> Look {
    CHOSEN.get()
}

/// The looks picked per state (for the menu's checkmarks, and to save them).
pub fn overrides() -> Overrides {
    OVERRIDES.get()
}

/// The user picked the base look. Returns true if what's drawn changed.
pub fn choose(look: Look) -> bool {
    CHOSEN.set(look);
    refresh()
}

/// The user picked a look for one state (`None` = Don't change). Returns true if what's drawn
/// changed.
pub fn choose_for(state: State, look: Option<Look>) -> bool {
    let mut overrides = OVERRIDES.get();
    overrides.set(state, look);
    OVERRIDES.set(overrides);
    refresh()
}

/// All per-state looks at once (from the config at startup).
pub fn set_overrides(overrides: Overrides) -> bool {
    OVERRIDES.set(overrides);
    refresh()
}

/// What's on screen changed (maybe). Returns true if what's drawn changed.
pub fn set_scene(scene: Scene) -> bool {
    if SCENE.replace(scene) != scene && cfg!(debug_assertions) {
        eprintln!("scene: {scene:?}");
    }
    refresh()
}

/// The renderer found out whether the wallpaper blur exists here.
pub fn set_wallpaper_supported(ok: bool) {
    WALLPAPER_OK.set(ok);
    refresh();
}

/// Work out the look again (call on settings / power changes too: blur may have switched on or
/// off). Returns true if what's drawn changed; a fade then starts from what's on screen now.
pub fn refresh() -> bool {
    let saver = energy_saver_on();
    let wanted = resolve(CHOSEN.get(), &OVERRIDES.get(), SCENE.get(), saver);
    let now = drawable(wanted, transparency_on() && !saver, WALLPAPER_OK.get());
    if CURRENT.get() == now {
        return false;
    }
    let shown = style(); // mid-fade: start from the mix on screen, so nothing jumps
    CURRENT.set(now);
    FADE.set(ANIMATE.get().then_some((shown, 0.0)));
    if cfg!(debug_assertions) {
        eprintln!("look: {now:?}");
    }
    true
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
            #[serde(default)]
            look_when: Overrides,
        }
        let t: T = toml::from_str("look = \"opaque\"").unwrap();
        assert_eq!(t.look, Look::Opaque);
        assert_eq!(t.look_when, Overrides::default());
        let t: T =
            toml::from_str("look = \"mica\"\n[look_when]\nmaximized = \"opaque\"\n").unwrap();
        assert_eq!(t.look_when.get(State::Maximized), Some(Look::Opaque));
        assert_eq!(t.look_when.get(State::WindowOpen), None);
    }

    #[test]
    fn highest_state_with_its_own_look_wins() {
        let mut o = Overrides::default();
        let all = Scene {
            window_open: true,
            maximized: true,
            start_search: true,
            task_view: false,
        };
        // Nothing overridden ("Don't change" everywhere, the default): always the base.
        assert_eq!(resolve(Look::Mica, &o, all, true), Look::Mica);
        o.set(State::WindowOpen, Some(Look::Tinted));
        o.set(State::Maximized, Some(Look::Opaque));
        assert_eq!(resolve(Look::Mica, &o, all, false), Look::Opaque);
        // Start has no look of its own → the next state down still applies.
        o.set(State::StartSearch, None);
        assert_eq!(resolve(Look::Mica, &o, all, false), Look::Opaque);
        o.set(State::StartSearch, Some(Look::Acrylic));
        assert_eq!(resolve(Look::Mica, &o, all, false), Look::Acrylic);
        o.set(State::EnergySaver, Some(Look::Clear));
        assert_eq!(resolve(Look::Mica, &o, all, true), Look::Clear);
        // A window, not maximized.
        let window = Scene {
            window_open: true,
            ..Default::default()
        };
        assert_eq!(resolve(Look::Mica, &o, window, false), Look::Tinted);
        // Empty desktop.
        assert_eq!(resolve(Look::Mica, &o, Scene::default(), false), Look::Mica);
    }

    #[test]
    fn blur_falls_back_to_tinted() {
        assert_eq!(drawable(Look::Acrylic, false, true), Look::Tinted);
        assert_eq!(drawable(Look::Mica, true, false), Look::Tinted);
        assert_eq!(drawable(Look::Acrylic, true, false), Look::Acrylic);
        assert_eq!(drawable(Look::Opaque, false, false), Look::Opaque);
    }

    #[test]
    fn fade_blends_fill_and_blur() {
        let (a, b) = (Look::Acrylic.style(), Look::Opaque.style());
        assert_eq!(mix(a, b, 0.0), a);
        let half = mix(a, b, 0.5);
        assert!((half.fill.a - 0.5).abs() < 1e-6);
        // The blur fades out under the filling bar, then goes.
        assert_eq!(half.blur, Some(Blur::Behind));
        assert!((half.blur_opacity - 0.5).abs() < 1e-6);
        assert_eq!(mix(a, b, 1.0).blur_opacity, 0.0);
        // Blur fading in.
        assert_eq!(mix(b, a, 0.1).blur, Some(Blur::Behind));
    }

    #[test]
    fn halo_only_where_the_bar_is_see_through() {
        assert_eq!(Look::Clear.style().halo(), 1.0);
        assert_eq!(Look::Acrylic.style().halo(), 1.0);
        assert_eq!(Look::Tinted.style().halo(), 0.0);
        assert_eq!(Look::Opaque.style().halo(), 0.0);
        let half = mix(Look::Clear.style(), Look::Tinted.style(), 0.5);
        assert!((half.halo() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn energy_saver_offers_no_blur() {
        assert!(
            State::EnergySaver
                .looks()
                .iter()
                .all(|l| l.blur().is_none())
        );
        assert_eq!(State::Maximized.looks().len(), Look::ALL.len());
    }
}

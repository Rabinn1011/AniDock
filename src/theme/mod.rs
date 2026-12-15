//! Themes (6.1): the dock's colours, corner roundness, text font and effect preset, as a
//! small set of named values ("tokens").
//!
//! **Built-in themes** live inside the exe (`default.toml` here; the anime theme joins in
//! 6.8). **Your own** are files in `%APPDATA%\<app>\themes\<name>.toml`; config.toml picks
//! one with `theme = "<name>"` under `[dock]`, or the app menu → Theme does. A theme file
//! lists only what it changes: `based_on = "default"` (the default) supplies the rest. Saving
//! a theme file applies it at once (the config folder's live reload, app/reload.rs).
//!
//! **Colours by role, not value:** painters ask for `Role::Ink` (text, glyphs, lines) or
//! `Role::Warn` with an alpha — a `Tone` — and the theme says which colour that is. Every role
//! has a second colour for light backdrops (6.2b, render/ink.rs), given or derived (darker).
//!
//! Cost: a theme is read once (a few hundred bytes of TOML, microseconds); painters copy a
//! colour out of a thread-local per use. Switching = one redraw of everything (the cached
//! drawings see the new `stamp`).

use std::cell::{Cell, RefCell};

use serde::{Deserialize, Deserializer, Serialize};
use windows::core::HSTRING;

mod file;
pub use file::{load, names, themes_dir, write_example};

/// What a colour is for. The theme decides the actual colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Text, glyphs, lines, highlights, the bar's edge.
    Ink,
    /// The bar's fill.
    Bar,
    /// The focused app's pill, the Start logo.
    Accent,
    /// Graphs, a charging battery.
    Good,
    /// Attention, low disk space, keep-awake on.
    Warn,
    /// Very low battery / disk, a muted microphone.
    Bad,
}

/// A role and how strongly it's painted (alpha, 0 = invisible, 1 = solid).
pub type Tone = (Role, f32);

/// A colour written "#RRGGBB" in theme files.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Hex(pub u32);

impl<'de> Deserialize<'de> for Hex {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        let digits = text.trim().trim_start_matches('#');
        match u32::from_str_radix(digits, 16) {
            Ok(v) if digits.len() == 6 => Ok(Hex(v)),
            _ => Err(serde::de::Error::custom(format!(
                "\"{text}\" isn't a colour: write it like \"#FFB02E\""
            ))),
        }
    }
}

/// Everything a theme sets. `deny_unknown_fields`: a misspelt key in a theme file is an error
/// that names it, not something silently ignored.
#[derive(Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    // `alias`: "colors" works too.
    #[serde(alias = "colors")]
    pub colours: Colours,
    pub shape: Shape,
    pub text: Text,
    pub effects: Effects,
    pub surface: Surface,
}

/// The manga look of the bar and the islands (6.8): see default.toml for what each does.
#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Surface {
    pub fill: f32,
    pub edge_width: f32,
    pub edge: Hex,
    pub tone: f32,
    pub tone_spacing: f32,
    pub shade: f32,
    pub icon_edge_width: f32,
    pub plate: f32,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Colours {
    pub ink: Hex,
    pub bar: Hex,
    pub accent: Hex,
    pub good: Hex,
    pub warn: Hex,
    pub bad: Hex,
    pub ink_on_light: Hex,
    pub bar_on_light: Hex,
    #[serde(default)]
    pub accent_on_light: Option<Hex>,
    #[serde(default)]
    pub good_on_light: Option<Hex>,
    #[serde(default)]
    pub warn_on_light: Option<Hex>,
    #[serde(default)]
    pub bad_on_light: Option<Hex>,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Shape {
    pub bar_radius: f32,
    pub tile_radius: f32,
}

#[derive(Deserialize, Clone, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Text {
    pub font: String,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    pub preset: Preset,
    /// Dust clouds (6.2, user: "a little purple/violet tint"): light top, shaded underside,
    /// outline.
    pub dust: Hex,
    pub dust_shade: Hex,
    pub dust_outline: Hex,
    /// The click impact's dark aura (6.3, user): the shockwave ring and the lightning — a
    /// blood-red rim and glow around a near-black core.
    pub aura: Hex,
    pub aura_core: Hex,
    /// The aura when a window opens other than from the dock (6.5, user: "green-yellow
    /// bolts and aura lines"): a green rim and glow around a pale yellow-green core...
    pub open_aura: Hex,
    pub open_aura_core: Hex,
    /// ...and the gold embers flying up with it.
    pub embers: Hex,
    /// The rings when a window closes (user, pre-6.6: "dark purple"): a violet rim and glow
    /// around a near-black core.
    pub close_aura: Hex,
    pub close_aura_core: Hex,
}

/// How much effect the dock plays: the effect level (anim/fx). In order, least first — an
/// effect that needs *subtle* plays at *anime* and *manga* too.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    /// No effects: no dust trail, no poof (motion that shows what happens stays: the launch
    /// bounce, icons sliding and growing).
    None,
    /// The dust trail and the unpin poof.
    #[default]
    Subtle,
    /// Plus the anime effects (impacts, auras, sparkles, 6.3–6.5).
    Anime,
    /// Plus onomatopoeia lettering (6.6): バン！ on a launch, シュッ / ポン as windows open and
    /// close, ズシャ on a drop. Its own level (user, 2026-11-30: the loudest effect, so opt-in).
    Manga,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::None, Preset::Subtle, Preset::Anime, Preset::Manga];

    /// For menus.
    pub fn label(self) -> &'static str {
        match self {
            Preset::None => "None",
            Preset::Subtle => "Subtle",
            Preset::Anime => "Anime",
            Preset::Manga => "Manga",
        }
    }
}

/// Accent colours over light backdrops, when the theme doesn't give one: this much of their
/// brightness, so they still stand out (6.2b).
const ON_LIGHT_DARKEN: f32 = 0.72;
/// The bar is 48 px tall: rounder than half of that isn't possible.
const MAX_BAR_RADIUS: f32 = 24.0;
/// Icons are 36 px.
const MAX_TILE_RADIUS: f32 = 12.0;
/// The ink edge: thicker would eat into the icons' room (6.8).
const MAX_EDGE: f32 = 6.0;
/// The icons' ink outline: thicker swallows small icons.
const MAX_ICON_EDGE: f32 = 3.0;
/// Screentone dot spacing: finer is mush on screen, coarser isn't a tone any more.
const MIN_TONE_SPACING: f32 = 3.0;
const MAX_TONE_SPACING: f32 = 12.0;

/// What painters need per draw call, copied out of the theme once when it's set.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Palette {
    /// Per role (in `Role` order): over dark backdrops, over light ones.
    dark: [u32; 6],
    light: [u32; 6],
    bar_radius: f32,
    tile_radius: f32,
    preset: Preset,
    /// Dust layers in drawing order: outline, shade, light (anim/dust.rs).
    dust: [u32; 3],
    /// The aura: red rim / glow, black core (anim/fx).
    aura: [u32; 2],
    /// The opening aura: green rim / glow, pale core; and its embers.
    open_aura: [u32; 2],
    embers: u32,
    /// The closing aura: violet rim / glow, black core.
    close_aura: [u32; 2],
    surface: SurfaceStyle,
}

/// The bar's and islands' manga look (6.8), checked into drawable ranges.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct SurfaceStyle {
    /// Least fill opacity, 0..1.
    pub fill: f32,
    /// Ink edge thickness (logical px; 0 = the look's thin edge) and colour.
    pub edge_width: f32,
    pub edge: u32,
    /// Screentone strength 0..1, dot spacing (logical px).
    pub tone: f32,
    pub tone_spacing: f32,
    /// Cel shade band strength 0..1.
    pub shade: f32,
    /// Outline around app icons (6.8b), in the ink colour: thickness (logical px; 0 = none).
    pub icon_edge_width: f32,
    /// Plates behind icons and widgets (6.8d): how dark, 0..1 (0 = none).
    pub plate: f32,
}

impl Palette {
    fn of(theme: &Theme) -> Self {
        let c = &theme.colours;
        let on_light = |given: Option<Hex>, base: Hex| given.map_or(darken(base.0), |h| h.0);
        Self {
            dark: [c.ink, c.bar, c.accent, c.good, c.warn, c.bad].map(|h| h.0),
            light: [
                c.ink_on_light.0,
                c.bar_on_light.0,
                on_light(c.accent_on_light, c.accent),
                on_light(c.good_on_light, c.good),
                on_light(c.warn_on_light, c.warn),
                on_light(c.bad_on_light, c.bad),
            ],
            bar_radius: theme.shape.bar_radius.clamp(0.0, MAX_BAR_RADIUS),
            tile_radius: theme.shape.tile_radius.clamp(0.0, MAX_TILE_RADIUS),
            preset: theme.effects.preset,
            dust: [
                theme.effects.dust_outline.0,
                theme.effects.dust_shade.0,
                theme.effects.dust.0,
            ],
            aura: [theme.effects.aura.0, theme.effects.aura_core.0],
            open_aura: [theme.effects.open_aura.0, theme.effects.open_aura_core.0],
            embers: theme.effects.embers.0,
            close_aura: [theme.effects.close_aura.0, theme.effects.close_aura_core.0],
            surface: {
                let s = &theme.surface;
                SurfaceStyle {
                    fill: within(s.fill, 0.0, 1.0),
                    edge_width: within(s.edge_width, 0.0, MAX_EDGE),
                    edge: s.edge.0,
                    tone: within(s.tone, 0.0, 1.0),
                    tone_spacing: within(s.tone_spacing, MIN_TONE_SPACING, MAX_TONE_SPACING),
                    shade: within(s.shade, 0.0, 1.0),
                    icon_edge_width: within(s.icon_edge_width, 0.0, MAX_ICON_EDGE),
                    plate: within(s.plate, 0.0, 1.0),
                }
            },
        }
    }
}

/// `v` kept between `lo` and `hi`; a `nan` written in a theme file counts as `lo`.
fn within(v: f32, lo: f32, hi: f32) -> f32 {
    if v.is_nan() { lo } else { v.clamp(lo, hi) }
}

fn darken(hex: u32) -> u32 {
    let channel =
        |shift: u32| ((((hex >> shift) & 0xFF) as f32 * ON_LIGHT_DARKEN).round() as u32) << shift;
    channel(16) | channel(8) | channel(0)
}

thread_local! {
    /// The theme in use (to tell whether a reloaded one is any different).
    static CURRENT: RefCell<Option<Theme>> = const { RefCell::new(None) };
    static PALETTE: Cell<Option<Palette>> = const { Cell::new(None) };
    static FONT: RefCell<Option<HSTRING>> = const { RefCell::new(None) };
    /// Bumped on every theme change (cached drawings redraw when it moves).
    static GENERATION: Cell<u32> = const { Cell::new(0) };
}

/// The built-in default theme.
pub fn default_theme() -> Theme {
    toml::from_str(file::DEFAULT).expect("the built-in default theme parses (tested)")
}

fn palette() -> Palette {
    PALETTE.get().unwrap_or_else(|| {
        let p = Palette::of(&default_theme());
        PALETTE.set(Some(p));
        p
    })
}

/// Use `theme` from now on. Returns true if anything changed (= redraw, re-make fonts).
pub fn set(theme: Theme) -> bool {
    let same = CURRENT.with(|c| c.borrow().as_ref() == Some(&theme));
    if same {
        return false;
    }
    PALETTE.set(Some(Palette::of(&theme)));
    FONT.with(|f| *f.borrow_mut() = Some(HSTRING::from(theme.text.font.as_str())));
    CURRENT.with(|c| *c.borrow_mut() = Some(theme));
    GENERATION.set(GENERATION.get().wrapping_add(1));
    true
}

/// The colour for `role` (0xRRGGBB), for the backdrop the dock is over now (render/ink.rs).
pub fn rgb(role: Role) -> u32 {
    let p = palette();
    let side = if crate::render::ink::dark() {
        p.light
    } else {
        p.dark
    };
    side[role as usize]
}

/// The colour for `role` over a dark or a light backdrop, whatever the dock is over now — for
/// panels that are always dark (the mixer, A.1), with a paper box on them.
pub fn rgb_over(role: Role, dark_backdrop: bool) -> u32 {
    let p = palette();
    let side = if dark_backdrop { p.dark } else { p.light };
    side[role as usize]
}

/// Corner radius of the bar and the status island (logical px).
pub fn bar_radius() -> f32 {
    palette().bar_radius
}

/// Corner radius of an icon's highlight (logical px).
pub fn tile_radius() -> f32 {
    palette().tile_radius
}

pub fn preset() -> Preset {
    palette().preset
}

/// The click impact's aura colours: red (rim, glow), black (core).
pub fn aura() -> [u32; 2] {
    palette().aura
}

/// The opening aura's colours (a window opened other than from the dock): green (rim, glow),
/// pale yellow-green (core).
pub fn open_aura() -> [u32; 2] {
    palette().open_aura
}

/// The opening aura's embers.
pub fn embers() -> u32 {
    palette().embers
}

/// The closing rings' colours: violet (rim, glow), black (core).
pub fn close_aura() -> [u32; 2] {
    palette().close_aura
}

/// The bar's and islands' manga look (6.8).
pub fn surface() -> SurfaceStyle {
    palette().surface
}

/// The dust clouds' colours, in drawing order: outline, shade, light.
pub fn dust() -> [u32; 3] {
    palette().dust
}

/// The text font's family name.
pub fn font() -> HSTRING {
    FONT.with(|f| {
        f.borrow_mut()
            .get_or_insert_with(|| HSTRING::from(default_theme().text.font.as_str()))
            .clone()
    })
}

/// Changes whenever what's drawn may look different: another theme, or the content colour
/// flipping (6.2b). Cached drawings keep the stamp they were drawn with.
pub fn stamp() -> u32 {
    GENERATION.get().wrapping_mul(2) | crate::render::ink::dark() as u32
}

#[cfg(test)]
mod tests;

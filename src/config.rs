//! User config: `%APPDATA%\Kiradock\config.toml`.
//!
//! TOML is a simple "key = value" text format meant to be edited by hand. `serde` turns it into
//! the Rust structs below (and back): `#[derive(Serialize, Deserialize)]` writes that
//! conversion code for us at compile time.
//!
//! First run (no file yet): the user's Windows taskbar pins are imported and the file is
//! written. A file that fails to parse is never overwritten — we log why and run without it,
//! so a typo can't wipe the user's config.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::pins;

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Config {
    /// How the dock looks and behaves. `#[serde(default)]` = a config without a `[dock]`
    /// section (e.g. one written by an older version) just gets the defaults.
    #[serde(default)]
    pub dock: DockSettings,
    /// Pinned apps, shown first in the dock, in this order.
    #[serde(default)]
    pub pinned: Vec<Pin>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DockSettings {
    /// How big the icon under the mouse grows: 1.0 = off (plain hover highlight instead),
    /// 1.75 = 75% bigger. Clamped to 1.0–2.5 (the space above the bar fits up to 2.75).
    #[serde(default = "default_magnification")]
    pub magnification: f32,
    /// Little dust clouds trail behind the mouse when you sweep across the dock. Also off
    /// whenever Windows' "Animation effects" setting is off.
    #[serde(default = "yes")]
    pub hover_trail: bool,
    /// How the bar is filled (3.7): acrylic / mica / tinted / clear / opaque.
    #[serde(default)]
    pub look: crate::look::Look,
    /// Looks per state (3.7b), `[dock.look_when]`: a state left out keeps `look`.
    #[serde(default)]
    pub look_when: crate::look::Overrides,
}

// serde's `default = "..."` needs a function name, not a value.
fn default_magnification() -> f32 {
    1.75
}

fn yes() -> bool {
    true
}

// `Default` written out by hand (instead of `#[derive(Default)]`, which would give 0.0) so
// "no [dock] section" and "empty [dock] section" both mean the same defaults.
impl Default for DockSettings {
    fn default() -> Self {
        Self {
            magnification: default_magnification(),
            hover_trail: yes(),
            look: Default::default(),
            look_when: Default::default(),
        }
    }
}

/// One pinned app. Only `name` plus one of `shortcut` / `exe` is required.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Pin {
    pub name: String,
    /// A .lnk in `%APPDATA%\Kiradock\pins` (or a full path). Used to launch the app and as its
    /// icon; handles arguments, working folder and Store apps for free.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
    /// AppUserModelID: links running windows to this pin.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app_id: String,
    /// Program path: matches windows that have no AppUserModelID; launched if no shortcut.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exe: String,
    /// Command-line arguments when launching `exe` (ignored when there's a shortcut).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
}

impl Pin {
    /// Full path of the shortcut, if any (relative names live in the pins folder).
    pub fn shortcut_path(&self) -> Option<PathBuf> {
        if self.shortcut.is_empty() {
            return None;
        }
        let path = PathBuf::from(&self.shortcut);
        Some(if path.is_absolute() {
            path
        } else {
            pins_dir()?.join(path)
        })
    }
}

/// `%APPDATA%\Kiradock` — roaming app data, the usual home for user settings.
pub fn config_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Kiradock"))
}

pub fn pins_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("pins"))
}

const HEADER: &str = "\
# Kiradock config. Edit while Kiradock is closed (live reload comes later).
#
# [dock] magnification = how big the icon under the mouse grows (1.0 = off, max 2.5).
#        hover_trail = dust clouds behind the mouse when sweeping across the dock (true/false).
#        look = 'acrylic' (blur behind), 'mica' (blurred wallpaper), 'tinted', 'clear' or
#        'opaque' — also in the Kiradock menu → Appearance.
# [dock.look_when] a different look while: window_open, maximized, start_search, task_view,
#        energy_saver (e.g. maximized = 'opaque'). Left out = same as `look`.
#
# [[pinned]] entries are shown first in the dock, in this order. Each needs a `name` and a
# `shortcut` (a .lnk in the pins folder next to this file) or an `exe`. `app_id` / `exe` are
# how running windows are matched to a pin. Dragging icons in the dock (reorder, drag a
# running app in to pin it, drag a pin off to unpin) rewrites this file.

";

/// Load the config, creating it (with the user's Windows pins) on first run.
pub fn load_or_create() -> Config {
    let Some(path) = config_dir().map(|d| d.join("config.toml")) else {
        return Config::default();
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            eprintln!("{} has an error, running without it:\n{e}", path.display());
            Config::default()
        }),
        // Missing file = first run. (Any other read error: don't touch the file.)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let config = Config {
                pinned: pins::import_windows_pins(),
                ..Default::default() // `..` = "every other field from this value"
            };
            if let Err(e) = save(&config) {
                eprintln!("couldn't write {}: {e}", path.display());
            }
            config
        }
        Err(e) => {
            eprintln!("couldn't read {}: {e}", path.display());
            Config::default()
        }
    }
}

/// Write a new pin list (dragging pins around, 2.5). Re-reads the file and swaps only the
/// pins, so the rest is kept as it is on disk. A file that doesn't parse is left alone — the
/// same rule as at startup: never overwrite something the user may be halfway through fixing.
/// (Comments the user added are lost: the file is rewritten from the parsed values.)
pub fn save_pins(pinned: &[Pin]) {
    modify(|config| config.pinned = pinned.to_vec());
}

/// Save the dock's look (picked in the Kiradock menu).
pub fn save_look(look: crate::look::Look) {
    modify(|config| config.dock.look = look);
}

/// Save the per-state looks.
pub fn save_overrides(overrides: crate::look::Overrides) {
    modify(|config| config.dock.look_when = overrides);
}

/// Read the config file, change it with `change`, write it back. If the file has an error,
/// leave it alone (the user may be mid-edit) — the change just isn't saved.
fn modify(change: impl FnOnce(&mut Config)) {
    let Some(path) = config_dir().map(|d| d.join("config.toml")) else {
        return;
    };
    let mut config = match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(config) => config,
            Err(_) => {
                eprintln!("{} has an error; change not saved", path.display());
                return;
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
        Err(e) => {
            eprintln!("couldn't read {}: {e}; change not saved", path.display());
            return;
        }
    };
    change(&mut config);
    if let Err(e) = save(&config) {
        eprintln!("couldn't write {}: {e}", path.display());
    }
}

fn save(config: &Config) -> std::io::Result<()> {
    let dir = config_dir().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(&dir)?;
    let body = toml::to_string_pretty(config).map_err(std::io::Error::other)?;
    std::fs::write(dir.join("config.toml"), format!("{HEADER}{body}"))
}

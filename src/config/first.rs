//! First-install defaults (8.11): what a brand-new install's config.toml holds.
//!
//! The settings live in `first_install.toml` next to this file, written exactly like a user's
//! config. `include_str!` pastes that file into the exe as a string at compile time, so nothing
//! extra ships and a test makes sure it always parses. Only the first run uses it (no
//! config.toml yet); a field missing from an existing file still gets the plain serde defaults
//! in mod.rs, so updating never changes anyone's setup.

use super::*;

pub(super) const DEFAULTS: &str = include_str!("first_install.toml");

/// The config a first run writes: the defaults, with `pins` (File Explorer first) in the
/// section that collects open apps.
pub(super) fn first_install(pins: Vec<Pin>) -> Config {
    // Can't fail (tests::first_install_defaults_parse); if it somehow did, the old minimal
    // first run is still better than no dock.
    let mut config: Config = toml::from_str(DEFAULTS).unwrap_or_default();
    let pins = explorer_first(pins, pins::file_explorer);
    match config.sections.iter_mut().find(|s| s.running) {
        Some(apps) => apps.items.extend(pins.into_iter().map(Item::App)),
        None => config.sections.insert(0, Section::apps(pins)),
    }
    config
}

/// File Explorer at the front (user: every new install has it pinned): the user's own Windows
/// pin moved there if they had one, otherwise a new one from `make`.
pub(super) fn explorer_first(mut pins: Vec<Pin>, make: impl FnOnce() -> Pin) -> Vec<Pin> {
    let explorer = pins.iter().position(pins::is_file_explorer);
    let pin = match explorer {
        Some(i) => pins.remove(i),
        None => make(),
    };
    pins.insert(0, pin);
    pins
}

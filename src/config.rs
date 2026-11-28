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

use crate::apps::pins;

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Config {
    /// How the dock looks and behaves. `#[serde(default)]` = a config without a `[dock]`
    /// section (e.g. one written by an older version) just gets the defaults.
    #[serde(default)]
    pub dock: DockSettings,
    /// The dock's sections (4.1), left to right, each written as a `[[section]]` table.
    #[serde(default, rename = "section")]
    pub sections: Vec<Section>,
    /// Before 4.1 pins were one flat `[[pinned]]` list. Still read (and moved into the first
    /// section by `migrate`), never written.
    #[serde(default, skip_serializing)]
    pub pinned: Vec<Pin>,
}

/// A part of the dock with its own items, set apart from its neighbours by a thin divider.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub name: String,
    /// Open apps that aren't pinned show up at the end of this section. If no section says
    /// so, the first one gets them. (`skip_serializing_if` leaves `running = false` out of
    /// the file, so only the one that matters shows.)
    #[serde(default, skip_serializing_if = "is_false")]
    pub running: bool,
    /// Folded into one tile (4.3): a mini grid of its icons; click it to open the section.
    #[serde(default, skip_serializing_if = "is_false")]
    pub collapsed: bool,
    /// What it holds, in order: `[[section.item]]` tables. (An empty section writes nothing,
    /// not an `item = []` line.)
    #[serde(default, rename = "item", skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl Section {
    /// The section new configs start with: the pins, plus every unpinned open app.
    pub fn apps(pins: Vec<Pin>) -> Self {
        Self {
            name: "Apps".into(),
            running: true,
            collapsed: false,
            items: pins.into_iter().map(Item::App).collect(),
        }
    }

    /// The pinned apps in it, in order (its widgets left out).
    pub fn pins(&self) -> impl Iterator<Item = &Pin> {
        // `filter_map` = keep only the items the closure returns `Some` for, unwrapped.
        self.items.iter().filter_map(|item| match item {
            Item::App(pin) => Some(pin),
            Item::Widget(_) | Item::Other(_) => None,
        })
    }
}

/// One thing in a section. The file says which kind it is in a `kind` key next to the item's
/// own keys: `kind = "app"` + the pin's `name`, `shortcut`, ...; `kind = "widget"` +
/// `widget = "cpu"`.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    App(Pin),
    Widget(WidgetItem),
    /// An item this version can't read: a kind from a newer version (an older kiradock.exe
    /// reading a newer config — the 2026-11-28 "all my pins are gone" bug) or a typo. Kept
    /// exactly as written so saving doesn't lose it; not shown in the dock. Without this one
    /// such item made the *whole file* fail to load.
    Other(toml::Table),
}

/// The kinds this version knows, as serde reads and writes them. `tag = "kind"` = the
/// variant's name goes in a `kind` key beside the item's own keys.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Known {
    App(Pin),
    Widget(WidgetItem),
}

/// The same for writing, borrowing instead of copying (`&'a` = a reference that lives as
/// long as `'a`, here the `Item` being written).
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum KnownRef<'a> {
    App(&'a Pin),
    Widget(&'a WidgetItem),
}

// `Serialize` / `Deserialize` written by hand (instead of derived) so an unreadable item can
// fall back to `Other`. `'de` is the lifetime of the text being read; we don't borrow from it.
impl<'de> Deserialize<'de> for Item {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Read the item as a plain key/value table first (that always works for a
        // `[[section.item]]`), then try to make sense of it.
        let table = toml::Table::deserialize(d)?;
        match toml::Value::Table(table.clone()).try_into::<Known>() {
            Ok(Known::App(pin)) => Ok(Item::App(pin)),
            Ok(Known::Widget(widget)) => Ok(Item::Widget(widget)),
            Err(e) => {
                eprintln!("config: skipping an item this version can't read ({e})");
                Ok(Item::Other(table))
            }
        }
    }
}

impl Serialize for Item {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Item::App(pin) => KnownRef::App(pin).serialize(s),
            Item::Widget(widget) => KnownRef::Widget(widget).serialize(s),
            Item::Other(table) => table.serialize(s),
        }
    }
}

/// A widget in a section (4.2): which one, by name (see `widgets::create` for the list).
///
/// The name is a plain string rather than one enum value per widget on purpose: a name this
/// version doesn't know (a typo, or a config from a newer version) is skipped with a message
/// instead of making the whole file fail to load — which would leave the dock without pins.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct WidgetItem {
    pub widget: String,
}

fn is_false(b: &bool) -> bool {
    !b
}

impl Config {
    /// Bring an older config up to date: no sections yet → one "Apps" section holding the old
    /// `[[pinned]]` list. Returns true if the old list was moved (worth saving).
    pub fn migrate(&mut self) -> bool {
        let moved = !self.pinned.is_empty();
        let pins = std::mem::take(&mut self.pinned);
        match self.sections.first_mut() {
            None => self.sections.push(Section::apps(pins)),
            // Both (someone added sections by hand and kept the old list): pins go first.
            Some(first) => {
                let rest = std::mem::take(&mut first.items);
                first.items = pins.into_iter().map(Item::App).chain(rest).collect();
            }
        }
        moved
    }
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
    pub look: crate::render::look::Look,
    /// Looks per state (3.7b), `[dock.look_when]`: a state left out keeps `look`.
    #[serde(default)]
    pub look_when: crate::render::look::Overrides,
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
# [[section]] = a part of the dock, left to right, with a thin divider between sections.
#        name = what it's called. running = true on one section: open apps that aren't
#        pinned show up at its end (default: the first section). collapsed = true folds it into
#        one tile (right-click an icon → Collapse; click the tile to open it again).
# [[section.item]] = what a section holds, in order. kind = 'app' is a pinned app: it needs a
#        `name` and a `shortcut` (a .lnk in the pins folder next to this file) or an `exe`.
#        `app_id` / `exe` are how running windows are matched to it. Dragging pins in the
#        dock (reorder, across a divider, drag one off to unpin) and right-click → Pin / Unpin
#        rewrite this file.
#        kind = 'widget' is a widget: widget = 'cpu' (CPU usage; click it for Task Manager).

";

/// Something about the config the user should hear about (shown as a tray notification — a
/// release build has no console, so `eprintln!` alone goes nowhere).
pub struct Problem {
    pub title: String,
    pub text: String,
}

/// Load the config, creating it (with the user's Windows pins) on first run. Always has at
/// least one section. Also returns a problem worth telling the user about, if any.
pub fn load_or_create() -> (Config, Option<Problem>) {
    let Some(path) = config_dir().map(|d| d.join("config.toml")) else {
        return (with_sections(Config::default()), None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(mut config) => {
                if config.migrate() {
                    // One-time upgrade of a pre-4.1 file: keep the old one next to it.
                    let backup = path.with_file_name("config.before-sections.toml");
                    let _ = std::fs::write(&backup, &text);
                    if let Err(e) = save(&config) {
                        eprintln!("couldn't write {}: {e}", path.display());
                    }
                }
                let problem = unreadable_items(&config);
                (config, problem)
            }
            Err(e) => {
                eprintln!("{} has an error, running without it:\n{e}", path.display());
                let problem = parse_problem(&text, &e);
                (with_sections(Config::default()), Some(problem))
            }
        },
        // Missing file = first run. (Any other read error: don't touch the file.)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let config = Config {
                sections: vec![Section::apps(pins::import_windows_pins())],
                ..Default::default() // `..` = "every other field from this value"
            };
            if let Err(e) = save(&config) {
                eprintln!("couldn't write {}: {e}", path.display());
            }
            (config, None)
        }
        Err(e) => {
            eprintln!("couldn't read {}: {e}", path.display());
            let problem = Problem {
                title: "Kiradock couldn't read its config".into(),
                text: format!("{e}. Running without your pins; changes won't be saved."),
            };
            (with_sections(Config::default()), Some(problem))
        }
    }
}

/// The file doesn't parse: say where and why, and what that means for the user.
fn parse_problem(text: &str, e: &toml::de::Error) -> Problem {
    // `span` = the byte range the error is about; its line = newlines before it + 1.
    let line = e.span().map(|s| text[..s.start].matches('\n').count() + 1);
    let at = line.map(|n| format!(" (line {n})")).unwrap_or_default();
    Problem {
        title: "Kiradock couldn't read config.toml".into(),
        text: format!(
            "{}{at}. Running without your pins; changes won't be saved until it's fixed.",
            e.message().trim_end()
        ),
    }
}

/// Items this version couldn't read (`Item::Other`): kept in the file but not shown. Usually
/// means an older kiradock.exe is reading a newer config.
fn unreadable_items(config: &Config) -> Option<Problem> {
    let n = config
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .filter(|item| matches!(item, Item::Other(_)))
        .count();
    (n > 0).then(|| Problem {
        title: "Some dock items weren't shown".into(),
        text: format!(
            "{n} item{} in config.toml {} unknown to this kiradock.exe (an older build?). \
             Kept in the file, not shown.",
            if n == 1 { "" } else { "s" },
            if n == 1 { "is" } else { "are" },
        ),
    })
}

fn with_sections(mut config: Config) -> Config {
    config.migrate();
    config
}

/// Write the sections (dragging pins around, 2.5; pin / unpin in the menu). Re-reads the file
/// and swaps only the sections, so the rest is kept as it is on disk. A file that doesn't
/// parse is left alone — the same rule as at startup: never overwrite something the user may
/// be halfway through fixing. (Comments the user added are lost: the file is rewritten from
/// the parsed values.)
pub fn save_sections(sections: &[Section]) {
    modify(|config| config.sections = sections.to_vec());
}

/// Save the dock's look (picked in the Kiradock menu).
pub fn save_look(look: crate::render::look::Look) {
    modify(|config| config.dock.look = look);
}

/// Save the per-state looks.
pub fn save_overrides(overrides: crate::render::look::Overrides) {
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
    config.migrate();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_pin_list_moves_into_an_apps_section() {
        let old = r#"
            [dock]
            magnification = 1.5

            [[pinned]]
            name = "a"
            exe = 'c:\a.exe'
        "#;
        let mut config: Config = toml::from_str(old).unwrap();
        assert!(config.migrate());
        assert_eq!(config.sections.len(), 1);
        let apps = &config.sections[0];
        assert!(apps.running);
        assert_eq!(
            apps.pins().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        assert!(!config.migrate(), "only once");
    }

    #[test]
    fn sections_survive_a_save_and_load() {
        let mut config = Config::default();
        config.migrate();
        config.sections[0].items.push(Item::App(Pin {
            name: "a".into(),
            exe: r"c:\a.exe".into(),
            ..Default::default()
        }));
        config.sections.push(Section {
            name: "Tools".into(),
            running: false,
            collapsed: true,
            items: vec![Item::Widget(WidgetItem {
                widget: "cpu".into(),
            })],
        });
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(text.contains("[[section.item]]") && text.contains("kind = \"app\""));
        assert!(text.contains("kind = \"widget\"") && text.contains("widget = \"cpu\""));
        assert_eq!(
            text.matches("collapsed = true").count(),
            1,
            "only where it's set"
        );
        assert!(!text.contains("pinned"));
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.sections, config.sections);
    }

    /// The 2026-11-28 bug: a build that didn't know `kind = "widget"` rejected the whole file
    /// and started with no pins. Now an unknown kind is skipped, kept, and written back.
    #[test]
    fn an_unknown_item_kind_doesnt_lose_the_rest() {
        let text = r#"
            [[section]]
            name = "Apps"

            [[section.item]]
            kind = "app"
            name = "a"
            exe = 'c:\a.exe'

            [[section.item]]
            kind = "sticker"
            image = "cat.png"

            [[section.item]]
            kind = "app"
            exe = 'c:\no-name.exe'
        "#;
        let config: Config = toml::from_str(text).unwrap();
        let items = &config.sections[0].items;
        assert_eq!(
            config.sections[0].pins().count(),
            1,
            "the good pin still loads"
        );
        assert_eq!(items.len(), 3);
        assert!(matches!(&items[1], Item::Other(t) if t["kind"].as_str() == Some("sticker")));
        assert!(matches!(&items[2], Item::Other(_)), "an app without a name");
        assert!(unreadable_items(&config).is_some_and(|p| p.text.starts_with("2 items")));

        let saved = toml::to_string_pretty(&config).unwrap();
        assert!(saved.contains("kind = \"sticker\"") && saved.contains("image = \"cat.png\""));
        let back: Config = toml::from_str(&saved).unwrap();
        assert_eq!(back.sections, config.sections);
    }

    #[test]
    fn an_empty_section_is_just_its_header() {
        let mut config = Config::default();
        config.migrate();
        config.sections[0].items.clear();
        let text = toml::to_string_pretty(&config).unwrap();
        assert!(!text.contains("item"), "{text}");
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.sections, config.sections);
    }

    #[test]
    fn a_broken_file_says_which_line() {
        let text = "[dock]\nmagnification = 1.5\nlook = \n";
        let e = toml::from_str::<Config>(text).unwrap_err();
        let problem = parse_problem(text, &e);
        assert!(problem.text.contains("(line 3)"), "{}", problem.text);
    }
}

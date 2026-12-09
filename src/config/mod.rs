//! User config: `%APPDATA%\<app>\config.toml`.
//!
//! TOML is a simple "key = value" text format meant to be edited by hand. `serde` turns it into
//! the Rust structs below (and back): `#[derive(Serialize, Deserialize)]` writes that
//! conversion code for us at compile time.
//!
//! First run (no file yet): the first-install defaults (first.rs) plus the user's Windows
//! taskbar pins, and the file is written. A file that fails to parse is never overwritten — we log why and run without it,
//! so a typo can't wipe the user's config.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::apps::pins;

mod first;
mod reload;
pub use reload::{Reload, Watch, reload};

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Config {
    /// How the dock looks and behaves. `#[serde(default)]` = a config without a `[dock]`
    /// section (e.g. one written by an older version) just gets the defaults.
    #[serde(default)]
    pub dock: DockSettings,
    /// The top bar's widgets (8.0c), right to left from its status items: `[top_bar]` with
    /// `[[top_bar.item]]` tables, the same as a section's items (widgets only).
    #[serde(default, skip_serializing_if = "TopBarItems::is_empty")]
    pub top_bar: TopBarItems,
    /// The dock's sections (4.1), left to right, each written as a `[[section]]` table.
    #[serde(default, rename = "section")]
    pub sections: Vec<Section>,
    /// Before 4.1 pins were one flat `[[pinned]]` list. Still read (and moved into the first
    /// section by `migrate`), never written.
    #[serde(default, skip_serializing)]
    pub pinned: Vec<Pin>,
}

/// The top bar's widgets (8.0c), in order from left to right (they end just left of the status
/// items). Apps aren't shown there; any non-widget item is kept as written but skipped.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct TopBarItems {
    #[serde(default, rename = "item", skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

impl TopBarItems {
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The widgets in it, in order.
    pub fn widgets(&self) -> Vec<WidgetItem> {
        self.items
            .iter()
            .filter_map(|item| match item {
                Item::Widget(w) => Some(w.clone()),
                _ => None,
            })
            .collect()
    }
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
    /// The left island (6.7b): this section sits on its own at the screen's left edge, apart
    /// from the dock. There's at most one; the dock keeps it last in its list. Saved only
    /// while something is in it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub left: bool,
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
            items: pins.into_iter().map(Item::App).collect(),
            ..Default::default()
        }
    }

    /// The left island's section, empty (6.7b).
    pub fn left_island() -> Self {
        Self {
            name: "Left".into(),
            left: true,
            ..Default::default()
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
    /// An item this version can't read: a kind from a newer version (an older build of the dock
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
    /// CPU / RAM: `graph = true` shows the mini graph. Off by default (user, 5.3): narrower,
    /// and a frame only when the number changes instead of every second.
    #[serde(default, skip_serializing_if = "is_false")]
    pub graph: bool,
    /// Disk: which drive, e.g. `drive = "D"` (5.5). Left out = the Windows drive.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub drive: String,
}

impl WidgetItem {
    pub fn new(widget: &str) -> Self {
        Self {
            widget: widget.to_owned(),
            graph: false,
            drive: String::new(),
        }
    }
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
    /// The theme (6.1): a built-in one or a file in the themes folder, by name.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Effect level (6.3): none / subtle / anime / manga. Left out = the theme's preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<crate::theme::Preset>,
    /// Looks per state (3.7b), `[dock.look_when]`: a state left out keeps `look`.
    #[serde(default)]
    pub look_when: crate::render::look::Overrides,
    /// Reserve the bottom edge, or float over windows and slide away (7.1b).
    #[serde(default)]
    pub mode: DockMode,
    /// "Keep dock up" (user, after 8.2): in Dodge windows / Auto-hide the dock never slides
    /// away — it floats over maximized windows too. Only a fullscreen app still hides it.
    #[serde(default)]
    pub keep_up: bool,
    /// How big the dock is in Dodge windows / Auto-hide, × the reserved size (user, 7.1b):
    /// it floats over windows there, so it needn't stay as thin as Windows' taskbar.
    /// 1.0 = the same; clamped to 1.0–1.5.
    #[serde(default = "default_overlay_size")]
    pub overlay_size: f32,
    /// The same for Reserve space (7.2, user: "in case some users want it"). 1.0 = Windows'
    /// taskbar height; bigger reserves a taller strip. Clamped to 1.0–1.5.
    #[serde(default = "default_reserve_size")]
    pub reserve_size: f32,
    /// What happens to Windows' own taskbar while the dock runs (7.2; before, only the
    /// `--auto-hide-taskbar` flag, which still wins).
    #[serde(default)]
    pub taskbar: TaskbarSetting,
    /// A thin bar along the top of the screen with the status items (8.0a, user's idea): the
    /// clock, Wi-Fi, volume and battery stay in sight while the dock is away. Works with every
    /// dock mode.
    #[serde(default)]
    pub top_bar: bool,
    /// The hover trail and the click effects in the top bar (user: their own switches, off by
    /// default — the bar stays calm unless asked). Both still follow the effect level.
    #[serde(default)]
    pub top_bar_trail: bool,
    #[serde(default)]
    pub top_bar_effects: bool,
    /// The top bar's own look (user: just the five looks, no per-state ones); left out = the
    /// same as the dock's, states included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_bar_look: Option<crate::render::look::Look>,
    /// Where the top bar's clock sits (user, 8.0b): with Wi-Fi / battery at the right end, or
    /// alone in the middle.
    #[serde(default)]
    pub top_bar_clock: ClockPlace,
}

/// The top bar clock's place (8.0b).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ClockPlace {
    #[default]
    Right,
    Center,
}

fn default_overlay_size() -> f32 {
    1.25
}

fn default_reserve_size() -> f32 {
    1.0
}

/// Windows' taskbar while the dock runs (see shell/taskbar.rs for why hiding is the default).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TaskbarSetting {
    /// Hidden completely (the user's pick in 1.9).
    #[default]
    Hide,
    /// Only Windows' "automatically hide the taskbar": it comes back at the screen edge even if
    /// the dock is killed, but Windows may slide it up over the dock now and then.
    AutoHide,
}

/// How the dock shares the screen with windows (7.1b, user's idea).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DockMode {
    /// The bottom strip is the dock's: maximized windows stop above it (as before 7.1b).
    #[default]
    Reserve,
    /// Nothing reserved: maximized windows fill the screen. The dock stays up until a window
    /// reaches well into it (maximized, snapped, or a restored one low enough), slides away
    /// then, and comes back over it when the mouse rests on the bottom edge.
    Dodge,
    /// Always hidden until the mouse rests on the bottom edge.
    AutoHide,
}

impl DockMode {
    pub const ALL: [DockMode; 3] = [DockMode::Reserve, DockMode::Dodge, DockMode::AutoHide];

    pub fn label(self) -> &'static str {
        match self {
            DockMode::Reserve => "Reserve space",
            DockMode::Dodge => "Dodge windows",
            DockMode::AutoHide => "Auto-hide",
        }
    }
}

// serde's `default = "..."` needs a function name, not a value.
fn default_magnification() -> f32 {
    1.75
}

fn yes() -> bool {
    true
}

fn default_theme() -> String {
    "default".into()
}

// `Default` written out by hand (instead of `#[derive(Default)]`, which would give 0.0) so
// "no [dock] section" and "empty [dock] section" both mean the same defaults.
impl Default for DockSettings {
    fn default() -> Self {
        Self {
            magnification: default_magnification(),
            hover_trail: yes(),
            look: Default::default(),
            theme: default_theme(),
            effects: None,
            look_when: Default::default(),
            mode: DockMode::Reserve,
            keep_up: false,
            overlay_size: default_overlay_size(),
            reserve_size: default_reserve_size(),
            taskbar: TaskbarSetting::Hide,
            top_bar: false,
            top_bar_trail: false,
            top_bar_effects: false,
            top_bar_look: None,
            top_bar_clock: ClockPlace::Right,
        }
    }
}

/// One pinned app. Only `name` plus one of `shortcut` / `exe` is required.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Pin {
    pub name: String,
    /// A .lnk in `%APPDATA%\<app>\pins` (or a full path). Used to launch the app and as its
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

/// `%APPDATA%\<app>` — roaming app data, the usual home for user settings.
pub fn config_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(crate::brand::ID))
}

pub fn pins_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("pins"))
}

const HEADER: &str = "\
# {{APP_NAME}} config. Changes apply as soon as you save this file (a file with an error is
# ignored until it's fixed). {{APP_NAME}} rewrites it when you change things in the dock, so
# comments you add here are lost.
#
# [dock] magnification = how big the icon under the mouse grows (1.0 = off, max 2.5).
#        hover_trail = dust clouds behind the mouse when sweeping across the dock (true/false).
#        look = 'acrylic' (blur behind), 'mica' (blurred wallpaper), 'tinted', 'clear' or
#        'opaque' — also in the app menu → Appearance.
#        theme = 'default' or the name of a file in the themes folder next to this file
#        (colours, roundness, font, effects; see themes\\example.toml) — also in the
#        app menu → Theme.
#        effects = 'none', 'subtle' (dust trail, poof), 'anime' (plus the anime effects) or
#        'manga' (plus sound-effect lettering); left out = the theme's choice — also in the app menu → Effects.
#        mode = 'reserve' (maximized windows stop above the dock), 'dodge' (windows fill the
#        screen; the dock slides away while a window reaches into it: maximized, snapped or just
#        low enough — rest the mouse on the bottom edge to bring it back) or 'auto-hide' (hidden
#        until the mouse rests on the bottom edge); Win+Shift+D shows / hides it in both.
#        keep_up = true: in 'dodge' and 'auto-hide' the dock never slides away, it floats over
#        maximized windows too (also in
#        the app menu → Dock mode). overlay_size = how big the dock is in those two modes (1.0 = as in
#        'reserve', up to 1.5); reserve_size = the same for 'reserve' (1.0 = Windows' taskbar
#        height). taskbar = 'hide' (Windows' taskbar is hidden while the dock runs) or
#        'auto-hide' (only auto-hidden: it can slide up at the screen edge).
#        top_bar = true puts a thin bar along the top of the screen with the clock, Wi-Fi,
#        volume and battery (they leave the bottom-right island); maximized windows stop under
#        it. top_bar_trail / top_bar_effects = true: the hover trail / click effects in it too
#        (off by default) — all three also in the app menu → Top bar. top_bar_look = one of
#        the looks for the top bar alone (left out = the same as the dock's) — also in the
#        app menu → Appearance → Top bar. top_bar_clock = 'right' (with Wi-Fi and battery)
#        or 'center' (alone in the middle of the bar).
# [[top_bar.item]] = a widget in the top bar, left to right, ending just left of its status items:
#        kind = 'widget' + widget = ... as in a section (one line: no graph). Right-click the top
#        bar → Add widget / Remove from top bar rewrites these.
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
#        kind = 'widget' is a widget: widget = 'cpu' or 'ram' (usage + graph; click it for Task
#        Manager; graph = true adds a mini graph), 'net' (upload / download speed of the
#        active connection), 'disk' (free space; drive = 'D', left out = the Windows drive),
#        'bluetooth' (battery of connected Bluetooth devices; click for Bluetooth settings)
#        'media' (now playing: previous / play-pause / next and the title), 'volume'
#        (scroll on it to change the volume, click to mute), 'mic' (click to mute the
#        microphone), 'awake' (click: the PC and screen stay on until clicked again),
#        'brightness' (a laptop screen's brightness: scroll on it to change) or 'pin' (click:
#        Keep dock up on / off, as in the app menu → Dock mode).
#        Or right-click the dock → Add widget.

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
    let read = std::fs::read_to_string(&path);
    if let Ok(text) = &read {
        reload::remember(text); // live reload: this is the file as we know it
    }
    match read {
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
                let problem = parse_problem(
                    &text,
                    &e,
                    "Running without your pins; changes won't be saved until it's fixed.",
                );
                (with_sections(Config::default()), Some(problem))
            }
        },
        // Missing file = first run: the first-install defaults (8.11) plus the user's Windows
        // pins. (Any other read error: don't touch the file.)
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let config = first::first_install(pins::import_windows_pins());
            if let Err(e) = save(&config) {
                eprintln!("couldn't write {}: {e}", path.display());
            }
            (config, None)
        }
        Err(e) => {
            eprintln!("couldn't read {}: {e}", path.display());
            let problem = Problem {
                title: format!("{} couldn't read its config", crate::brand::NAME),
                text: format!("{e}. Running without your pins; changes won't be saved."),
            };
            (with_sections(Config::default()), Some(problem))
        }
    }
}

/// The file doesn't parse: say where and why, then what that means for the user (`then`).
fn parse_problem(text: &str, e: &toml::de::Error, then: &str) -> Problem {
    // `span` = the byte range the error is about; its line = newlines before it + 1.
    let line = e.span().map(|s| text[..s.start].matches('\n').count() + 1);
    let at = line.map(|n| format!(" (line {n})")).unwrap_or_default();
    Problem {
        title: format!("{} couldn't read config.toml", crate::brand::NAME),
        text: format!("{}{at}. {then}", e.message().trim_end()),
    }
}

/// Items this version couldn't read (`Item::Other`): kept in the file but not shown. Usually
/// means an older build of the dock is reading a newer config.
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
            "{n} item{} in config.toml {} unknown to this build of the dock (an older one?). \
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
    // An empty left island (6.7b) isn't written: the dock makes one up when it needs it.
    let keep = |s: &&Section| !(s.left && s.items.is_empty());
    modify(|config| config.sections = sections.iter().filter(keep).cloned().collect());
}

/// Save the dock's look (picked in the app menu).
pub fn save_look(look: crate::render::look::Look) {
    modify(|config| config.dock.look = look);
}

/// Save the theme (picked in the app menu).
pub fn save_theme(name: &str) {
    modify(|config| config.dock.theme = name.to_owned());
}

/// Save the effect level (`None` = the theme's; picked in the app menu).
pub fn save_effects(effects: Option<crate::theme::Preset>) {
    modify(|config| config.dock.effects = effects);
}

/// Save the dock mode (picked in the app menu, 7.1b).
pub fn save_mode(mode: DockMode) {
    modify(|config| config.dock.mode = mode);
}

/// Save "Keep dock up" (app menu → Dock mode).
pub fn save_keep_up(on: bool) {
    modify(|config| config.dock.keep_up = on);
}

/// Save the top bar switch (app menu, 8.0a).
pub fn save_top_bar(on: bool) {
    modify(|config| config.dock.top_bar = on);
}

/// Save the top bar's widgets (added / removed from its right-click menu, 8.0c), keeping any
/// item this version can't read where it was.
pub fn save_top_bar_widgets(widgets: &[WidgetItem]) {
    modify(|config| {
        let others = config
            .top_bar
            .items
            .drain(..)
            .filter(|item| matches!(item, Item::Other(_)));
        let mut items: Vec<Item> = widgets.iter().cloned().map(Item::Widget).collect();
        items.extend(others);
        config.top_bar.items = items;
    });
}

/// Save the top bar's own look (`None` = the same as the dock's).
pub fn save_top_bar_look(look: Option<crate::render::look::Look>) {
    modify(|config| config.dock.top_bar_look = look);
}

/// Save where the top bar's clock sits.
pub fn save_top_bar_clock(place: ClockPlace) {
    modify(|config| config.dock.top_bar_clock = place);
}

/// Save the top bar's effect switches (hover trail, click effects).
pub fn save_top_bar_fx(trail: bool, effects: bool) {
    modify(|config| {
        config.dock.top_bar_trail = trail;
        config.dock.top_bar_effects = effects;
    });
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
    let text = format!(
        "{}{body}",
        HEADER.replace("{{APP_NAME}}", crate::brand::NAME)
    );
    std::fs::write(dir.join("config.toml"), &text)?;
    // Our own save: the change notification that follows isn't news (see reload.rs).
    reload::remember(&text);
    Ok(())
}

#[cfg(test)]
mod tests;

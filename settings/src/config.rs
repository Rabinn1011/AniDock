//! Reading and changing `%APPDATA%\<app>\config.toml` from the settings window.
//!
//! The dock owns the file's format (see the dock's `src/config`). This side only touches the
//! keys a page lets you change, through `toml_edit`, which keeps everything else exactly as
//! written: the sections and pins, the header comments, keys from a newer version. Every change
//! reads the file fresh first, so whatever the dock saved meanwhile (a drag, a menu pick) stays.
//!
//! The dock notices the save on its own (it watches the folder, 4.5) and applies it live.

use std::path::PathBuf;

use toml_edit::{DocumentMut, value};

/// `%APPDATA%\<app>\config.toml` (the same place the dock reads).
pub fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join(crate::brand::ID)
            .join("config.toml"),
    )
}

/// The file as an editable document. A missing file is an empty one (the dock fills in
/// defaults); a file with an error is refused, so we never overwrite a half-edited file.
pub fn read() -> Result<DocumentMut, String> {
    let path = path().ok_or("APPDATA isn't set")?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Couldn't read config.toml: {e}")),
    };
    text.parse::<DocumentMut>().map_err(|e| {
        format!(
            "config.toml has an error, so nothing was saved: {}",
            e.message()
        )
    })
}

/// Write the document back. To a temporary file first, then renamed over the real one: the
/// dock may read the file the instant it changes, and must never see it half-written.
pub fn write(doc: &DocumentMut) -> Result<(), String> {
    let path = path().ok_or("APPDATA isn't set")?;
    let temp = path.with_extension("toml.saving");
    let save = || -> std::io::Result<()> {
        std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
        std::fs::write(&temp, doc.to_string())?;
        // On Windows `rename` replaces an existing file in one step (MoveFileEx).
        std::fs::rename(&temp, &path)
    };
    save().map_err(|e| format!("Couldn't save config.toml: {e}"))
}

/// The `[dock]` values the page shows, read once when the window opens.
pub struct Dock {
    pub magnification: f64,
    pub hover_trail: bool,
    /// "reserve", "dodge" or "auto-hide" (7.1b).
    pub mode: String,
    /// "Keep dock up": Dodge / Auto-hide never slide the dock away (user, after 8.2).
    pub keep_up: bool,
    /// The dock's size in Dodge / Auto-hide (7.1b) and in Reserve space (7.2), × 100%.
    pub overlay_size: f64,
    pub reserve_size: f64,
    /// Windows' taskbar: "hide" or "auto-hide" (7.2).
    pub taskbar: String,
    /// The top bar (8.0a) and its switches: hover trail, click effects, the clock's place
    /// ("right" or "center", 8.0b). Its look is on the Theme page (themes.rs).
    pub top_bar: bool,
    pub top_bar_trail: bool,
    pub top_bar_effects: bool,
    pub top_bar_clock: String,
}

/// The dock modes the page offers, as the file spells them (the dock's `DockMode`).
const MODES: [&str; 3] = ["reserve", "dodge", "auto-hide"];
/// What can happen to Windows' taskbar (the dock's `TaskbarSetting`).
const TASKBAR: [&str; 2] = ["hide", "auto-hide"];
/// Where the top bar's clock can sit (the dock's `ClockPlace`).
const CLOCK: [&str; 2] = ["right", "center"];

/// A number in the file: `1` and `1.5` are both fine (an integer or a float).
fn number(v: &toml_edit::Item) -> Option<f64> {
    v.as_float().or(v.as_integer().map(|i| i as f64))
}

impl Dock {
    /// Current values; the dock's defaults for anything left out (or unreadable).
    pub fn load() -> Self {
        let doc = read().unwrap_or_default();
        let dock = doc.get("dock");
        let get = |key: &str| dock.and_then(|d| d.get(key));
        Self {
            magnification: get("magnification").and_then(number).unwrap_or(1.75),
            hover_trail: get("hover_trail").and_then(|v| v.as_bool()).unwrap_or(true),
            mode: get("mode")
                .and_then(|v| v.as_str())
                .filter(|m| MODES.contains(m))
                .unwrap_or("reserve")
                .to_owned(),
            keep_up: get("keep_up").and_then(|v| v.as_bool()).unwrap_or(false),
            overlay_size: get("overlay_size").and_then(number).unwrap_or(1.25),
            reserve_size: get("reserve_size").and_then(number).unwrap_or(1.0),
            taskbar: get("taskbar")
                .and_then(|v| v.as_str())
                .filter(|t| TASKBAR.contains(t))
                .unwrap_or("hide")
                .to_owned(),
            top_bar: get("top_bar").and_then(|v| v.as_bool()).unwrap_or(false),
            top_bar_trail: get("top_bar_trail")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            top_bar_effects: get("top_bar_effects")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            top_bar_clock: get("top_bar_clock")
                .and_then(|v| v.as_str())
                .filter(|c| CLOCK.contains(c))
                .unwrap_or("right")
                .to_owned(),
        }
    }
}

/// Change one `[dock]` setting, by the name the page uses. Only known keys with sensible values
/// get through: the page is ours, but the file is the user's. An empty value removes the key
/// (the dock's default: "Theme's choice" for `effects`, "Same as desktop" for a state's look).
pub fn set(key: &str, text: &str) -> Result<(), String> {
    use crate::themes::{BLURRED, LOOKS, PRESETS, STATES};
    // `look_when.<state>`: a look of its own while that state applies (3.7b, the Theme page).
    if let Some(state) = key.strip_prefix("look_when.") {
        // Energy saver turns blur off, so it offers only the looks without (as the dock's menu).
        let ok = STATES.contains(&state)
            && (text.is_empty()
                || LOOKS.contains(&text) && !(state == "energy_saver" && BLURRED.contains(&text)));
        if !ok {
            return Err(format!("Unknown look for {state}: {text}"));
        }
        let mut doc = read()?;
        set_look_when(&mut doc, state, (!text.is_empty()).then(|| value(text)));
        return write(&doc);
    }
    let new = match key {
        "magnification" => {
            let x: f64 = text.parse().map_err(|_| format!("Not a number: {text}"))?;
            // Two decimals, within the range the dock accepts (it clamps to 1.0–2.5 too).
            Some(value((x.clamp(1.0, 2.5) * 100.0).round() / 100.0))
        }
        "overlay_size" | "reserve_size" => {
            let x: f64 = text.parse().map_err(|_| format!("Not a number: {text}"))?;
            Some(value((x.clamp(1.0, 1.5) * 100.0).round() / 100.0))
        }
        "hover_trail" | "keep_up" | "top_bar" | "top_bar_trail" | "top_bar_effects" => {
            Some(value(text == "true"))
        }
        "top_bar_clock" if CLOCK.contains(&text) => Some(value(text)),
        // The top bar's own look (Theme page); empty = the same as the dock's.
        "top_bar_look" if text.is_empty() => None,
        "top_bar_look" if LOOKS.contains(&text) => Some(value(text)),
        "mode" if MODES.contains(&text) => Some(value(text)),
        "taskbar" if TASKBAR.contains(&text) => Some(value(text)),
        // The Theme page (7.4).
        "theme" if crate::themes::names().iter().any(|n| n == text) => Some(value(text)),
        "effects" if text.is_empty() => None,
        "effects" if PRESETS.contains(&text) => Some(value(text)),
        "look" if LOOKS.contains(&text) => Some(value(text)),
        _ => return Err(format!("Unknown setting: {key} = {text}")),
    };
    let mut doc = read()?;
    set_in(&mut doc, key, new);
    write(&doc)
}

/// `[dock] key = new` (`None` = remove it), making a `[dock]` table if the file has none yet
/// (left to itself, toml_edit would write an inline `dock = { ... }`, which reads fine but
/// looks odd).
fn set_in(doc: &mut DocumentMut, key: &str, new: Option<toml_edit::Item>) {
    if !doc.contains_table("dock") {
        doc["dock"] = toml_edit::table();
    }
    match new {
        Some(item) => doc["dock"][key] = item,
        None => {
            if let Some(dock) = doc["dock"].as_table_mut() {
                dock.remove(key);
            }
        }
    }
}

/// `[dock.look_when] state = new` (`None` = remove it; an emptied table goes too).
fn set_look_when(doc: &mut DocumentMut, state: &str, new: Option<toml_edit::Item>) {
    if !doc.contains_table("dock") {
        doc["dock"] = toml_edit::table();
    }
    let dock = doc["dock"].as_table_mut().expect("made a table above");
    if !dock.get("look_when").is_some_and(|w| w.is_table()) {
        if new.is_none() {
            return; // nothing to remove
        }
        dock.insert("look_when", toml_edit::table());
    }
    let when = dock["look_when"]
        .as_table_mut()
        .expect("a table (checked above)");
    match new {
        Some(item) => when[state] = item,
        None => {
            when.remove(state);
        }
    }
    if when.is_empty() {
        dock.remove("look_when");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_one_key_keeps_the_rest() {
        let text = "# my comment\n[dock]\nmagnification = 1.75\ntheme = \"default\"\n\n\
                    [[section]]\nname = \"Apps\"\n";
        let mut doc: DocumentMut = text.parse().unwrap();
        set_in(&mut doc, "magnification", Some(value(2.0)));
        let out = doc.to_string();
        assert!(out.contains("# my comment"));
        assert!(out.contains("magnification = 2.0"));
        assert!(out.contains("theme = \"default\""));
        assert!(out.contains("[[section]]\nname = \"Apps\""));
    }

    #[test]
    fn a_missing_dock_table_is_created() {
        let mut doc = DocumentMut::new();
        set_in(&mut doc, "hover_trail", Some(value(false)));
        let out = doc.to_string();
        assert!(out.contains("[dock]\nhover_trail = false"), "{out:?}");
    }

    #[test]
    fn removing_a_key_leaves_the_rest() {
        let mut doc: DocumentMut = "[dock]
effects = \"manga\"
look = \"mica\"
"
        .parse()
        .unwrap();
        set_in(&mut doc, "effects", None);
        assert_eq!(
            doc.to_string(),
            "[dock]
look = \"mica\"
"
        );
    }

    #[test]
    fn looks_per_state_go_in_their_own_table() {
        let mut doc: DocumentMut = "[dock]
look = \"mica\"
"
        .parse()
        .unwrap();
        set_look_when(&mut doc, "maximized", Some(value("opaque")));
        assert!(
            doc.to_string().contains(
                "[dock.look_when]
maximized = \"opaque\""
            ),
            "{doc}"
        );
        // Back to "Same as desktop": the emptied table goes too.
        set_look_when(&mut doc, "maximized", None);
        assert_eq!(
            doc.to_string(),
            "[dock]
look = \"mica\"
"
        );
        // Removing from a file without the table changes nothing.
        set_look_when(&mut doc, "task_view", None);
        assert_eq!(
            doc.to_string(),
            "[dock]
look = \"mica\"
"
        );
    }
}

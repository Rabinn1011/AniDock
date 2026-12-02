//! The Theme page (7.4): which themes there are, what each looks like (for the page's preview),
//! and the `[dock]` settings the page shows — theme, effect level, looks.
//!
//! Themes are read the way the dock reads them (the dock's `src/theme/file.rs`): the built-in
//! ones are the same TOML files, compiled into this exe too; your own are
//! `%APPDATA%\Kiradock\themes\<name>.toml`, laid over the theme in their `based_on` ("default"
//! when left out). Only what the preview draws is picked out; the dock remains the judge of
//! whether a theme file is valid (it tells the user itself when one isn't).
//!
//! Read every time the page is opened (a few small files): a theme saved meanwhile shows up.

use std::path::PathBuf;

use toml_edit::{DocumentMut, Item, Table};

use crate::{config, js_string};

/// Built-in themes: name (as config.toml spells it), label, one line about it, the file.
const BUILT_IN: [(&str, &str, &str, &str); 3] = [
    (
        "default",
        "Default",
        "Glass bar with round ends",
        include_str!("../../src/theme/default.toml"),
    ),
    (
        "anime-night",
        "Anime Night",
        "A night-time manga panel with a thick ink edge",
        include_str!("../../src/theme/anime-night.toml"),
    ),
    (
        "anime-paper",
        "Anime Paper",
        "A printed manga page: cream paper, black ink",
        include_str!("../../src/theme/anime-paper.toml"),
    ),
];

/// The example file the dock writes into the themes folder (not a theme itself).
const EXAMPLE: &str = "example";
/// How deep `based_on` may chain (guards against a file based on itself).
const MAX_CHAIN: usize = 8;

/// The looks, effect levels and states the page offers, as config.toml spells them
/// (the dock's `Look`, `Preset` and `[dock.look_when]` keys).
pub const LOOKS: [&str; 5] = ["acrylic", "mica", "tinted", "clear", "opaque"];
pub const BLURRED: [&str; 2] = ["acrylic", "mica"];
pub const PRESETS: [&str; 4] = ["none", "subtle", "anime", "manga"];
pub const STATES: [&str; 5] = [
    "window_open",
    "maximized",
    "start_search",
    "task_view",
    "energy_saver",
];

/// `%APPDATA%\Kiradock\themes`.
pub fn dir() -> Option<PathBuf> {
    config::path().map(|p| p.with_file_name("themes"))
}

/// Built-in themes first, then the files in the themes folder by name (as the dock lists them).
pub fn names() -> Vec<String> {
    let mut files: Vec<String> = dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "toml" {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_owned();
            (name != EXAMPLE && built_in(&name).is_none()).then_some(name)
        })
        .collect();
    files.sort_by_key(|n| n.to_lowercase());
    BUILT_IN
        .iter()
        .map(|t| t.0.to_owned())
        .chain(files)
        .collect()
}

fn built_in(
    name: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    BUILT_IN.iter().find(|t| t.0 == name)
}

/// The theme `name` as one table: its file laid over the one it's `based_on`.
fn resolve(name: &str, chain: &mut Vec<String>) -> Result<Table, String> {
    if chain.len() >= MAX_CHAIN || chain.iter().any(|n| n == name) {
        return Err("its based_on goes in a circle".into());
    }
    chain.push(name.to_owned());
    let text = match built_in(name) {
        Some(t) => t.3.to_owned(),
        None => {
            let path = dir()
                .map(|d| d.join(format!("{name}.toml")))
                .ok_or("there's no themes folder")?;
            std::fs::read_to_string(&path).map_err(|e| format!("can't read it: {e}"))?
        }
    };
    let doc: DocumentMut = text
        .parse()
        .map_err(|e: toml_edit::TomlError| e.message().trim_end().to_owned())?;
    let mut table = doc.as_table().clone();
    if name == "default" {
        return Ok(table);
    }
    let base = match table.remove("based_on") {
        None => "default".to_owned(),
        Some(item) => item
            .as_str()
            .ok_or("based_on must be a theme name in quotes")?
            .to_owned(),
    };
    let mut merged = resolve(&base, chain)?;
    merge(&mut merged, table);
    Ok(merged)
}

/// Lay `over` onto `base`: tables merge key by key, anything else replaces.
fn merge(base: &mut Table, over: Table) {
    for (key, item) in over {
        match (base.get_mut(&key), item) {
            (Some(Item::Table(b)), Item::Table(o)) => merge(b, o),
            (_, item) => {
                base.insert(&key, item);
            }
        }
    }
}

/// `[section] key` of a theme table.
fn get<'a>(t: &'a Table, section: &str, key: &str) -> Option<&'a Item> {
    t.get(section)?.get(key)
}

/// What the preview draws, as a JavaScript object. Values are checked into the dock's ranges
/// (theme/mod.rs); a bad colour shows as grey (the dock would refuse the theme and say why).
fn preview(t: &Table) -> String {
    let colour = |section: &str, key: &str| {
        let text = get(t, section, key).and_then(|i| i.as_str()).unwrap_or("");
        let digits = text.trim().trim_start_matches('#');
        if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
            format!("\"#{digits}\"")
        } else {
            "\"#888888\"".to_owned()
        }
    };
    let number = |section: &str, key: &str, lo: f64, hi: f64| {
        let item = get(t, section, key);
        let v = item
            .and_then(|i| i.as_float().or(i.as_integer().map(|n| n as f64)))
            .unwrap_or(lo);
        if v.is_nan() { lo } else { v.clamp(lo, hi) }
    };
    let text = |section: &str, key: &str| {
        js_string(get(t, section, key).and_then(|i| i.as_str()).unwrap_or(""))
    };
    format!(
        "{{ink:{},bar:{},accent:{},good:{},r:{},tr:{},font:{},preset:{},\
         dust:[{},{},{}],aura:[{},{}],fill:{},edgeW:{},edge:{},tone:{},toneSp:{},shade:{},\
         iconEdge:{},plate:{}}}",
        colour("colours", "ink"),
        colour("colours", "bar"),
        colour("colours", "accent"),
        colour("colours", "good"),
        number("shape", "bar_radius", 0.0, 24.0),
        number("shape", "tile_radius", 0.0, 12.0),
        text("text", "font"),
        text("effects", "preset"),
        colour("effects", "dust"),
        colour("effects", "dust_shade"),
        colour("effects", "dust_outline"),
        colour("effects", "aura"),
        colour("effects", "aura_core"),
        number("surface", "fill", 0.0, 1.0),
        number("surface", "edge_width", 0.0, 6.0),
        colour("surface", "edge"),
        number("surface", "tone", 0.0, 1.0),
        number("surface", "tone_spacing", 3.0, 12.0),
        number("surface", "shade", 0.0, 1.0),
        number("surface", "icon_edge_width", 0.0, 3.0),
        number("surface", "plate", 0.0, 1.0),
    )
}

/// One theme for the page's list.
fn entry(name: &str) -> String {
    let (label, about) = match built_in(name) {
        Some(t) => (t.1.to_owned(), t.2.to_owned()),
        None => (name.to_owned(), format!("Your theme: themes\\{name}.toml")),
    };
    let (look, problem) = match resolve(name, &mut Vec::new()) {
        Ok(t) => (preview(&t), "null".to_owned()),
        // Shown with the default's look, and the problem under its name.
        Err(e) => (
            preview(&resolve("default", &mut Vec::new()).unwrap_or_default()),
            js_string(&e),
        ),
    };
    format!(
        "{{name:{},label:{},about:{},builtIn:{},problem:{problem},look:{look}}}",
        js_string(name),
        js_string(&label),
        js_string(&about),
        built_in(name).is_some(),
    )
}

/// Everything the Theme page shows, as a JavaScript object: the themes, and the current
/// `[dock]` theme / effects / look / look_when (read fresh: the dock's menu may have changed
/// them since the window opened).
pub fn page_json() -> String {
    let doc = config::read().unwrap_or_default();
    let dock = doc.get("dock");
    let pick = |key: &str, allowed: &[&str]| {
        dock.and_then(|d| d.get(key))
            .and_then(|v| v.as_str())
            .filter(|v| allowed.contains(v))
            .map(js_string)
    };
    let names = names();
    let names_ref: Vec<&str> = names.iter().map(String::as_str).collect();
    let theme = pick("theme", &names_ref).unwrap_or_else(|| js_string("default"));
    let effects = pick("effects", &PRESETS).unwrap_or_else(|| "null".into());
    // The dock's default look is Acrylic.
    let look = pick("look", &LOOKS).unwrap_or_else(|| js_string("acrylic"));
    let when = dock.and_then(|d| d.get("look_when"));
    let look_when: Vec<String> = STATES
        .iter()
        .map(|state| {
            let v = when
                .and_then(|w| w.get(state))
                .and_then(|v| v.as_str())
                .filter(|v| LOOKS.contains(v))
                .map(js_string)
                .unwrap_or_else(|| "null".into());
            format!("{state}:{v}")
        })
        .collect();
    let themes: Vec<String> = names.iter().map(|n| entry(n)).collect();
    // The top bar's own look (8.0d; left out = the dock's), and whether the bar is on at all.
    let top_look = pick("top_bar_look", &LOOKS).unwrap_or_else(|| "null".into());
    let top_bar = dock
        .and_then(|d| d.get("top_bar"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    format!(
        "{{themes:[{}],theme:{theme},effects:{effects},look:{look},lookWhen:{{{}}},animations:{},\
         topLook:{top_look},topBar:{top_bar}}}",
        themes.join(","),
        look_when.join(","),
        animations_on(),
    )
}

/// Windows' "Animation effects" switch (Settings → Accessibility → Visual effects). Off = the
/// dock plays no effects at all, whatever the level (the dock's app/mod.rs).
fn animations_on() -> bool {
    use windows::Win32::Foundation::TRUE;
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };
    let mut on = TRUE;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut _ as _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

/// Open the themes folder in Explorer (made first if it isn't there; the dock writes the
/// example theme into it when it starts).
pub fn open_folder() -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR};
    let dir = dir().ok_or("APPDATA isn't set")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't make the themes folder: {e}"))?;
    let path = HSTRING::from(dir.as_os_str());
    // No verb = the folder's default action (Explorer), like the dock's launches.
    let done = unsafe {
        ShellExecuteW(
            None,
            PCWSTR::null(),
            &path,
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute's old-style answer: above 32 = it worked.
    if done.0 as usize > 32 {
        Ok(())
    } else {
        Err("Couldn't open the themes folder".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_themes_resolve_with_their_base() {
        let paper = resolve("anime-paper", &mut Vec::new()).unwrap();
        // Its own value...
        assert_eq!(
            get(&paper, "surface", "fill").unwrap().as_float(),
            Some(0.96)
        );
        // ...and one only the default sets (via based_on).
        assert!(get(&paper, "effects", "aura").is_some());
        let p = preview(&paper);
        assert!(p.contains("bar:\"#F3EEE2\""), "{p}");
        assert!(p.contains("preset:\"anime\""), "{p}");
    }

    #[test]
    fn every_built_in_theme_has_a_preview() {
        for (name, ..) in BUILT_IN {
            let e = entry(name);
            assert!(e.contains("problem:null"), "{name}: {e}");
        }
    }

    #[test]
    fn merge_keeps_what_over_leaves_out() {
        let mut base: Table = "[a]\nx = 1\ny = 2\n"
            .parse::<DocumentMut>()
            .unwrap()
            .as_table()
            .clone();
        let over: Table = "[a]\ny = 3\n"
            .parse::<DocumentMut>()
            .unwrap()
            .as_table()
            .clone();
        merge(&mut base, over);
        assert_eq!(get(&base, "a", "x").unwrap().as_integer(), Some(1));
        assert_eq!(get(&base, "a", "y").unwrap().as_integer(), Some(3));
    }
}

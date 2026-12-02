//! The Sections & widgets page (7.3): the dock's `[[section]]` tables as the page sees them,
//! and the page's edits written back.
//!
//! **How an edit travels.** The page gets a *model*: every section and item in file order, plus
//! a `rev` (a fingerprint of the sections as they were read). It edits its own copy, then sends
//! back the whole layout, naming each existing section and item by where it was in that model
//! (`from = [section, item]`) and new widgets by name. Here the layout is rebuilt from the
//! file's own tables, so every key we don't know (a pin's exe and arguments, keys from a newer
//! version) comes along unchanged. Items the layout leaves out are gone (unpinned / removed;
//! a pin's shortcut file stays, as when unpinning in the dock).
//!
//! **The dock edits the same tables** (dragging, pinning, Add widget). If the file changed since
//! the page's model, the `rev` won't match: nothing is saved and the page gets the fresh model.
//! While the window is open, `changed_outside` hands the page every change the dock makes.
//!
//! One step of undo (`undo`): the sections as they were before the page's last save — if
//! nothing else changed them since.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::SystemTime;

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, Value, value};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::HSTRING;

use crate::{config, icons, js_string};

/// The widgets the dock knows (its `widgets::KNOWN`), by config name.
const WIDGETS: [&str; 10] = [
    "cpu",
    "ram",
    "net",
    "disk",
    "bluetooth",
    "media",
    "volume",
    "mic",
    "awake",
    "brightness",
];

thread_local! {
    /// The `rev` of the model the page has now.
    static SENT_REV: Cell<u64> = const { Cell::new(0) };
    /// config.toml's last-modified time when `changed_outside` last looked.
    static SEEN_TIME: Cell<Option<SystemTime>> = const { Cell::new(None) };
    /// Before the last save: the sections (`None` = the file had none), and the `rev` that save
    /// left. Undo only applies while the file still has that `rev`.
    static UNDO: RefCell<Option<(Option<Item>, u64)>> = const { RefCell::new(None) };
}

/// The model of the sections in config.toml now, as JSON for the page.
pub fn model() -> Result<String, String> {
    Ok(model_of(&config::read()?))
}

/// The page's new layout (TOML text, see the module comment): save it. Returns the new model.
pub fn apply(layout: &str) -> Result<String, String> {
    let want: DocumentMut = layout.parse().map_err(|e: toml_edit::TomlError| {
        format!("The page sent a layout we can't read: {}", e.message())
    })?;
    let mut doc = config::read()?;
    if want.get("rev").and_then(|v| v.as_str()) != Some(&rev(&doc).to_string()) {
        return Err(
            "The dock changed your sections meanwhile, so they're shown as they are now. \
                    Try that again."
                .into(),
        );
    }
    let new = build(&doc, &want)?;
    let before = doc.get("section").cloned();
    // `insert` on an existing key keeps its place in the file.
    doc.insert("section", Item::ArrayOfTables(new));
    config::write(&doc)?;
    UNDO.with(|u| *u.borrow_mut() = Some((before, rev(&doc))));
    Ok(model_of(&doc))
}

/// Put the sections back as they were before the last save.
pub fn undo() -> Result<String, String> {
    let (before, after) = UNDO
        .with(|u| u.borrow_mut().take())
        .ok_or("Nothing to undo.")?;
    let mut doc = config::read()?;
    if rev(&doc) != after {
        return Err("Can't undo: the dock changed your sections since.".into());
    }
    match before {
        Some(sections) => doc.insert("section", sections),
        None => doc.remove("section"),
    };
    config::write(&doc)?;
    Ok(model_of(&doc))
}

/// config.toml changed since we last looked, and not by us: the fresh model for the page.
/// Cheap when nothing changed (one look at the file's time).
pub fn changed_outside() -> Option<String> {
    let time = config::path()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok());
    if time == SEEN_TIME.get() {
        return None;
    }
    SEEN_TIME.set(time);
    let doc = config::read().ok()?;
    (rev(&doc) != SENT_REV.get()).then(|| model_of(&doc))
}

/// The PC's fixed drives, for the disk widget's picker: JSON like `["C","D"]`.
pub fn drives() -> String {
    let mask = unsafe { GetLogicalDrives() };
    let letters: Vec<String> = (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| (b'A' + i) as char)
        // 3 = DRIVE_FIXED: internal disks, not USB sticks or DVD drives.
        .filter(|c| unsafe { GetDriveTypeW(&HSTRING::from(format!("{c}:\\"))) } == 3)
        .map(|c| format!("\"{c}\""))
        .collect();
    format!("[{}]", letters.join(","))
}

/// The `[[section]]` tables, in file order.
fn sections(doc: &DocumentMut) -> Vec<&Table> {
    match doc.get("section") {
        Some(Item::ArrayOfTables(a)) => a.iter().collect(),
        _ => Vec::new(),
    }
}

/// A section's `[[section.item]]` tables, in order.
fn items(section: &Table) -> Vec<&Table> {
    match section.get("item") {
        Some(Item::ArrayOfTables(a)) => a.iter().collect(),
        _ => Vec::new(),
    }
}

fn text<'a>(t: &'a Table, key: &str) -> &'a str {
    t.get(key).and_then(|v| v.as_str()).unwrap_or("")
}

fn flag(t: &Table, key: &str) -> bool {
    t.get(key).and_then(|v| v.as_bool()).unwrap_or(false)
}

/// `key = true`, or no key at all (how the dock writes its flags).
fn set_flag(t: &mut Table, key: &str, on: bool) {
    if on {
        t.insert(key, value(true));
    } else {
        t.remove(key);
    }
}

/// A fingerprint of the sections: keys and values, not spacing or comments.
fn rev(doc: &DocumentMut) -> u64 {
    fn table(t: &Table, h: &mut DefaultHasher) {
        "{".hash(h);
        for (key, item) in t.iter() {
            key.hash(h);
            match item {
                Item::ArrayOfTables(a) => a.iter().for_each(|t| table(t, h)),
                Item::Table(t) => table(t, h),
                Item::Value(v) => v.to_string().trim().hash(h),
                Item::None => {}
            }
        }
    }
    let mut h = DefaultHasher::new();
    sections(doc).into_iter().for_each(|t| table(t, &mut h));
    h.finish()
}

/// The model as JSON (see the module comment), and the apps' icons queued for the page.
fn model_of(doc: &DocumentMut) -> String {
    let rev = rev(doc);
    SENT_REV.set(rev);
    let pins = config::path().and_then(|p| Some(p.parent()?.join("pins")));
    let mut wanted = Vec::new();
    let mut out = format!("{{\"rev\":\"{rev}\",\"sections\":[");
    for (si, s) in sections(doc).into_iter().enumerate() {
        if si > 0 {
            out.push(',');
        }
        out += &format!(
            "{{\"name\":{},\"left\":{},\"running\":{},\"collapsed\":{},\"items\":[",
            js_string(text(s, "name")),
            flag(s, "left"),
            flag(s, "running"),
            flag(s, "collapsed"),
        );
        for (ii, it) in items(s).into_iter().enumerate() {
            if ii > 0 {
                out.push(',');
            }
            match text(it, "kind") {
                "app" => {
                    // A shortcut's name without a folder lives in the pins folder.
                    let shortcut = match (text(it, "shortcut"), &pins) {
                        ("", _) => String::new(),
                        (s, Some(dir)) if !std::path::Path::new(s).is_absolute() => {
                            dir.join(s).display().to_string()
                        }
                        (s, _) => s.to_owned(),
                    };
                    let key = format!("{shortcut}|{}|{}", text(it, "app_id"), text(it, "exe"));
                    // app_id / exe: the Pin apps page (7.3b) finds which apps are pinned.
                    out += &format!(
                        "{{\"kind\":\"app\",\"name\":{},\"icon\":{},\"app_id\":{},\"exe\":{}}}",
                        js_string(text(it, "name")),
                        js_string(&key),
                        js_string(text(it, "app_id")),
                        js_string(text(it, "exe"))
                    );
                    wanted.push(icons::Wanted {
                        key,
                        folder_id: String::new(),
                        shortcut,
                        app_id: text(it, "app_id").to_owned(),
                        exe: text(it, "exe").to_owned(),
                    });
                }
                "widget" => {
                    out += &format!(
                        "{{\"kind\":\"widget\",\"widget\":{},\"graph\":{},\"drive\":{}}}",
                        js_string(text(it, "widget")),
                        flag(it, "graph"),
                        js_string(text(it, "drive"))
                    );
                }
                other => {
                    out += &format!("{{\"kind\":\"other\",\"name\":{}}}", js_string(other));
                }
            }
        }
        out += "]}";
    }
    out += "]}";
    icons::want(wanted);
    out
}

/// The new `[[section]]` array from the page's layout, made of the file's own tables.
fn build(doc: &DocumentMut, want: &DocumentMut) -> Result<ArrayOfTables, String> {
    const GONE: &str = "The page named something that isn't in config.toml any more.";
    let old = sections(doc);
    let Some(Item::ArrayOfTables(layout)) = want.get("s") else {
        return Err("The page sent no sections.".into());
    };
    let mut used = HashSet::new();
    let mut dock = Vec::new();
    let mut left = None;
    let mut running = false;
    for s in layout.iter() {
        let is_left = flag(s, "left");
        let mut t = match s.get("from").and_then(|v| v.as_integer()) {
            Some(i) => old.get(i as usize).map(|t| (*t).clone()).ok_or(GONE)?,
            None => Table::new(),
        };
        t.remove("item");
        let name = text(s, "name").trim();
        let fallback = if is_left { "Left" } else { "Section" };
        t.insert("name", value(if name.is_empty() { fallback } else { name }));
        // One section gets the open apps; the left island never does (the dock's rule).
        let runs = !is_left && !running && flag(s, "running");
        running |= runs;
        set_flag(&mut t, "running", runs);
        set_flag(&mut t, "collapsed", !is_left && flag(s, "collapsed"));
        set_flag(&mut t, "left", is_left);

        let mut list = ArrayOfTables::new();
        let wanted = s.get("items").and_then(|v| v.as_array());
        for it in wanted.into_iter().flat_map(|a| a.iter()) {
            let Some(it) = it.as_inline_table() else {
                continue;
            };
            let mut item = if let Some(from) = it.get("from").and_then(Value::as_array) {
                let at = (
                    from.get(0).and_then(Value::as_integer),
                    from.get(1).and_then(Value::as_integer),
                );
                let (Some(si), Some(ii)) = at else {
                    return Err(GONE.into());
                };
                if !used.insert((si, ii)) {
                    return Err("The page sent an item twice; nothing was saved.".into());
                }
                old.get(si as usize)
                    .and_then(|t| items(t).get(ii as usize).map(|t| (*t).clone()))
                    .ok_or(GONE)?
            } else if let Some(app) = it.get("app").and_then(|v| v.as_inline_table()) {
                // A new pin from the Pin apps page (7.3b): what the dock writes for a running
                // app dragged in — name, app_id and / or exe, no shortcut.
                let get = |k: &str| app.get(k).and_then(|v| v.as_str()).unwrap_or("").trim();
                let (name, app_id, exe) = (get("name"), get("app_id"), get("exe"));
                if name.is_empty() || (app_id.is_empty() && exe.is_empty()) {
                    return Err("The page sent an app without a name or a way to start it.".into());
                }
                let mut t = Table::new();
                t.insert("kind", value("app"));
                t.insert("name", value(name));
                if !app_id.is_empty() {
                    t.insert("app_id", value(app_id));
                }
                if !exe.is_empty() {
                    t.insert("exe", value(exe));
                }
                t
            } else {
                let name = it
                    .get("widget")
                    .and_then(|v| v.as_str())
                    .filter(|w| WIDGETS.contains(w))
                    .ok_or("The page asked for a widget the dock doesn't know.")?;
                let mut t = Table::new();
                t.insert("kind", value("widget"));
                t.insert("widget", value(name));
                t
            };
            if text(&item, "kind") == "widget" {
                if let Some(on) = it.get("graph").and_then(|v| v.as_bool()) {
                    set_flag(&mut item, "graph", on);
                }
                if let Some(drive) = it.get("drive").and_then(|v| v.as_str()) {
                    match drive.trim() {
                        "" => {
                            item.remove("drive");
                        }
                        d if d.len() == 1 && d.chars().all(|c| c.is_ascii_alphabetic()) => {
                            item.insert("drive", value(d.to_ascii_uppercase()));
                        }
                        _ => return Err(format!("\"{drive}\" isn't a drive letter.")),
                    }
                }
            }
            // No remembered place in the file: written where it now stands in the list.
            item.set_position(None);
            list.push(item);
        }
        let empty = list.is_empty();
        if !empty {
            t.insert("item", Item::ArrayOfTables(list));
        }
        t.set_position(None);
        if !is_left {
            dock.push(t);
        } else if !empty && left.is_none() {
            // Saved only while something is in it (as the dock does).
            left = Some(t);
        }
    }
    if dock.is_empty() {
        return Err("The dock needs at least one section.".into());
    }
    let mut out = ArrayOfTables::new();
    // The dock keeps the left island last.
    dock.into_iter().chain(left).for_each(|t| out.push(t));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"# header
[dock]
magnification = 1.75

[[section]]
name = "Apps"
running = true

[[section.item]]
kind = "app"
name = "Firefox"
exe = 'C:\Program Files\Mozilla Firefox\firefox.exe'
future_key = 7

[[section]]
name = "System"

[[section.item]]
kind = "widget"
widget = "cpu"

[[section]]
name = "Left"
left = true

[[section.item]]
kind = "widget"
widget = "disk"
drive = "D"
"#;

    fn run(layout: &str) -> Result<String, String> {
        let doc: DocumentMut = FILE.parse().unwrap();
        let want: DocumentMut = layout.parse().unwrap();
        let mut doc2 = doc.clone();
        let new = build(&doc, &want)?;
        doc2.insert("section", Item::ArrayOfTables(new));
        Ok(doc2.to_string())
    }

    #[test]
    fn moving_and_reordering_keeps_every_key() {
        // System first, Firefox moved into it after the CPU, Apps left empty and folded.
        let out = run(r#"
            [[s]]
            from = 1
            name = "System"
            items = [{ from = [1, 0], graph = true }, { from = [0, 0] }]
            [[s]]
            from = 0
            name = "Apps"
            running = true
            collapsed = true
            items = []
            [[s]]
            from = 2
            name = "Left"
            left = true
            items = [{ from = [2, 0], drive = "C" }]
        "#)
        .unwrap();
        let system = out.find("name = \"System\"").unwrap();
        let apps = out.find("name = \"Apps\"").unwrap();
        let cpu = out.find("widget = \"cpu\"").unwrap();
        let firefox = out.find("name = \"Firefox\"").unwrap();
        assert!(system < cpu && cpu < firefox && firefox < apps, "{out}");
        assert!(out.contains("future_key = 7"), "{out}");
        assert!(out.contains("graph = true"), "{out}");
        assert!(out.contains("drive = \"C\""), "{out}");
        assert!(out.contains("collapsed = true"), "{out}");
        assert!(out.starts_with("# header\n[dock]"), "{out}");
        // The left island stays last.
        assert!(out.find("left = true").unwrap() > apps, "{out}");
    }

    #[test]
    fn new_widgets_and_sections_and_removals() {
        let out = run(r#"
            [[s]]
            from = 0
            name = "Apps"
            running = true
            items = []
            [[s]]
            name = "  "
            items = [{ widget = "volume" }]
        "#)
        .unwrap();
        assert!(!out.contains("Firefox"), "{out}");
        assert!(!out.contains("cpu"), "{out}");
        // The empty left island isn't written; a blank name gets one.
        assert!(!out.contains("left = true"), "{out}");
        assert!(out.contains("name = \"Section\""), "{out}");
        assert!(
            out.contains("[[section.item]]\nkind = \"widget\"\nwidget = \"volume\""),
            "{out}"
        );
        // The result reads back as two sections.
        let doc: DocumentMut = out.parse().unwrap();
        assert_eq!(sections(&doc).len(), 2);
    }

    #[test]
    fn a_new_pin_from_the_pin_apps_page() {
        let out = run(r#"
            [[s]]
            from = 0
            items = [{ from = [0, 0] }, { app = { name = "Calculator", app_id = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", exe = "" } }]
        "#)
        .unwrap();
        assert!(out.contains("[[section.item]]\nkind = \"app\"\nname = \"Calculator\"\napp_id = \"Microsoft.WindowsCalculator_8wekyb3d8bbwe!App\"\n"), "{out}");
        let nameless = "[[s]]\nitems = [{ app = { name = \"\", exe = \"x.exe\" } }]\n";
        assert!(run(nameless).is_err());
    }

    #[test]
    fn bad_layouts_are_refused() {
        let twice = r#"
            [[s]]
            from = 0
            items = [{ from = [0, 0] }, { from = [0, 0] }]
        "#;
        assert!(run(twice).is_err());
        let unknown = "[[s]]\nitems = [{ widget = \"toaster\" }]\n";
        assert!(run(unknown).is_err());
        let gone = "[[s]]\nfrom = 9\nitems = []\n";
        assert!(run(gone).is_err());
        let only_left = "[[s]]\nleft = true\nitems = []\n";
        assert!(run(only_left).is_err());
    }

    #[test]
    fn the_fingerprint_ignores_spacing_but_not_values() {
        let a: DocumentMut = FILE.parse().unwrap();
        let b: DocumentMut = FILE
            .replace("name = \"Apps\"", "name   =   \"Apps\"")
            .parse()
            .unwrap();
        let c: DocumentMut = FILE.replace("\"Apps\"", "\"Apps!\"").parse().unwrap();
        assert_eq!(rev(&a), rev(&b));
        assert_ne!(rev(&a), rev(&c));
    }
}

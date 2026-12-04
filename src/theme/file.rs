//! Theme files: finding them, reading them (with `based_on`), and the example file.

use std::path::PathBuf;

use super::Theme;
use crate::config::{Problem, config_dir};

/// The built-in default theme, as written in a theme file.
pub(super) const DEFAULT: &str = include_str!("default.toml");

/// Built-in themes, by name, as written in theme files (6.8: the anime ones, `based_on` the
/// default like a user's file).
const BUILT_IN: [(&str, &str); 3] = [
    ("default", DEFAULT),
    ("anime-night", include_str!("anime-night.toml")),
    ("anime-paper", include_str!("anime-paper.toml")),
];

/// The example file written into the themes folder (never listed as a theme itself).
const EXAMPLE: &str = "example";

/// How deep `based_on` may chain (a → b → c ...): guards against a file based on itself.
const MAX_CHAIN: usize = 8;

/// `%APPDATA%\<app>\themes`.
pub fn themes_dir() -> Option<PathBuf> {
    Some(config_dir()?.join("themes"))
}

/// The themes to pick from: built-in first, then the files in the themes folder (by name,
/// without ".toml"; a file named like a built-in theme is skipped).
pub fn names() -> Vec<String> {
    let mut files: Vec<String> = themes_dir()
        .and_then(|dir| std::fs::read_dir(dir).ok())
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
        .map(|(name, _)| name.to_string())
        .chain(files)
        .collect()
}

/// The text of the built-in theme `name`, if there's one.
fn built_in(name: &str) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, text)| *text)
}

/// The theme called `name`: built in, or read from its file (plus what it's based on).
pub fn load(name: &str) -> Result<Theme, Problem> {
    let mut chain = Vec::new();
    let value = resolve(name, &mut chain)?;
    value.try_into::<Theme>().map_err(|e| Problem {
        title: format!("{} couldn't use the theme \"{name}\"", crate::brand::NAME),
        text: format!(
            "{}. Using the default theme meanwhile.",
            e.message().trim_end()
        ),
    })
}

/// The theme `name` as one merged TOML table. `chain` = the names on the way here.
fn resolve(name: &str, chain: &mut Vec<String>) -> Result<toml::Value, Problem> {
    let problem = |text: String| Problem {
        title: format!("{} couldn't use the theme \"{name}\"", crate::brand::NAME),
        text: format!("{text} Using the default theme meanwhile."),
    };
    if name == "default" {
        return toml::from_str(DEFAULT).map_err(|e| problem(e.to_string()));
    }
    if chain.len() >= MAX_CHAIN || chain.iter().any(|n| n == name) {
        return Err(problem(format!(
            "Its based_on goes in a circle ({} → {name}).",
            chain.join(" → ")
        )));
    }
    chain.push(name.to_owned());
    let text = match built_in(name) {
        Some(text) => text.to_owned(),
        None => {
            let path = themes_dir()
                .map(|d| d.join(format!("{name}.toml")))
                .ok_or_else(|| problem("There's no themes folder.".into()))?;
            std::fs::read_to_string(&path)
                .map_err(|e| problem(format!("Can't read {}: {e}.", path.display())))?
        }
    };
    let mut table: toml::Table = toml::from_str(&text).map_err(|e| {
        let line = e.span().map(|s| text[..s.start].matches('\n').count() + 1);
        let at = line.map(|n| format!(" (line {n})")).unwrap_or_default();
        problem(format!("{}{at}.", e.message().trim_end()))
    })?;
    let base = match table.remove("based_on") {
        None => "default".to_owned(),
        Some(toml::Value::String(s)) => s,
        Some(_) => return Err(problem("based_on must be a theme name in quotes.".into())),
    };
    let mut merged = resolve(&base, chain)?;
    merge(&mut merged, toml::Value::Table(table));
    Ok(merged)
}

/// Lay `over` onto `base`: tables merge key by key, anything else replaces.
fn merge(base: &mut toml::Value, over: toml::Value) {
    match (base, over) {
        (toml::Value::Table(base), toml::Value::Table(over)) => {
            for (key, value) in over {
                match base.get_mut(&key) {
                    Some(slot) => merge(slot, value),
                    None => {
                        base.insert(key, value);
                    }
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

/// Write `themes\example.toml` (every value of the default theme, commented out) if it
/// isn't there yet. Never overwrites: it's the user's to edit.
pub fn write_example() {
    let Some(dir) = themes_dir() else {
        return;
    };
    let path = dir.join(format!("{EXAMPLE}.toml"));
    if path.exists() {
        return;
    }
    let commented: String = DEFAULT
        .lines()
        .map(|line| match line {
            "" => "\n".to_owned(),
            l if l.starts_with('#') => format!("{l}\n"),
            l => format!("# {l}\n"),
        })
        .collect();
    let text = format!(
        "# An example {app} theme: every value of the default theme.\n\
         #\n\
         # To make your own: copy this file in this folder, rename the copy (e.g. mine.toml),\n\
         # remove the '# ' in front of the values you want to change, and change them. Pick it\n\
         # in the app menu → Theme (or theme = \"mine\" under [dock] in config.toml).\n\
         # Saving the file updates the dock at once. Values left out come from the theme named\n\
         # in based_on (\"default\" if left out). This file itself isn't offered as a theme.\n\
         \n\
         # based_on = \"default\"\n\
         \n\
         {commented}",
        app = crate::brand::NAME,
    );
    let written = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, text));
    if let Err(e) = written {
        eprintln!("couldn't write {}: {e}", path.display());
    }
}

#[cfg(test)]
pub(super) fn merged_for_test(over: &str) -> Result<Theme, String> {
    let mut merged: toml::Value = toml::from_str(DEFAULT).map_err(|e| e.to_string())?;
    merge(
        &mut merged,
        toml::from_str(over).map_err(|e| e.to_string())?,
    );
    merged.try_into::<Theme>().map_err(|e| e.to_string())
}

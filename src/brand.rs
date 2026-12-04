//! The app's name, in one place (P.2: the first name was already taken). The settings program
//! and the installer use this same file (`#[path]` in settings/src/main.rs, setup/src/main.rs).
//!
//! **To rename the app:** change the constants below, the `name =` line in Cargo.toml, in
//! settings/Cargo.toml and in setup/Cargo.toml (they name the exes; a test checks they match
//! `EXE` / `SETTINGS_EXE` / `SETUP_EXE`),
//! and add the old `ID` to `OLD_IDS` so people's settings move over (shell/migrate.rs). Code
//! and comments say "the app" / "the dock" instead of the name; the test below fails if an old
//! name is left anywhere in the source.

// Not every item is used by both programs.
#![allow(dead_code)]

/// Shown to people: menus, window titles, the tray tooltip, messages.
pub const NAME: &str = "AniDock";
/// Behind the scenes: the `%APPDATA%` / `%LOCALAPPDATA%` folders, the startup (Run) value, the
/// single-instance locks and the start of every window class name. ASCII letters only.
pub const ID: &str = "AniDock";
/// The exe names without ".exe" (= the Cargo package names).
pub const EXE: &str = "anidock";
pub const SETTINGS_EXE: &str = "anidock-settings";
/// The installer (8.5). Installed, its copy is the uninstaller.
pub const SETUP_EXE: &str = "anidock-setup";
/// Environment variables for debugging start with this and `_` (`ANIDOCK_PROFILE`, ...).
pub const ENV: &str = "ANIDOCK";
/// The IDs the app had before, newest first: their folders and startup value move over once.
pub const OLD_IDS: &[&str] = &["Kiradock"];

/// A debugging environment variable: `env("PROFILE")` = `ANIDOCK_PROFILE`.
pub fn env(name: &str) -> String {
    format!("{ENV}_{name}")
}

/// A wide (UTF-16, zero-ended) string made of string constants, built at compile time — what
/// Windows wants for window class names, titles and lock names: `wide!(brand::ID, "Bar")`.
/// (Windows' own `w!` takes only a written-out "literal", not constants.)
#[macro_export]
macro_rules! wide {
    ($($part:expr),+ $(,)?) => {{
        const LEN: usize = 1 $(+ $part.len())+;
        static WIDE: [u16; LEN] = $crate::brand::join_wide(&[$($part),+]);
        ::windows::core::PCWSTR::from_raw(WIDE.as_ptr())
    }};
}

/// `parts` joined, as UTF-16 with a 0 at the end. `N` must be their length + 1 (`wide!` works
/// it out). ASCII only, checked while compiling.
pub const fn join_wide<const N: usize>(parts: &[&str]) -> [u16; N] {
    let mut out = [0u16; N];
    let mut at = 0;
    let mut p = 0;
    while p < parts.len() {
        let bytes = parts[p].as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            assert!(bytes[i].is_ascii(), "wide!: ASCII only");
            out[at] = bytes[i] as u16;
            at += 1;
            i += 1;
        }
        p += 1;
    }
    assert!(at + 1 == N, "wide!: wrong length");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_joins_the_parts() {
        let w = wide!("Local\\", ID, ".Dock");
        let text = unsafe { w.to_string() }.unwrap();
        assert_eq!(text, format!("Local\\{ID}.Dock"));
    }

    #[test]
    fn the_names_agree() {
        assert!(ID.bytes().all(|b| b.is_ascii_alphanumeric()));
        assert_eq!(ENV, EXE.to_ascii_uppercase());
        assert_eq!(SETTINGS_EXE, format!("{EXE}-settings"));
        assert_eq!(SETUP_EXE, format!("{EXE}-setup"));
        assert!(!OLD_IDS.iter().any(|old| old.eq_ignore_ascii_case(ID)));
    }

    /// The exes are named by the Cargo.toml package names: they have to be `EXE` and
    /// `SETTINGS_EXE` (this file is compiled into both programs).
    #[test]
    fn the_exes_are_named_as_here() {
        let package = env!("CARGO_PKG_NAME");
        let expected = if package.ends_with("-settings") {
            SETTINGS_EXE
        } else if package.ends_with("-setup") {
            SETUP_EXE
        } else {
            EXE
        };
        assert_eq!(package, expected);
    }

    /// No old name left in the code (dock, settings program, installer), except where it has to be:
    /// this file and the migration.
    #[test]
    fn no_old_name_is_left() {
        // From the dock's folder (the other programs' tests run from theirs: go up one).
        let mut root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        if !root.join("settings").is_dir() {
            root = root.parent().unwrap_or(root);
        }
        let mut found = Vec::new();
        for dir in ["src", "settings/src", "setup/src"] {
            scan(&root.join(dir), &mut found);
        }
        assert!(found.is_empty(), "old name in: {found:#?}");
    }

    fn scan(dir: &std::path::Path, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                scan(&path, found);
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name == "brand.rs" || name == "migrate.rs" {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue; // not text (icons, fonts)
            };
            let lower = text.to_ascii_lowercase();
            for old in OLD_IDS {
                if lower.contains(&old.to_ascii_lowercase()) {
                    found.push(format!("{} ({old})", path.display()));
                }
            }
        }
    }
}

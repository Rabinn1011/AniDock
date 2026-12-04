//! After a rename (P.2): people's settings move over to the new name, once, at start-up.
//!
//! For each old ID in `brand::OLD_IDS` (the app was called "Kiradock" first):
//! - `%APPDATA%\<old>` (config.toml, pins, themes) and `%LOCALAPPDATA%\<old>` (the saved
//!   taskbar setting, the settings window's browser data) are renamed to the new ID — unless
//!   the new folder is there already (then the new one wins and the old stays as it is);
//! - the "Open at boot" startup value moves over (shell/autostart.rs `migrate`).
//!
//! Skipped while a dock under the old name is still running: its saved taskbar setting is in
//! the old folder, and it needs it to put the taskbar back when it closes. A few checks for
//! folders that aren't there: nothing measurable at start-up.

use std::path::Path;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::HSTRING;

use crate::brand;
use crate::shell::autostart;

pub fn run() {
    for &old in brand::OLD_IDS {
        if dock_running(old) {
            eprintln!("{old} is still running: its settings move over next time");
            continue;
        }
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                move_folder(Path::new(&base), old);
            }
        }
        autostart::migrate(old);
    }
}

/// Is a dock under the name `old` running? Its single-instance lock (app/mod.rs `run`) exists.
fn dock_running(old: &str) -> bool {
    let lock = HSTRING::from(format!("Local\\{old}.Dock"));
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &lock) } {
        Ok(handle) => {
            unsafe {
                let _ = CloseHandle(handle);
            }
            true
        }
        Err(_) => false,
    }
}

/// `base\old` → `base\<ID>`, if the old folder is there and the new one isn't. One rename moves
/// everything; if that's refused (a file in use), what can be moved goes one by one.
fn move_folder(base: &Path, old: &str) {
    let (from, to) = (base.join(old), base.join(brand::ID));
    // (`to.exists()` is also true when only the letter case changed: Windows paths ignore it.)
    if !from.is_dir() || to.exists() {
        return;
    }
    match std::fs::rename(&from, &to) {
        Ok(()) => eprintln!("moved {} → {}", from.display(), to.display()),
        Err(e) => {
            eprintln!("couldn't move {} ({e}): moving what I can", from.display());
            if std::fs::create_dir_all(&to).is_err() {
                return;
            }
            for entry in std::fs::read_dir(&from).into_iter().flatten().flatten() {
                let target = to.join(entry.file_name());
                if let Err(e) = std::fs::rename(entry.path(), &target) {
                    eprintln!("  left {} ({e})", entry.path().display());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_moves_once_and_never_over_a_new_one() {
        let base = std::env::temp_dir().join(format!("migrate-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("OldName").join("pins")).unwrap();
        std::fs::write(base.join("OldName").join("config.toml"), "x = 1").unwrap();
        move_folder(&base, "OldName");
        assert!(!base.join("OldName").exists());
        assert!(base.join(brand::ID).join("config.toml").is_file());
        assert!(base.join(brand::ID).join("pins").is_dir());
        // An old folder showing up again doesn't overwrite the new one.
        std::fs::create_dir_all(base.join("OldName")).unwrap();
        std::fs::write(base.join("OldName").join("config.toml"), "x = 2").unwrap();
        move_folder(&base, "OldName");
        let kept = std::fs::read_to_string(base.join(brand::ID).join("config.toml")).unwrap();
        assert_eq!(kept, "x = 1");
        let _ = std::fs::remove_dir_all(&base);
    }
}

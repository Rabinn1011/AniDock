//! What installing and uninstalling actually do, step by step. Both run on a worker thread (the
//! window stays responsive) and report how far they are through `progress` (0.0–1.0).
//!
//! Install (per user, no admin rights):
//!   1. close a running dock / settings window the normal way (the dock restores the taskbar)
//!   2. unpack the exes into `%LOCALAPPDATA%\Programs\AniDock`, plus a copy of this program as
//!      `uninstall.exe`
//!   3. a Start menu shortcut, an entry in Apps & features, "start with Windows" if ticked
//!   4. start the dock if ticked
//!
//! Uninstall undoes all of it, and makes sure the Windows taskbar is back first. The person's
//! settings and pins stay unless they ticked "Also delete my settings and pins".

use std::path::Path;
use std::time::Duration;

use crate::system::{self, Value};
use crate::{brand, payload};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PUBLISHER: &str = "Rabinn1011";
const HOME_PAGE: &str = "https://github.com/Rabinn1011/AniDock";
pub const TAGLINE: &str = "A light, magnifying dock for your Windows taskbar.";
const UNINSTALLER: &str = "uninstall.exe";
/// How long a running dock gets to close itself before we give up.
const PATIENCE: Duration = Duration::from_secs(15);

pub struct InstallOptions {
    pub start_with_windows: bool,
    pub open_when_done: bool,
}

/// Install. `Ok(true)` = installed and the dock was started.
pub fn install(options: &InstallOptions, progress: &dyn Fn(f32)) -> Result<bool, String> {
    let files = payload::files()?;
    if files.is_empty() {
        return Err(
            "This is a development build of the installer: it has no files inside. \
                    Build the real one with tools\\package.ps1."
                .into(),
        );
    }
    let dir = system::install_dir()?;
    progress(0.03);

    system::close_the_app(PATIENCE)?;
    progress(0.1);

    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("couldn't make the folder {} ({e})", dir.display()))?;
    let total: u64 = files.iter().map(|f| f.size as u64).sum::<u64>().max(1);
    let mut done = 0u64;
    for file in &files {
        let data = file.unpack()?;
        write_replacing(&dir.join(file.name), &data)?;
        done += file.size as u64;
        progress(0.1 + 0.7 * done as f32 / total as f32);
    }
    let me = std::env::current_exe().map_err(|e| format!("couldn't find this installer ({e})"))?;
    let uninstaller = dir.join(UNINSTALLER);
    if !same_file(&me, &uninstaller) {
        let data = std::fs::read(&me).map_err(|e| format!("couldn't read this installer ({e})"))?;
        write_replacing(&uninstaller, &data)?;
    }
    progress(0.85);

    let dock = dir.join(format!("{}.exe", brand::EXE));
    system::make_shortcut(&system::start_menu_link()?, &dock, TAGLINE)?;
    register(&dir, &dock, &uninstaller, total)?;
    if options.start_with_windows {
        let quoted = format!("\"{}\"", dock.display());
        system::set_values(system::RUN_KEY, &[(brand::ID, Value::Text(&quoted))])?;
        // Ticking it here also overrides an earlier "Disabled" in Task Manager (as the dock's
        // own "Open at boot" does).
        system::delete_value(system::APPROVED_KEY, brand::ID);
    } else if runs_from(&dir) {
        system::delete_value(system::RUN_KEY, brand::ID);
    }
    progress(0.95);

    if options.open_when_done {
        system::launch(&dock)?;
    }
    progress(1.0);
    Ok(options.open_when_done)
}

/// The entry in Settings → Apps → Installed apps ("Apps & features").
fn register(dir: &Path, dock: &Path, uninstaller: &Path, bytes: u64) -> Result<(), String> {
    let icon = format!("{},0", dock.display());
    let location = dir.display().to_string();
    let uninstall = format!("\"{}\" --uninstall", uninstaller.display());
    let quiet = format!("{uninstall} --silent");
    system::set_values(
        &system::uninstall_key(),
        &[
            ("DisplayName", Value::Text(brand::NAME)),
            ("DisplayVersion", Value::Text(VERSION)),
            ("Publisher", Value::Text(PUBLISHER)),
            ("DisplayIcon", Value::Text(&icon)),
            ("InstallLocation", Value::Text(&location)),
            ("UninstallString", Value::Text(&uninstall)),
            ("QuietUninstallString", Value::Text(&quiet)),
            ("URLInfoAbout", Value::Text(HOME_PAGE)),
            ("NoModify", Value::Number(1)),
            ("NoRepair", Value::Number(1)),
            ("EstimatedSize", Value::Number((bytes / 1024) as u32)),
        ],
    )
}

/// Uninstall. `wipe` = also delete the person's settings and pins.
pub fn uninstall(wipe: bool, progress: &dyn Fn(f32)) -> Result<(), String> {
    let dir = system::install_dir()?;
    progress(0.05);

    system::close_the_app(PATIENCE)?;
    progress(0.3);
    // The dock gives the taskbar back when it closes; this also covers a dock that crashed
    // earlier and couldn't (it re-shows the taskbar and restores its saved setting).
    let dock = dir.join(format!("{}.exe", brand::EXE));
    if dock.exists() {
        system::run_and_wait(&dock, &["--restore-taskbar"], Duration::from_secs(10));
    }
    progress(0.45);

    // "Start with Windows" — only if it's this copy's (a developer's own build may use it).
    if runs_from(&dir) {
        system::delete_value(system::RUN_KEY, brand::ID);
        system::delete_value(system::APPROVED_KEY, brand::ID);
    }
    if let Ok(link) = system::start_menu_link() {
        let _ = std::fs::remove_file(link);
    }
    system::delete_key(&system::uninstall_key());
    progress(0.6);

    // Only our own files, by name — never "everything in the folder".
    for name in [
        format!("{}.exe", brand::EXE),
        format!("{}.exe", brand::SETTINGS_EXE),
        UNINSTALLER.to_string(),
    ] {
        remove(&dir.join(name))?;
    }
    let _ = std::fs::remove_dir(&dir); // only if it's empty now
    progress(0.8);

    if wipe {
        for data in system::data_dirs()? {
            match std::fs::remove_dir_all(&data) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("couldn't delete {} ({e})", data.display())),
            }
        }
    }
    progress(1.0);
    Ok(())
}

/// Does the "start with Windows" value point into `dir`?
fn runs_from(dir: &Path) -> bool {
    system::get_text(system::RUN_KEY, brand::ID)
        .is_some_and(|v| system::is_inside(Path::new(v.trim_matches('"')), dir))
}

/// Write `data` to `path` through a temporary file next to it, so a half-written exe never
/// stands where the real one was.
fn write_replacing(path: &Path, data: &[u8]) -> Result<(), String> {
    let temp = path.with_extension("new");
    std::fs::write(&temp, data).map_err(|e| format!("couldn't write {} ({e})", temp.display()))?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        format!("couldn't replace {} ({e})", path.display())
    })
}

fn remove(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("couldn't delete {} ({e})", path.display())),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    canon(a).is_some() && canon(a) == canon(b)
}

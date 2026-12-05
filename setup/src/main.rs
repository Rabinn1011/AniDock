// The installer (8.5): one exe that installs the dock for the person running it (no admin
// rights), and — copied into the install folder as uninstall.exe — removes it again.
//
//   anidock-setup.exe                      the install window (design "A", the user's pick)
//   anidock-setup.exe --silent             install with the defaults, no window (package managers)
//   uninstall.exe --uninstall [--silent]   the uninstall window (or none); Apps & features runs it
//
// The dock's two exes are packed inside this one (build.rs, payload.rs). Release builds come
// from tools/package.ps1.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
#[path = "../../src/brand.rs"]
mod brand;
// The logo's shapes, shared with the dock (its Start button) and the exe icons.
#[allow(dead_code)]
#[path = "../../src/ui/logo.rs"]
mod logo;
mod payload;
mod steps;
mod system;
mod ui;

use std::path::PathBuf;

/// Passed to the copy of the uninstaller that runs from the temp folder.
const FROM_TEMP: &str = "--from-temp";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);
    let silent = has("--silent");

    if has("--uninstall") {
        // Running from the install folder: Windows won't let a running exe delete itself or
        // its folder. Step out to a copy in the temp folder and let that one do it.
        if !has(FROM_TEMP) && runs_from_install_dir() && relaunch_from_temp(&args) {
            return;
        }
        let ok = if silent {
            steps::uninstall(false, &|_| {}).is_ok()
        } else {
            ui::run(ui::Mode::Uninstall)
        };
        if has(FROM_TEMP)
            && let Ok(me) = std::env::current_exe()
        {
            system::delete_after_exit(&me);
        }
        std::process::exit(if ok { 0 } else { 1 });
    }

    let ok = if silent {
        let options = steps::InstallOptions {
            start_with_windows: true,
            open_when_done: false,
        };
        steps::install(&options, &|_| {}).is_ok()
    } else {
        ui::run(ui::Mode::Install)
    };
    std::process::exit(if ok { 0 } else { 1 });
}

fn runs_from_install_dir() -> bool {
    match (std::env::current_exe(), system::install_dir()) {
        (Ok(me), Ok(dir)) => system::is_inside(&me, &dir),
        _ => false,
    }
}

/// Copy this exe to the temp folder and start it there with the same flags. `false` if that
/// didn't work (then we carry on from here and leave uninstall.exe behind).
fn relaunch_from_temp(args: &[String]) -> bool {
    let Ok(me) = std::env::current_exe() else {
        return false;
    };
    let temp: PathBuf = std::env::temp_dir().join(format!(
        "{}-uninstall-{}.exe",
        brand::EXE,
        std::process::id()
    ));
    if std::fs::copy(&me, &temp).is_err() {
        return false;
    }
    std::process::Command::new(&temp)
        .args(args)
        .arg(FROM_TEMP)
        .spawn()
        .is_ok()
}

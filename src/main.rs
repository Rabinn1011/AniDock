// The dock: a magnifying dock replacing the Windows taskbar: pinned + running apps; click to
// launch / focus / minimize / cycle, drag to reorder / pin / unpin. The bar reserves the bottom edge, moves the real taskbar
// aside, and a panic hook + watchdog process put the taskbar back even if the dock crashes.
//
// Flags:  --auto-hide-taskbar  only auto-hide the real taskbar (default: hide it completely)
//         --restore-taskbar  undo a previous run that died without restoring, then exit
//         --debug-windows    show the tracked-window list (overlay + console)
//         --watchdog <pid>   (internal) the crash watchdog; started by the dock itself
//         --test-panic       (debug builds only) panic inside the window procedure after 2 s
//
// In debug builds we keep the console window so `println!` logs are visible.
// In release builds the "windows" subsystem means no console pops up.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The app's name (brand.rs), first: its `wide!` macro is used everywhere below.
#[macro_use]
mod brand;
// The code is grouped by area, one folder each (see each folder's mod.rs):
mod anim; // springs, tweens, dust effect
mod app; // the dock process: startup, window messages, frames, mouse, menus
mod apps; // windows and apps: tracking, icons, pins, jump lists, actions
mod config; // config.toml
mod render; // GPU drawing + the dock's look (blur / tint)
mod shell; // standing in for the Windows taskbar
mod theme; // colours, corner roundness, font, effect preset: built-in + theme files
mod ui; // what's on screen: dock, status island, previews, menus
mod widgets; // CPU and friends: the Widget trait, its scheduler, the built-in widgets

use shell::{taskbar, watchdog};
use windows::core::Result;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // After a rename, the old name's settings move over (once) before anything reads them.
    // (The watchdog is started by a dock that has done it already.)
    if !args.iter().any(|a| a == "--watchdog") {
        shell::migrate::run();
    }
    if args.iter().any(|a| a == "--restore-taskbar") {
        if taskbar::restore_saved() {
            println!("Taskbar setting restored.");
        } else {
            println!("Nothing saved to restore (taskbar windows re-shown anyway).");
        }
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--watchdog") {
        if let Some(pid) = args.get(i + 1).and_then(|p| p.parse().ok()) {
            watchdog::run(pid);
        }
        return Ok(());
    }
    app::run(&args)
}

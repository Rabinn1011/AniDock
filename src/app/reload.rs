//! Live config reload (4.5): config.toml was saved → the dock takes the new sections and
//! settings, animating to them. How the change is noticed: config/reload.rs.

use super::*;

/// Editors may save in several steps (truncate + write, or write a temporary file and
/// rename it): read the file once it's been quiet this long (ms). Each change restarts it.
const SETTLE_MS: u32 = 300;

/// The `[dock]` settings: magnification, looks, hover trail. At startup and on reload.
pub(super) fn apply_settings(dock: &mut Dock, settings: config::DockSettings) {
    dock.set_magnification(settings.magnification);
    look::choose(settings.look);
    look::set_overrides(settings.look_when);
    TRAIL_SETTING.store(settings.hover_trail, Ordering::SeqCst);
    let trail = settings.hover_trail && animations_enabled();
    dock.set_trail(trail);
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_trail(trail)).ok());
}

/// The main loop saw the config folder's change handle go off: wait for the next change,
/// and (re)start the settle timer.
pub(super) fn config_folder_changed(hwnd: HWND) {
    CONFIG_WATCH.with(|w| {
        if let Some(watch) = &*w.borrow() {
            watch.rearm();
        }
    });
    unsafe { SetTimer(Some(hwnd), CONFIG_TIMER, SETTLE_MS, None) };
}

/// The settle timer fired: read config.toml again and apply it if it changed.
pub(super) fn reload_config(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), CONFIG_TIMER);
    }
    // Mid-drag, with a menu or the name box open, or the dock busy (re-entered): later.
    let busy = DOCK.with(|d| d.try_borrow_mut().is_err());
    if DRAGGING.get() || MENU_OPEN.get() || busy {
        unsafe { SetTimer(Some(hwnd), CONFIG_TIMER, SETTLE_MS, None) };
        return;
    }
    match config::reload() {
        config::Reload::Unchanged => {
            if cfg!(debug_assertions) {
                eprintln!(
                    "{} config: folder changed, config.toml as we know it",
                    log_time()
                );
            }
        }
        config::Reload::Broken(problem) => {
            eprintln!("config: {}", problem.text);
            trayicon::notify(hwnd, &problem.title, &problem.text);
        }
        config::Reload::Changed(config, problem) => {
            let change = DOCK.with(|d| {
                let mut dock = d.borrow_mut(); // checked above: not borrowed
                apply_settings(&mut dock, config.dock);
                dock.replace_sections(config.sections)
            });
            if cfg!(debug_assertions) {
                eprintln!("{} config: reloaded ({change:?})", log_time());
            }
            watch_locations(); // the Maximized look may have been set or cleared
            update_scene();
            tick_widgets(hwnd); // widgets added, or none left
            preview::refresh();
            request_frame();
            if let Some(problem) = problem {
                trayicon::notify(hwnd, &problem.title, &problem.text);
            }
        }
    }
}

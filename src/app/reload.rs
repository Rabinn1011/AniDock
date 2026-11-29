//! Live config reload (4.5): config.toml was saved → the dock takes the new sections and
//! settings, animating to them. How the change is noticed: config/reload.rs. The same goes
//! for theme files (6.1): any change in the config folder re-reads the theme in use.

use super::*;
use crate::theme;

thread_local! {
    /// The theme config.toml names (6.1).
    static THEME_NAME: RefCell<String> = RefCell::new("default".into());
    /// The last theme problem we told the user about: not again on every folder change.
    static THEME_PROBLEM: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Editors may save in several steps (truncate + write, or write a temporary file and
/// rename it): read the file once it's been quiet this long (ms). Each change restarts it.
const SETTLE_MS: u32 = 300;

/// The `[dock]` settings: magnification, looks, hover trail, theme name. At startup and on
/// reload. (The theme itself is applied by `refresh_theme`, once the dock isn't borrowed.)
pub(super) fn apply_settings(dock: &mut Dock, settings: config::DockSettings) {
    dock.set_magnification(settings.magnification);
    look::choose(settings.look);
    look::set_overrides(settings.look_when);
    TRAIL_SETTING.store(settings.hover_trail, Ordering::SeqCst);
    let trail = trail_on();
    dock.set_trail(trail);
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_trail(trail)).ok());
    THEME_NAME.with(|n| *n.borrow_mut() = settings.theme);
}

/// The dust trail plays: the user wants it, Windows' "Animation effects" are on, and the
/// theme's effect preset isn't "none".
pub(super) fn trail_on() -> bool {
    TRAIL_SETTING.load(Ordering::SeqCst)
        && animations_enabled()
        && theme::preset() != theme::Preset::None
}

/// The theme in use, by name (for the menu's checkmark).
pub(super) fn theme_name() -> String {
    THEME_NAME.with(|n| n.borrow().clone())
}

/// Switch to the theme called `name` (menu pick) and remember it.
pub(super) fn use_theme(name: &str) {
    THEME_NAME.with(|n| *n.borrow_mut() = name.to_owned());
    refresh_theme();
}

/// Read the theme in use again (startup, config or theme file saved, menu pick) and apply it
/// if it's any different. A theme that can't be read: the default meanwhile, and the user
/// hears why (once per problem).
pub(super) fn refresh_theme() {
    let mut name = THEME_NAME.with(|n| n.borrow().clone());
    let theme = match theme::load(&name) {
        Ok(theme) => {
            THEME_PROBLEM.with(|p| p.borrow_mut().take());
            theme
        }
        Err(problem) => {
            let new = THEME_PROBLEM.with(|p| {
                p.borrow_mut().replace(problem.text.clone()).as_ref() != Some(&problem.text)
            });
            if new {
                eprintln!("theme: {}", problem.text);
                let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
                trayicon::notify(main, &problem.title, &problem.text);
            }
            name = format!("default (instead of {name})");
            theme::default_theme()
        }
    };
    if !theme::set(theme) {
        return;
    }
    if cfg!(debug_assertions) {
        eprintln!("{} theme: now {name}", log_time());
    }
    // Fonts are re-made with the theme's; cached drawings notice the new stamp by themselves.
    let trail = trail_on(); // the effect preset may have changed
    DOCK.with(|d| {
        d.try_borrow_mut()
            .map(|mut d| {
                d.theme_changed();
                d.set_trail(trail);
            })
            .ok()
    });
    STATUS.with(|s| {
        s.try_borrow_mut()
            .map(|mut s| {
                s.theme_changed();
                s.set_trail(trail);
            })
            .ok()
    });
    request_frame();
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
    // A theme file may have changed (or the config named another theme).
    refresh_theme();
}

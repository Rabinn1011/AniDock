//! Live config reload (4.5): config.toml was saved → the dock takes the new sections and
//! settings, animating to them. How the change is noticed: config/reload.rs. The same goes
//! for theme files (6.1): any change in the config folder re-reads the theme in use.

use super::*;
use crate::anim::fx;
use crate::theme::{self, Preset};

thread_local! {
    /// The effect level picked in the Kiradock menu (6.3); `None` = the theme's preset.
    static EFFECTS_SETTING: Cell<Option<Preset>> = const { Cell::new(None) };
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
    EFFECTS_SETTING.set(settings.effects);
    let trail = update_effect_level();
    dock.set_trail(trail);
    fx_level_changed();
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_trail(trail)).ok());
    THEME_NAME.with(|n| *n.borrow_mut() = settings.theme);
    want_sizes(settings.reserve_size, settings.overlay_size);
    want_taskbar(settings.taskbar);
    want_keep_up(settings.keep_up);
    want_mode(settings.mode); // (all three applied from the message loop)
    want_top_bar(settings.top_bar); // (this one too, 8.0a)
    want_top_bar_fx(settings.top_bar_trail, settings.top_bar_effects);
    want_top_bar_look(settings.top_bar_look);
    want_top_bar_clock(settings.top_bar_clock);
}

/// The effect level (anim/fx): the user's pick in the Kiradock menu, else the theme's preset —
/// and none at all while Windows' "Animation effects" are off (the user asked for less motion).
fn effect_level() -> Preset {
    if !animations_enabled() {
        return Preset::None;
    }
    EFFECTS_SETTING.get().unwrap_or_else(theme::preset)
}

/// Re-work out the effect level (settings, theme or Windows' animation switch changed) and hand
/// it to the effects. Returns whether the dust trail plays: the user wants it and the level
/// allows it. The caller passes that on to the dock and the island.
pub(super) fn update_effect_level() -> bool {
    let level = effect_level();
    if cfg!(debug_assertions) && level != fx::level() {
        eprintln!("{} effects: now {level:?}", log_time());
    }
    fx::set_level(level);
    TRAIL_SETTING.load(Ordering::SeqCst) && fx::allows(Preset::Subtle)
}

/// The effect level picked in the menu (`None` = the theme's).
pub(super) fn effects_setting() -> Option<Preset> {
    EFFECTS_SETTING.get()
}

/// Menu pick: use `level` (`None` = the theme's) from now on, and save it.
pub(super) fn use_effects(level: Option<Preset>) {
    EFFECTS_SETTING.set(level);
    config::save_effects(level);
    apply_effect_level();
}

/// `update_effect_level`, then tell the dock and the island (when they aren't busy).
pub(super) fn apply_effect_level() {
    let trail = update_effect_level();
    DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.set_trail(trail)).ok());
    fx_level_changed();
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_trail(trail)).ok());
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
    DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.theme_changed()).ok());
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.theme_changed()).ok());
    apply_effect_level(); // the theme's effect preset may be another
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
            want_top_bar_widgets(config.top_bar.widgets()); // (8.0c)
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

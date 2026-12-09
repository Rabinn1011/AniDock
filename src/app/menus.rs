//! Menus: an icon's right-click menu (with its jump list), the app menu (settings),
//! the tray icon's menu, and what their commands do.

use super::*;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

// Right-click menu commands (any non-zero numbers; the menu returns the one picked).
pub(super) const CMD_LAUNCH: u32 = 1;
pub(super) const CMD_PIN: u32 = 2;
pub(super) const CMD_UNPIN: u32 = 3;
pub(super) const CMD_CLOSE: u32 = 4;
// 5..=10 and 400.. are the section entries (sections.rs).
/// "Show graph" on a CPU / RAM widget (5.3).
pub(super) const CMD_GRAPH: u32 = 11;
/// + i = drive i of `widgets::disk::available_drives()` on a disk widget (5.5).
pub(super) const CMD_DRIVE: u32 = 500;
/// "Remove widget" on a widget (user, after 8.4: dragging it off the dock was the only way,
/// and nothing tells you that).
pub(super) const CMD_REMOVE_WIDGET: u32 = 13;
/// "Task Manager", as on the Windows taskbar's menu (user, after 8.4): the dock's and the top
/// bar's menus.
pub(super) const CMD_TASK_MANAGER: u32 = 109;
pub(super) const CMD_EXIT: u32 = 100;
pub(super) const CMD_BOOT: u32 = 101;
/// Theme → Open themes folder (6.1).
pub(super) const CMD_THEMES_FOLDER: u32 = 102;
/// Settings… → the settings window (7.1).
pub(super) const CMD_SETTINGS: u32 = 103;
/// Tips & tricks… → the settings window on its Tips page (8.9). (110–115 are the top bar looks.)
pub(super) const CMD_TIPS: u32 = 117;
/// Dock mode → mode i of `DockMode::ALL` (7.1b).
pub(super) const CMD_MODE: u32 = 800;
/// Top bar → Show top bar / Hover trail / Click effects (8.0a).
pub(super) const CMD_TOP_BAR: u32 = 104;
pub(super) const CMD_TOP_TRAIL: u32 = 105;
pub(super) const CMD_TOP_FX: u32 = 106;
pub(super) const CMD_TOP_CLOCK: u32 = 107;
/// Dock mode → Keep dock up (user, after 8.2).
pub(super) const CMD_KEEP_UP: u32 = 108;
/// Appearance → Top bar → Same as the dock (+ 0), or look i of `Look::ALL` (+ 1 + i).
pub(super) const CMD_TOP_LOOK: u32 = 110;
/// Theme → theme number i of `theme::names()` (6.1).
pub(super) const CMD_THEME: u32 = 600;
/// At most this many themes in the menu.
const MAX_THEMES: usize = 99;
/// Effects → the theme's choice (+ 0), or level i of `Preset::ALL` (+ 1 + i) (6.3).
pub(super) const CMD_EFFECTS: u32 = 700;
/// Jump-list entry number i (3.9) is CMD_JUMP + i.
pub(super) const CMD_JUMP: u32 = 1000;
/// Appearance → Desktop → look number i is CMD_LOOK + i.
pub(super) const CMD_LOOK: u32 = 200;
/// Appearance → state s (in `State::MENU` order) → CMD_STATE_LOOK + 10·s, + 0 = Don't change,
/// + 1 + i = look i of `Look::ALL`.
pub(super) const CMD_STATE_LOOK: u32 = 300;

/// The app menu (like TranslucentTB's tray menu: the dock's own settings; just Exit
/// for now — "Open at boot", looks per state etc. join it in Phase 3). Opened from our tray
/// icon, the bar's empty ends, and as a submenu of every icon's menu.
pub(super) fn app_menu() -> windows::core::Result<menu::Menu> {
    app_menu_with(|_| Ok(()))
}

/// The app menu with entries of the caller's first (`first` adds them; the top bar's
/// widget entries, 8.0c).
pub(super) fn app_menu_with(
    first: impl FnOnce(&mut menu::Menu) -> windows::core::Result<()>,
) -> windows::core::Result<menu::Menu> {
    let mut m = menu::Menu::new()?;
    first(&mut m)?;
    m.item(CMD_SETTINGS, "Settings…");
    m.item(CMD_TIPS, "Tips && tricks…"); // `&&` = a plain "&" in menu text
    m.separator();
    // Appearance: the desktop's look is the base; every state can have its own (3.7b).
    let mut appearance = menu::Menu::new()?;
    let desktop = menu::Menu::new()?;
    for (i, look) in look::Look::ALL.into_iter().enumerate() {
        desktop.check_item(CMD_LOOK + i as u32, look.label(), look == look::chosen());
    }
    appearance.submenu("Desktop", desktop);
    appearance.separator();
    let overrides = look::overrides();
    for (s, state) in look::State::MENU.into_iter().enumerate() {
        let base = CMD_STATE_LOOK + 10 * s as u32;
        let picked = overrides.get(state);
        let sub = menu::Menu::new()?;
        sub.check_item(base, "Don't change", picked.is_none());
        sub.separator();
        for &look in state.looks() {
            let i = look::Look::ALL.iter().position(|&l| l == look).unwrap_or(0);
            sub.check_item(base + 1 + i as u32, look.label(), picked == Some(look));
        }
        appearance.submenu(state.label(), sub);
    }
    // The top bar's own look (8.0a, user: just the looks, no states).
    appearance.separator();
    let top = menu::Menu::new()?;
    let own = top_bar_look();
    top.check_item(CMD_TOP_LOOK, "Same as the dock", own.is_none());
    top.separator();
    for (i, look) in look::Look::ALL.into_iter().enumerate() {
        top.check_item(CMD_TOP_LOOK + 1 + i as u32, look.label(), own == Some(look));
    }
    appearance.submenu("Top bar", top);
    m.submenu("Appearance", appearance);
    // Themes (6.1): the built-in ones, then the files in the themes folder.
    let themes = menu::Menu::new()?;
    let current = theme_name();
    for (i, name) in crate::theme::names().iter().take(MAX_THEMES).enumerate() {
        themes.check_item(CMD_THEME + i as u32, &theme_label(name), *name == current);
    }
    themes.separator();
    themes.item(CMD_THEMES_FOLDER, "Open themes folder");
    m.submenu("Theme", themes);
    // Effect level (6.3): the theme's preset, or the user's pick over it.
    let effects = menu::Menu::new()?;
    let picked = effects_setting();
    let theirs = crate::theme::preset().label();
    effects.check_item(
        CMD_EFFECTS,
        &format!("Theme's choice ({theirs})"),
        picked.is_none(),
    );
    effects.separator();
    for (i, level) in crate::theme::Preset::ALL.into_iter().enumerate() {
        effects.check_item(
            CMD_EFFECTS + 1 + i as u32,
            level.label(),
            picked == Some(level),
        );
    }
    m.submenu("Effects", effects);
    // Dock mode (7.1b): keep the edge, or float over windows and slide away.
    let modes = menu::Menu::new()?;
    for (i, each) in config::DockMode::ALL.into_iter().enumerate() {
        modes.check_item(CMD_MODE + i as u32, each.label(), each == mode());
    }
    modes.separator();
    // Counts in Dodge windows / Auto-hide only; kept as is while reserving.
    modes.check_item(CMD_KEEP_UP, "Keep dock up", keep_up_wanted());
    m.submenu("Dock mode", modes);
    // Top bar (8.0a): on / off, and its own effect switches.
    let top = menu::Menu::new()?;
    let (trail, effects) = top_bar_fx();
    top.check_item(CMD_TOP_BAR, "Show top bar", top_bar_wanted());
    top.separator();
    let centred = top_bar_clock() == config::ClockPlace::Center;
    top.check_item(CMD_TOP_CLOCK, "Clock in the center", centred);
    top.separator();
    top.check_item(CMD_TOP_TRAIL, "Hover trail", trail);
    top.check_item(CMD_TOP_FX, "Click effects", effects);
    m.submenu("Top bar", top);
    m.check_item(CMD_BOOT, "Open at boot", autostart::enabled());
    m.separator();
    m.item(CMD_EXIT, "Exit");
    Ok(m)
}

/// A theme's name in the menu: built-in ones capitalised ("Default"), files as named.
fn theme_label(name: &str) -> String {
    match name {
        "default" => "Default".into(),
        "anime-night" => "Anime Night".into(),
        "anime-paper" => "Anime Paper".into(),
        _ => name.to_owned(),
    }
}

/// Settings picked in the app menu (wherever it was opened from). Exit is handled by the
/// callers (they must stop touching the dock afterwards).
pub(super) fn app_command(picked: Option<u32>) {
    match picked {
        Some(CMD_SETTINGS) => open_settings(""),
        Some(CMD_TIPS) => open_settings("--page tips"),
        // Through the shell: Task Manager runs as administrator, which a plain process start
        // can't do (the shell asks Windows to elevate it, without a prompt for an admin).
        Some(CMD_TASK_MANAGER) => winops::launch("taskmgr.exe", ""),
        Some(cmd) if (CMD_MODE..CMD_MODE + config::DockMode::ALL.len() as u32).contains(&cmd) => {
            let picked = config::DockMode::ALL[(cmd - CMD_MODE) as usize];
            want_mode(picked);
            config::save_mode(picked);
        }
        Some(CMD_KEEP_UP) => toggle_keep_up(),
        Some(CMD_TOP_BAR) => {
            let on = !top_bar_wanted();
            want_top_bar(on);
            config::save_top_bar(on);
        }
        Some(cmd)
            if (CMD_TOP_LOOK..=CMD_TOP_LOOK + look::Look::ALL.len() as u32).contains(&cmd) =>
        {
            let own = (cmd - CMD_TOP_LOOK)
                .checked_sub(1) // 0 = the same as the dock
                .map(|i| look::Look::ALL[i as usize]);
            want_top_bar_look(own);
            config::save_top_bar_look(own);
        }
        Some(CMD_TOP_CLOCK) => {
            let place = match top_bar_clock() {
                config::ClockPlace::Right => config::ClockPlace::Center,
                config::ClockPlace::Center => config::ClockPlace::Right,
            };
            want_top_bar_clock(place);
            config::save_top_bar_clock(place);
        }
        Some(cmd @ (CMD_TOP_TRAIL | CMD_TOP_FX)) => {
            let (mut trail, mut effects) = top_bar_fx();
            if cmd == CMD_TOP_TRAIL {
                trail = !trail;
            } else {
                effects = !effects;
            }
            want_top_bar_fx(trail, effects);
            config::save_top_bar_fx(trail, effects);
        }
        Some(CMD_BOOT) => autostart::set(!autostart::enabled()),
        Some(CMD_THEMES_FOLDER) => {
            crate::theme::write_example(); // (back, if it was deleted)
            if let Some(dir) = crate::theme::themes_dir() {
                winops::launch(&dir.to_string_lossy(), "");
            }
        }
        Some(cmd) if (CMD_THEME..CMD_THEME + MAX_THEMES as u32).contains(&cmd) => {
            let names = crate::theme::names();
            if let Some(name) = names.get((cmd - CMD_THEME) as usize) {
                use_theme(name);
                config::save_theme(name);
            }
        }
        Some(cmd)
            if (CMD_EFFECTS..=CMD_EFFECTS + crate::theme::Preset::ALL.len() as u32)
                .contains(&cmd) =>
        {
            let level = (cmd - CMD_EFFECTS)
                .checked_sub(1) // 0 = the theme's choice
                .map(|i| crate::theme::Preset::ALL[i as usize]);
            use_effects(level);
        }
        Some(cmd) if (CMD_LOOK..CMD_LOOK + look::Look::ALL.len() as u32).contains(&cmd) => {
            let chosen = look::Look::ALL[(cmd - CMD_LOOK) as usize];
            look::choose(chosen);
            config::save_look(chosen);
            request_frame();
            want_backdrop(); // Mica is judged by the wallpaper, the others by the screen
        }
        Some(cmd)
            if (CMD_STATE_LOOK..CMD_STATE_LOOK + 10 * look::State::MENU.len() as u32)
                .contains(&cmd) =>
        {
            let state = look::State::MENU[((cmd - CMD_STATE_LOOK) / 10) as usize];
            let pick = (cmd - CMD_STATE_LOOK) % 10;
            let look = pick
                .checked_sub(1) // 0 = Don't change
                .and_then(|i| look::Look::ALL.get(i as usize).copied());
            look::choose_for(state, look);
            config::save_overrides(look::overrides());
            watch_locations();
            request_frame();
            want_backdrop();
        }
        _ => {}
    }
}

/// The settings window (7.1): its own program next to ours, which runs only while it's open (the
/// browser engine it uses never loads into the dock). If it's already open it comes to the front.
/// `args`: e.g. `--page sections` to open that page first.
pub(super) fn open_settings(args: &str) {
    if let Some(exe) = settings_exe() {
        winops::launch(&exe.to_string_lossy(), args);
    }
}

/// The settings program next to ours, if it's there.
fn settings_exe() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe()
        .ok()?
        .with_file_name(format!("{}.exe", crate::brand::SETTINGS_EXE));
    if !exe.exists() {
        eprintln!("settings: {} is missing", exe.display());
        return None;
    }
    Some(exe)
}

/// The app was opened again while the dock runs: open Settings, from this second copy, which
/// then quits. Started directly rather than with `open_settings` (whose helper thread would die
/// with us). We were just started by the user, so we may let Settings come to the front.
pub(super) fn open_settings_and_quit() {
    if let Some(exe) = settings_exe() {
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        if let Err(e) = std::process::Command::new(&exe).spawn() {
            eprintln!("settings: couldn't start {} ({e})", exe.display());
        }
    }
}

/// The menu for one tile: an app's jump list (3.9), launch, pin/unpin, close; for every tile
/// the section entries (add widget, new section, its section's submenu: sections.rs); then
/// the app submenu.
pub(super) fn icon_menu(
    facts: &dock::MenuFacts,
    jump: Option<&jumplist::JumpList>,
) -> windows::core::Result<menu::Menu> {
    let mut m = menu::Menu::new()?;
    if let Some(jump) = jump.filter(|j| !j.sections.is_empty()) {
        let mut id = CMD_JUMP;
        for (n, section) in jump.sections.iter().enumerate() {
            if n > 0 {
                m.separator();
            }
            m.heading(&section.name);
            for entry in &section.entries {
                m.icon_item(id, &entry.title, entry.icon.as_ref());
                id += 1;
            }
        }
        m.separator();
    }
    let running = !facts.windows.is_empty();
    if facts.app {
        if facts.can_launch {
            m.item(CMD_LAUNCH, if running { "New window" } else { "Open" });
        }
        if facts.pinned {
            m.item(CMD_UNPIN, "Unpin from dock");
        } else {
            m.item(CMD_PIN, "Pin to dock");
        }
        if running {
            m.separator();
            let close = if facts.windows.len() == 1 {
                "Close window"
            } else {
                "Close all windows"
            };
            m.item(CMD_CLOSE, close);
        }
        m.separator();
    }
    if facts.widget {
        m.item(CMD_REMOVE_WIDGET, "Remove widget");
        m.separator();
    }
    if let Some(on) = facts.graph {
        m.check_item(CMD_GRAPH, "Show graph", on);
        m.separator();
    }
    if let Some(current) = &facts.drive {
        let drives = menu::Menu::new()?;
        for (i, letter) in widgets::disk::available_drives().into_iter().enumerate() {
            let letter = letter.to_string();
            drives.check_item(
                CMD_DRIVE + i as u32,
                &format!("{letter}:"),
                letter == *current,
            );
        }
        m.submenu("Drive", drives);
        m.separator();
    }
    section_entries(&mut m, facts)?;
    m.separator();
    task_manager_entry(&m);
    m.submenu(crate::brand::NAME, app_menu()?);
    Ok(m)
}

/// The "Task Manager" entry, then a separator (the dock's and the top bar's menus; not the
/// tray icon's, which is only about the dock).
pub(super) fn task_manager_entry(m: &menu::Menu) {
    m.item(CMD_TASK_MANAGER, "Task Manager");
    m.separator();
}

/// Right-click on the dock: show the menu, then do what was picked.
pub(super) fn show_menu(hwnd: HWND, lparam: LPARAM) {
    // Fresh facts (window count, running or not), as for clicks.
    resync();
    let facts =
        icon_at(hwnd, lparam).and_then(|i| DOCK.with(|d| d.try_borrow().ok()?.menu_facts(i)));
    // Its jump list (3.9), read now (a few ms; nothing kept afterwards). Apps without an
    // AppUserModelID (keyed by exe path) have none we can find.
    let jump = facts
        .as_ref()
        .filter(|f| f.app && !tracker::is_path_id(&f.app_id))
        .map(|f| {
            let started = Instant::now();
            let dpi = screen_dpi(hwnd);
            let jump = jumplist::load(&f.app_id, menu::icon_size(dpi));
            if cfg!(debug_assertions) {
                let n = jump.entries().count();
                eprintln!("jump list: {n} entries in {:?}", started.elapsed());
            }
            jump
        });
    let built = match &facts {
        Some(facts) => icon_menu(facts, jump.as_ref()),
        // The dock's empty ends, like the Windows taskbar's empty space: Task Manager first.
        None => app_menu_with(|m| {
            task_manager_entry(m);
            Ok(())
        }),
    };
    let Ok(menu) = built else {
        return;
    };
    // Above the icon, centred on it; on the empty ends, above the mouse.
    let (ox, oy, ..) = LAST_PLACEMENT.get();
    let scale = dock_scale(hwnd);
    let at = match &facts {
        Some(f) => POINT {
            x: ox + (f.anchor.0 * scale).round() as i32,
            y: oy + ((f.anchor.1 - 4.0) * scale).round() as i32,
        },
        None => {
            let (x, y) = mouse_px(lparam);
            POINT {
                x: ox + x,
                y: oy + y,
            }
        }
    };
    // The menu takes focus from your app (Windows needs that to close it properly); we give
    // it back afterwards.
    let previous = unsafe { GetForegroundWindow() };
    MENU_OPEN.set(true);
    settle_for_menu(hwnd);
    let picked = menu.show(hwnd, at);
    menu_closed(hwnd);
    drop(menu);
    if cfg!(debug_assertions) {
        eprintln!("{} menu: picked {picked:?}", log_time());
    }
    // Closed by clicking the same icon again? A click outside a menu closes it *and* still
    // reaches the window under the mouse — here that click would minimize the app (user,
    // 3.9). On the Windows taskbar it only closes the jump list, so: ignore that one press.
    if picked.is_none()
        && let Some(f) = &facts
        && unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0
    {
        let mut pos = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pos) };
        let x = (pos.x - ox) as f32 / scale;
        let same = DOCK.with(|d| {
            let d = d.try_borrow().ok()?;
            Some(d.hit_test(x)? == d.index_of(&f.app_id)?)
        });
        if same == Some(true) && mouse_over(hwnd) {
            SWALLOW_PRESS.set(Some(Instant::now()));
        }
    }
    app_command(picked);
    if picked == Some(CMD_EXIT) {
        unsafe {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
        }
        return;
    }
    // New section / rename: type the name now, while we still have the focus (4.4c).
    let name = facts.as_ref().and_then(|f| ask_name(hwnd, picked, f, at));
    // Give the focus back — unless that window is about to close: then to the next app
    // (otherwise Windows hands it to the dock once it's gone).
    let closing: &[HWND] = match (&facts, picked) {
        (Some(f), Some(CMD_CLOSE)) => &f.windows,
        _ => &[],
    };
    give_focus_back(hwnd, previous, closing);
    MENU_OPEN.set(false);
    backdrop_if_due(); // the menu may have hidden what's behind the bar (6.2b)
    // A jump-list entry: open it (no dock icon needed for that).
    if let Some(entry) = picked
        .and_then(|cmd| cmd.checked_sub(CMD_JUMP))
        .and_then(|i| jump.as_ref()?.entries().nth(i as usize))
    {
        winops::launch_in(&entry.target, &entry.args, &entry.dir);
    }
    // The menu ran its own message loop: the icon list may have changed. Find it again.
    let index = facts
        .as_ref()
        .and_then(|f| DOCK.with(|d| d.try_borrow().ok()?.index_of(&f.app_id)));
    if let (Some(cmd), Some(i)) = (picked, index) {
        match cmd {
            CMD_LAUNCH => {
                // Same as Shift+click: a new instance, with the launch bounce.
                let action = DOCK.with(|d| d.try_borrow().ok()?.click(i, true));
                if let Some(action) = action {
                    DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.launching(i)).ok());
                    winops::perform(action);
                }
            }
            CMD_PIN | CMD_UNPIN => {
                let pins = DOCK.with(|d| {
                    let mut dock = d.try_borrow_mut().ok()?;
                    if cmd == CMD_PIN {
                        dock.pin(i)
                    } else {
                        dock.unpin(i)
                    }
                });
                if let Some(pins) = pins {
                    config::save_sections(&pins);
                }
            }
            CMD_CLOSE => {
                // The windows as they were when the menu opened (what the item promised).
                if let Some(f) = &facts {
                    f.windows.iter().copied().for_each(winops::close);
                }
            }
            CMD_REMOVE_WIDGET => {
                let sections = DOCK.with(|d| d.try_borrow_mut().ok()?.remove_widget(i));
                if let Some(sections) = sections {
                    config::save_sections(&sections);
                }
            }
            CMD_GRAPH => {
                let sections = DOCK.with(|d| d.try_borrow_mut().ok()?.toggle_graph(i));
                if let Some(sections) = sections {
                    config::save_sections(&sections);
                }
            }
            cmd if (CMD_DRIVE..CMD_DRIVE + 26).contains(&cmd) => {
                // The same list the menu showed (drives rarely come and go mid-menu).
                let drives = widgets::disk::available_drives();
                if let Some(letter) = drives.get((cmd - CMD_DRIVE) as usize) {
                    let letter = letter.to_string();
                    let sections = DOCK.with(|d| d.try_borrow_mut().ok()?.set_drive(i, &letter));
                    if let Some(sections) = sections {
                        config::save_sections(&sections);
                        tick_widgets(hwnd); // read the new drive now
                    }
                }
            }
            cmd => {
                section_command(hwnd, cmd, i, name.as_deref());
            }
        }
    }
    resync();
    if !mouse_over(hwnd) {
        set_pointer(None);
    }
    request_frame();
}

/// A menu is about to open. While it's open, Windows runs the menu's own message loop, not
/// ours, so our frame loop stops and any animation would freeze mid-way — the dock stayed
/// magnified with dust hanging under it (user, 3.9). So: let go of the hover (icons shrink
/// back, as when the mouse leaves; the Windows taskbar also settles while its jump list is
/// open), and draw frames from a timer — timers still arrive inside the menu's loop — until
/// everything is at rest. Then the timer stops itself.
pub(super) fn settle_for_menu(hwnd: HWND) {
    set_pointer(None);
    let changed = STATUS.with(|s| {
        s.try_borrow_mut()
            .is_ok_and(|mut s| s.set_hover(None) | s.set_pointer(None))
    });
    if changed {
        request_status_frame();
    }
    // About once per screen refresh; Present waits for the refresh anyway.
    unsafe { SetTimer(Some(hwnd), MENU_FRAME_TIMER, 15, None) };
}

/// The menu closed: our own loop draws again.
pub(super) fn menu_closed(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), MENU_FRAME_TIMER);
    }
}

/// Our tray icon was clicked: the app menu, opening upwards from the icon.
pub(super) fn show_tray_menu(hwnd: HWND, at: POINT) {
    let Ok(menu) = app_menu() else {
        return;
    };
    run_app_menu(hwnd, at, None, menu, |_| false);
}

/// Show the app menu (maybe with the caller's own entries) at `at` and do what's picked:
/// `ours` gets the pick first and says whether it was one of its entries. With `below`, it
/// opens downwards and stays off that rect (the top bar's strip); else upwards.
pub(super) fn run_app_menu(
    hwnd: HWND,
    at: POINT,
    below: Option<RECT>,
    menu: menu::Menu,
    ours: impl FnOnce(u32) -> bool,
) {
    // Windows lets the owner of a clicked tray icon take the focus, which the menu needs.
    let previous = unsafe { GetForegroundWindow() };
    MENU_OPEN.set(true);
    settle_for_menu(hwnd);
    let picked = match below {
        Some(strip) => menu.show_below(hwnd, at, strip),
        None => menu.show(hwnd, at),
    };
    menu_closed(hwnd);
    drop(menu);
    if cfg!(debug_assertions) {
        eprintln!("{} tray menu: picked {picked:?}", log_time());
    }
    if !picked.is_some_and(ours) {
        app_command(picked);
    }
    if picked == Some(CMD_EXIT) {
        unsafe {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
        }
        return;
    }
    give_focus_back(hwnd, previous, &[]);
    MENU_OPEN.set(false);
    backdrop_if_due(); // the menu may have hidden what's behind the bar (6.2b)
}

/// A menu closed: hand the focus back to the window that had it (`previous`) — unless that's
/// gone or about to go (`closing`), or was the dock / hidden taskbar / hidden-icons flyout
/// (which closes when our menu takes the focus): then to the top app window. Otherwise
/// Windows leaves the focus on the dock, or somewhere invisible.
pub(super) fn give_focus_back(hwnd: HWND, previous: HWND, closing: &[HWND]) {
    let usable = !previous.is_invalid()
        && previous != hwnd
        && !closing.contains(&previous)
        && unsafe { IsWindowVisible(previous) }.as_bool()
        && !is_taskbar(previous)
        && !tray::is_flyout(previous);
    if usable {
        unsafe {
            let _ = SetForegroundWindow(previous);
        }
    } else {
        winops::hand_focus_away(closing);
    }
}

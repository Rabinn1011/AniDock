//! The window procedure: every message Windows sends the dock window lands here and is
//! handed to the right part of the app.

use super::*;

pub(super) extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            // Explorer restarted: the new taskbar starts visible and has forgotten every
            // appbar, so claim our edge again and re-apply auto-hide / hide.
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
                println!("Explorer restarted; re-applying.");
                taskbar::apply();
                appbar::register(hwnd);
                trayicon::add(hwnd); // the new Explorer has an empty tray
                relayout(hwnd, screen_dpi(hwnd));
                reclaim_top_bar(); // the top bar's edge too (8.0a)
                LRESULT(0)
            }
            // The top bar setting changed (8.0a): make / remove / re-place it.
            TOP_MSG => {
                sync_top_bar();
                LRESULT(0)
            }
            // The shell says something changed on our edge (e.g. the taskbar moved/resized).
            appbar::CALLBACK_MSG => {
                match wparam.0 as u32 {
                    ABN_POSCHANGED => {
                        relayout(hwnd, screen_dpi(hwnd));
                    }
                    // A fullscreen app opened or closed (lparam = which). Only a nudge: we
                    // check for ourselves (see fullscreen.rs).
                    ABN_FULLSCREENAPP => {
                        if cfg!(debug_assertions) {
                            eprintln!("{} ABN_FULLSCREENAPP {}", log_time(), lparam.0);
                        }
                        check_fullscreen(hwnd);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            // A system setting changed — maybe "Animation effects" (Settings → Accessibility →
            // Visual effects). Cheap to re-check whatever it was.
            WM_SETTINGCHANGE => {
                if cfg!(debug_assertions) {
                    // Which announcement it was (the wallpaper fix found Settings' timing so).
                    let name = if lparam.0 != 0 {
                        windows::core::PCWSTR(lparam.0 as *const u16)
                            .to_string()
                            .unwrap_or_default()
                    } else {
                        String::new()
                    };
                    eprintln!("{} settingchange: action {} {name:?}", log_time(), wparam.0);
                }
                menu::follow_dark_mode(); // maybe the app colour mode (light/dark) changed
                look::set_animate(animations_enabled());
                trayicon::refresh(hwnd); // maybe the Windows mode (light/dark) changed
                if look::refresh() {
                    request_frame(); // transparency effects switched: blur on/off
                }
                tick_clock(hwnd); // maybe the time/date format changed
                if wparam.0 == SPI_SETLOGICALDPIOVERRIDE.0 as usize {
                    // The display scale changed (8.2): the dock window may never get
                    // WM_DPICHANGED (see `screen_dpi`), so lay it out at the screen's DPI now.
                    relayout(hwnd, screen_dpi(hwnd));
                }
                crate::shell::behind::forget_wallpaper(); // (Mica's measure reads it afresh)
                want_backdrop(); // maybe the wallpaper changed (6.2b)
                measure_top_ink(); // the top bar judges its wallpaper band again (8.0b)
                // ...and both again a little later: the new wallpaper may not be in place yet.
                WALLPAPER_CHECKS.set(WALLPAPER_RECHECK_MS.len());
                SetTimer(Some(hwnd), WALLPAPER_TIMER, WALLPAPER_RECHECK_MS[0], None);
                apply_effect_level(); // maybe "Animation effects" went off: effects off
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // Screen resolution changed.
            WM_DISPLAYCHANGE => {
                relayout(hwnd, screen_dpi(hwnd));
                LRESULT(0)
            }
            // Scaling changed (Settings → Display → Scale). New DPI = low 16 bits of wparam.
            WM_DPICHANGED => {
                relayout(hwnd, (wparam.0 & 0xFFFF) as u32);
                trayicon::refresh(hwnd);
                LRESULT(0)
            }
            // Appbars are asked to tell the shell when they move or get activated. But
            // SetWindowRgn also sends this (with "no move, no size, no z-order" flags), and
            // during magnification that's every frame — no need to bother Explorer then.
            WM_WINDOWPOSCHANGED => {
                // lparam points at a WINDOWPOS describing the change.
                let flags = (*(lparam.0 as *const WINDOWPOS)).flags;
                let unmoved = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
                if !flags.contains(unmoved) {
                    appbar::notify_moved(hwnd);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_ACTIVATE => {
                appbar::notify_activated(hwnd);
                // We only want the focus while our menu is open. Anything else (e.g. Windows
                // picking us after the focused app closed) → pass it on, once this
                // activation has finished.
                let activated = wparam.0 & 0xFFFF != WA_INACTIVE as usize;
                if activated && !MENU_OPEN.get() {
                    let _ = PostMessageW(Some(hwnd), HAND_FOCUS_MSG, WPARAM(0), LPARAM(0));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // A window was created/destroyed/activated/retitled: re-scan, redraw if changed.
            m if m != 0 && m == SHELL_HOOK.load(Ordering::SeqCst) => {
                // lParam is the window the event is about.
                let window = HWND(lparam.0 as *mut _);
                // "Redraw" may mean a flash stopped — decided against the title from *before*
                // the re-scan below picks up a new one (3.10).
                if wparam.0 == HSHELL_REDRAW as usize {
                    note_redraw(hwnd, window);
                }
                // Busy further up the stack (we were re-entered)? Handle this event again
                // once that's done, rather than panicking on a double borrow.
                if !resync() {
                    let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
                } else if wparam.0 == HSHELL_FLASH {
                    note_flash(window);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TRIM_TIMER => {
                trim_memory(hwnd);
                LRESULT(0)
            }
            // The charger went in a while ago: is the battery really charging now?
            WM_TIMER if wparam.0 == status::battery::RECHECK_TIMER => {
                QUICK.with(|q| {
                    if let Ok(mut q) = q.try_borrow_mut()
                        && let Some(q) = q.as_mut()
                    {
                        q.battery_recheck();
                    }
                });
                refresh_quick();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == FLASH_OFF_TIMER => {
                let _ = KillTimer(Some(hwnd), FLASH_OFF_TIMER);
                match DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.settle_flash_off())) {
                    Ok(true) => {
                        if cfg!(debug_assertions) {
                            eprintln!("{} attention: flash stopped", log_time());
                        }
                        request_frame();
                    }
                    Ok(false) => {}
                    // Busy (re-entered): look again in a moment.
                    Err(_) => {
                        SetTimer(Some(hwnd), FLASH_OFF_TIMER, FLASH_OFF_MS, None);
                    }
                }
                LRESULT(0)
            }
            // `--test-panic`: crash on purpose to test the restore paths (debug builds only;
            // `#[cfg]` removes this match arm from release builds entirely).
            #[cfg(debug_assertions)]
            WM_TIMER if wparam.0 == TEST_PANIC_TIMER => panic!("--test-panic"),
            // The hidden taskbar still has the focus (left there after Win+X → Esc, or the
            // tray flyout closing): typing would go nowhere — pass it to the top app window.
            WM_TIMER if wparam.0 == TASKBAR_FOCUS_TIMER => {
                let _ = KillTimer(Some(hwnd), TASKBAR_FOCUS_TIMER);
                if is_taskbar(GetForegroundWindow()) && !tray::busy() {
                    // Win+X menu (or another taskbar popup) open: it keeps the focus on the
                    // hidden taskbar while it's up — taking it would close the menu (found
                    // 3.4: right-click on the Start button, menu vanished after 600 ms). Look
                    // again later; cheap, and only while the hidden taskbar has the focus.
                    let open = taskbar_popup_open();
                    if open {
                        TASKBAR_POPUP_SEEN.set(true);
                    }
                    // Not showing *yet* counts too: the menu's first opening can take over a
                    // second. Taking the focus before it shows leaves it open without the
                    // focus, and then clicking elsewhere never closes it (found 2026-11-30:
                    // right-click on Start, menu stuck over the dock). Once it has shown and
                    // closed (Esc), hand the focus on at once.
                    let waits = TASKBAR_FOCUS_WAITS.get();
                    let still_coming = !TASKBAR_POPUP_SEEN.get() && waits < TASKBAR_FOCUS_MAX_WAITS;
                    if open || still_coming {
                        if !open {
                            TASKBAR_FOCUS_WAITS.set(waits + 1);
                        }
                        SetTimer(
                            Some(hwnd),
                            TASKBAR_FOCUS_TIMER,
                            TASKBAR_FOCUS_GRACE_MS,
                            None,
                        );
                        return LRESULT(0);
                    }
                    if cfg!(debug_assertions) {
                        eprintln!(
                            "{} hidden taskbar kept the focus: handing it on",
                            log_time()
                        );
                    }
                    winops::hand_focus_away(&[]);
                }
                LRESULT(0)
            }
            // A menu is open (see `settle_for_menu`): draw while something moves.
            WM_TIMER if wparam.0 == MENU_FRAME_TIMER => {
                if NEEDS_FRAME.get() || ANIMATING.get() {
                    render_frame();
                } else {
                    let _ = KillTimer(Some(hwnd), MENU_FRAME_TIMER);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == FULLSCREEN_TIMER => {
                fullscreen_recheck(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == SCENE_TIMER => {
                let _ = KillTimer(Some(hwnd), SCENE_TIMER);
                // A window moved or resized: maybe it now covers the screen (6.0).
                check_fullscreen(hwnd);
                update_scene();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == WALLPAPER_TIMER => {
                let left = WALLPAPER_CHECKS.get().saturating_sub(1);
                WALLPAPER_CHECKS.set(left);
                match WALLPAPER_RECHECK_MS.get(WALLPAPER_RECHECK_MS.len() - left) {
                    Some(&ms) if left > 0 => {
                        SetTimer(Some(hwnd), WALLPAPER_TIMER, ms, None);
                    }
                    _ => {
                        let _ = KillTimer(Some(hwnd), WALLPAPER_TIMER);
                    }
                }
                // The same file can hold a new picture (Windows' own copy of it): read afresh.
                crate::shell::behind::forget_wallpaper();
                want_backdrop();
                measure_top_ink();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == BEHIND_TIMER => {
                measure_backdrop(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == CLOCK_TIMER => {
                tick_clock(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == WIDGET_TIMER => {
                tick_widgets(hwnd);
                LRESULT(0)
            }
            // Dock modes (7.1b): see hiding.rs.
            MODE_MSG => {
                mode_changed(hwnd);
                LRESULT(0)
            }
            // A pin widget was clicked (dock or top bar): flip "Keep dock up".
            widgets::pin::TOGGLE_MSG => {
                toggle_keep_up();
                LRESULT(0)
            }
            WM_HOTKEY if wparam.0 as i32 == HOTKEY_ID => {
                hotkey(hwnd);
                LRESULT(0)
            }
            crate::shell::edge_reveal::MOUSE_MSG => {
                mouse_at_edge(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == REVEAL_TIMER => {
                reveal_check(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == AWAY_TIMER => {
                away_check(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == SLID_TIMER => {
                slid_away(hwnd);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == CONFIG_TIMER => {
                reload_config(hwnd);
                LRESULT(0)
            }
            // The system time was changed, or the PC woke up: the clock is stale.
            WM_TIMECHANGE => {
                tick_clock(hwnd);
                LRESULT(0)
            }
            // Devices were added, removed or changed (e.g. earbuds connected): widgets that
            // show devices re-read in a second — one read for the whole burst (5.14).
            WM_DEVICECHANGE => {
                if wparam.0 == DBT_DEVNODES_CHANGED as usize {
                    let soon = Instant::now() + Duration::from_secs(1);
                    let any = DOCK.with(|d| {
                        d.try_borrow_mut()
                            .is_ok_and(|mut d| d.devices_changed(soon))
                    });
                    let any = bar_widgets_due_by(soon, true) | any; // the top bar's (8.0c)
                    if any {
                        tick_widgets(hwnd); // re-arms the widget timer for `soon`
                    }
                }
                LRESULT(1)
            }
            WM_POWERBROADCAST => {
                match wparam.0 as u32 {
                    PBT_APMRESUMEAUTOMATIC => {
                        tick_clock(hwnd);
                        refresh_quick();
                    }
                    // Battery percentage / plugged in or out (registered in ui/status/quick.rs).
                    // (Energy saver switches blur off: look::refresh.)
                    PBT_POWERSETTINGCHANGE | PBT_APMPOWERSTATUSCHANGE => {
                        if wparam.0 as u32 == PBT_POWERSETTINGCHANGE {
                            power::note_setting(lparam); // energy saver on / off (5.4)
                        }
                        refresh_quick();
                        if look::refresh() {
                            request_frame();
                        }
                    }
                    _ => {}
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // Mouse over the dock: magnify around it (or highlight the icon under it).
            WM_MOUSEMOVE => {
                if !TRACKING_MOUSE.get() {
                    track_mouse_leave(hwnd);
                }
                if DRAGGING.get() {
                    drag_to(hwnd, lparam);
                    return LRESULT(0);
                }
                // Pressed on an icon and moved (button still down): start dragging it.
                if let Some(i) = PRESSED.get()
                    && wparam.0 & MK_LBUTTON != 0
                    && past_drag_threshold(lparam)
                {
                    start_drag(hwnd, i, lparam);
                    return LRESULT(0);
                }
                // Over the status island: highlight it, and the dock isn't hovered. (Not while
                // the status items are in the top bar, 8.0a: then the top bar handles them.)
                let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
                let part = status_part(x, y);
                let island_here = !status_on_top();
                let changed = island_here
                    && STATUS.with(|s| {
                        s.try_borrow_mut().is_ok_and(|mut s| {
                            // `|` (not `||`): do both.
                            s.set_hover(part) | s.set_pointer(Some((x, y)))
                        })
                    });
                if changed {
                    request_frame();
                }
                // On the battery or the speaker: its hover label (5.4, 5.7).
                let label = STATUS.with(|s| {
                    let s = s.try_borrow().ok().filter(|_| island_here)?;
                    if s.on_battery(x, y) {
                        Some(BATTERY_KEY)
                    } else if s.on_speaker(x, y) {
                        Some(SPEAKER_KEY)
                    } else {
                        s.privacy_at(x, y).map(privacy_key)
                    }
                });
                set_pointer_or(part.is_none().then_some(x), label);
                LRESULT(0)
            }
            // Also sent when the region shrinks away from under a still mouse.
            WM_MOUSELEAVE => {
                TRACKING_MOUSE.set(false);
                // Holding the button (pressed or dragging): we have the mouse captured, so it
                // hasn't really "left"; the drop decides what happens.
                if DRAGGING.get() || PRESSED.get().is_some() {
                    return LRESULT(0);
                }
                // Windows also sends this when our window region changes (magnify on/off)
                // with the mouse still on the dock — seen in 2.4 as bursts of false "left"
                // events. If the mouse is in fact still over us, keep tracking instead.
                if mouse_over(hwnd) {
                    track_mouse_leave(hwnd);
                    return LRESULT(0);
                }
                PRESSED.set(None);
                release_squash();
                set_pointer(None);
                backdrop_if_due(); // waited for the pointer to leave (6.2b)
                let changed = !status_on_top()
                    && STATUS.with(|s| {
                        s.try_borrow_mut()
                            .is_ok_and(|mut s| s.set_hover(None) | s.set_pointer(None))
                    });
                if changed {
                    request_frame();
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                preview::hide(); // a click on the dock closes the preview, as on the taskbar
                crate::ui::switcher::close(); // and the app switcher (8.0f)
                // The click that just closed this icon's menu (see `show_menu`): not a click.
                if SWALLOW_PRESS
                    .take()
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
                {
                    return LRESULT(0);
                }
                // What's pressed squashes while the button is held (6.4).
                if let Some(part) = status_part(mouse_x(hwnd, lparam), mouse_y(hwnd, lparam)) {
                    PRESSED_STATUS.set(Some(part));
                    TRAY_WAS_OPEN.set(tray::flyout_open());
                    press_squash(None, Some(part));
                    return LRESULT(0);
                }
                if let Some(keys) = shell_button_at(hwnd, lparam) {
                    PRESSED_SHELL.set(Some(keys));
                    START_WAS_OPEN.set(tracker::start_menu_open());
                    let button = if on_start(hwnd, lparam) {
                        dock::Press::Start
                    } else {
                        dock::Press::Search
                    };
                    press_squash(Some(button), None);
                    return LRESULT(0);
                }
                let at = icon_at(hwnd, lparam);
                PRESSED.set(at);
                if let Some(i) = at {
                    press_squash(Some(dock::Press::Tile(i)), None);
                    PRESS_AT.set(mouse_px(lparam));
                    // Capture the mouse: we keep getting its moves (and the button-up) even
                    // outside our window, which dragging off the dock needs.
                    SetCapture(hwnd);
                }
                LRESULT(0)
            }
            // Someone took the mouse capture away mid-drag (e.g. a window popping up, or
            // Alt+Tab): put the icon back.
            WM_CAPTURECHANGED => {
                if DRAGGING.get() {
                    finish_drag(hwnd, true);
                }
                PRESSED.set(None);
                release_squash();
                LRESULT(0)
            }
            // Act on release, like the Windows taskbar (lets you change your mind by
            // dragging off the icon before letting go).
            WM_LBUTTONUP => {
                release_squash(); // whatever was pressed springs back (6.4)
                if DRAGGING.get() {
                    finish_drag(hwnd, false);
                    return LRESULT(0);
                }
                // The status island, as on the taskbar: the clock opens the notification
                // center + calendar, the Wi-Fi/volume/battery group Quick Settings.
                //
                // Win+N / Win+A, which also close them again on a second click. (Tried in 3.3:
                // their `ms-actioncenter:` links — no toggle, and Quick Settings still showed
                // its keyboard-focus ring on the Wi-Fi tile: Windows draws that whenever it's
                // opened other than from its own taskbar button.)
                if let Some(pressed) = PRESSED_STATUS.take() {
                    let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
                    let at = status_part(x, y);
                    // The speaker opens Quick Settings like Wi-Fi and battery (user, pre-6.6: it
                    // used to mute, from 5.7); scrolling on it still changes the volume.
                    // A privacy icon (mic / camera / location in use): its page in Settings.
                    let sensor = STATUS.with(|s| s.try_borrow().ok()?.privacy_at(x, y));
                    if let Some(sensor) = sensor
                        && pressed == status::Part::Quick
                        && at == Some(pressed)
                        && mouse_over(hwnd)
                    {
                        island_fx(pressed, x);
                        winops::launch(sensor.settings(), "");
                        return LRESULT(0);
                    }
                    if at == Some(pressed) && mouse_over(hwnd) {
                        island_fx(pressed, x);
                        match pressed {
                            status::Part::Tray => {
                                // Keep the flyout above the island (8 px gap).
                                let (_, window_top, ..) = LAST_PLACEMENT.get();
                                let scale = dock_scale(hwnd);
                                let bar_top = window_top + (dock::HEADROOM * scale) as i32;
                                let place = tray::Place::Above(bar_top - (8.0 * scale) as i32);
                                tray::toggle(TRAY_WAS_OPEN.get(), place)
                            }
                            status::Part::Clock => winops::press_keys(&[VK_LWIN, VK_N]),
                            status::Part::Quick => winops::press_keys(&[VK_LWIN, VK_A]),
                        }
                    }
                    return LRESULT(0);
                }
                // Start / Search: open it, or close it if it's open — like the Windows key
                // (Win+S for Search). If our click already closed it, leave it closed.
                if let Some(keys) = PRESSED_SHELL.take() {
                    let still_open = tracker::start_menu_open();
                    if shell_button_at(hwnd, lparam) == Some(keys)
                        && mouse_over(hwnd)
                        && (!START_WAS_OPEN.get() || still_open)
                    {
                        let start = on_start(hwnd, lparam);
                        let spot = DOCK.with(|d| d.try_borrow().ok()?.shell_fx_spot(start));
                        click_fx(spot, &crate::anim::fx::IMPACT);
                        winops::press_keys(keys);
                    }
                    return LRESULT(0);
                }
                let pressed = PRESSED.take();
                if pressed.is_some() {
                    let _ = ReleaseCapture();
                }
                // Decide on fresh facts: re-scan windows and focus first. Focus is otherwise
                // only re-read on shell events; if one was missed, a stale "this app is
                // focused" turned a click into minimizing a window that was already behind
                // another — so the click seemed to do nothing (found in 2.4 with Firefox).
                resync();
                // With the capture, the button-up arrives wherever the mouse is: it only
                // counts as a click on the dock itself, on the icon it went down on.
                let at = icon_at(hwnd, lparam).filter(|_| mouse_over(hwnd));
                if let Some(i) = at
                    && pressed == Some(i)
                {
                    // The click effect (6.3+, anime level only), on any tile: where it plays,
                    // found before anything changes the tiles.
                    let spot = DOCK.with(|d| d.try_borrow().ok()?.fx_spot(i));
                    // A collapsed section's folder (4.3): open the section.
                    let opened = DOCK.with(|d| d.try_borrow_mut().ok()?.expand(i));
                    if let Some(sections) = opened {
                        click_fx(spot, &crate::anim::fx::IMPACT);
                        preview::hide();
                        config::save_sections(&sections);
                        request_frame();
                        return LRESULT(0);
                    }
                    // Shift+click = new instance, as on the Windows taskbar.
                    let shift = wparam.0 & MK_SHIFT != 0;
                    // Decide while borrowing the dock, act after the borrow ends.
                    let x = mouse_x(hwnd, lparam);
                    let action = DOCK.with(|d| d.try_borrow().ok()?.click_at(i, shift, Some(x)));
                    if cfg!(debug_assertions) {
                        eprintln!("{} click icon {i}: {action:?}", log_time());
                    }
                    // Which effect, by what the click does (6.4) — played before acting, as
                    // acting can re-enter wndproc.
                    use crate::anim::fx::{IMPACT, LAUNCH, MINIMIZE};
                    let effect = match &action {
                        Some(winops::Action::Launch { .. }) => &LAUNCH,
                        Some(winops::Action::Minimize(_)) => &MINIMIZE,
                        _ => &IMPACT,
                    };
                    click_fx(spot, effect);
                    // Manga level (6.6): a launch or a minimize gets its sound effect
                    // lettered (switching windows doesn't: too frequent, user).
                    match &action {
                        Some(winops::Action::Launch { .. }) => {
                            click_fx(spot, &crate::anim::fx::WORD_LAUNCH)
                        }
                        Some(winops::Action::Minimize(_)) => {
                            click_fx(spot, &crate::anim::fx::WORD_MINIMIZE)
                        }
                        _ => {}
                    }
                    // The volume widget (A.1): the mixer, by the tile.
                    if matches!(action, Some(winops::Action::Mixer)) {
                        if let Some(key) = DOCK.with(|d| d.try_borrow().ok()?.tile_id(i)) {
                            open_mixer(&key);
                        }
                        return LRESULT(0);
                    }
                    if let Some(action) = action {
                        // Launching: start the icon's bounce first (the launch itself can
                        // re-enter wndproc, see 1.8).
                        if matches!(action, winops::Action::Launch { .. })
                            && DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.launching(i)))
                        {
                            request_frame();
                        }
                        winops::perform(action);
                    } else if DOCK.with(|d| d.try_borrow().is_ok_and(|d| d.is_widget(i))) {
                        // A widget that acted itself (mute, play / pause): the press hid its
                        // label — bring it back, showing the new state.
                        HOVER_APP.with(|h| preview::hover(h.borrow().as_deref()));
                    }
                }
                LRESULT(0)
            }
            // Our tray icon was clicked (left or right): the app menu.
            trayicon::CALLBACK_MSG => {
                if let Some(at) = trayicon::menu_at(wparam, lparam) {
                    show_tray_menu(hwnd, at);
                }
                LRESULT(0)
            }
            // Network / volume changed (posted from Windows' threads, see ui/status/quick.rs).
            quick::QUICK_MSG => {
                refresh_quick();
                LRESULT(0)
            }
            // The scroll wheel (5.7): over the island's speaker, or a dock widget that takes it
            // (volume), it changes the volume. Elsewhere it does nothing.
            WM_MOUSEWHEEL => {
                let notches = wheel_notches(wparam);
                if notches == 0 {
                    return LRESULT(0);
                }
                let (x, y) = wheel_point(hwnd, lparam);
                if status_part(x, y).is_some() {
                    let speaker = STATUS.with(|s| s.try_borrow().is_ok_and(|s| s.on_speaker(x, y)));
                    if speaker {
                        status::quick::step_volume(notches);
                        preview::refresh(); // its label follows: "Volume 46%"
                    }
                    return LRESULT(0);
                }
                let used = DOCK.with(|d| {
                    d.try_borrow_mut().is_ok_and(|mut d| {
                        let i = d.hit_test(x);
                        i.is_some_and(|i| d.scroll(i, notches))
                    })
                });
                if used {
                    request_frame();
                    preview::refresh();
                }
                LRESULT(0)
            }
            // A widget's watcher saw a change on Windows' threads (media, 5.6): update the
            // widgets that listen now (one message for a burst, see widgets::wake).
            widgets::WAKE_MSG => {
                widgets::woken();
                let any = DOCK.with(|d| {
                    d.try_borrow_mut()
                        .is_ok_and(|mut d| d.widgets_woken(Instant::now()))
                });
                let any = bar_widgets_due_by(Instant::now(), false) | any; // the top bar's
                if any {
                    tick_widgets(hwnd);
                }
                LRESULT(0)
            }
            BEHIND_MSG => {
                backdrop_measured(wparam, lparam);
                LRESULT(0)
            }
            SEARCH_TEXT_MSG => {
                let text = crate::shell::search_box::text();
                let changed = DOCK.with(|d| {
                    d.try_borrow_mut()
                        .is_ok_and(|mut d| d.set_search_text(text))
                });
                if changed {
                    request_frame();
                }
                LRESULT(0)
            }
            RESCAN_MSG => {
                RESCAN_PENDING.set(false);
                if !resync() {
                    request_rescan(); // busy (re-entered): try again
                }
                LRESULT(0)
            }
            HAND_FOCUS_MSG => {
                if GetForegroundWindow() == hwnd && !MENU_OPEN.get() {
                    if cfg!(debug_assertions) {
                        eprintln!("{} dock got the focus: handing it on", log_time());
                    }
                    winops::hand_focus_away(&[]);
                }
                LRESULT(0)
            }
            TAKE_OVER_MSG => {
                take_over_taskbar(hwnd);
                LRESULT(0)
            }
            RELAYOUT_LATER_MSG => {
                relayout(hwnd, screen_dpi(hwnd));
                LRESULT(0)
            }
            LAUNCH_FAILED_MSG => {
                DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.launch_failed()).ok());
                request_frame();
                LRESULT(0)
            }
            // Temporary way to quit until we have a menu.
            // Right-click: the icon's menu, or the app menu on the bar's empty ends.
            // On the Start button: Windows' own Win+X menu (Power User menu), as on the taskbar.
            WM_RBUTTONUP => {
                preview::hide();
                crate::ui::switcher::close();
                if on_start(hwnd, lparam) {
                    winops::press_keys(&[VK_LWIN, VK_X]);
                } else if !DRAGGING.get() {
                    show_menu(hwnd, lparam);
                }
                LRESULT(0)
            }
            // Logging off / shutting down: we may not get WM_DESTROY, so restore now.
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    appbar::unregister(hwnd);
                    release_top_bar();
                    trayicon::remove(hwnd);
                    taskbar::restore();
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                appbar::unregister(hwnd); // give the screen edge back first
                release_top_bar(); // and the top bar's (8.0a)
                trayicon::remove(hwnd);
                taskbar::restore(); // then the user's own taskbar setting
                // Then release GPU objects (if busy, they're freed when the thread ends).
                RENDERER.with(|r| r.try_borrow_mut().map(|mut r| r.take()).ok());
                CLEANED_UP.store(true, Ordering::SeqCst);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

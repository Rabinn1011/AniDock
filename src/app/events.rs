//! Watching Windows: window events (opened, closed, focused, moved, flashing), the desktop's
//! state for per-state looks, fullscreen apps, and re-syncing the dock with all of it.

use super::*;

/// Some windows become dock-worthy *without* a shell-hook event: Store apps start cloaked
/// (hidden by the compositor) for ~250 ms and uncloak silently; Firefox's cold start shows a
/// placeholder window before the real one (found in 2.4: Firefox's pill appeared only when
/// some unrelated event happened). So also watch, system-wide, for windows being shown,
/// retitled, cloaked or uncloaked — out-of-context WinEvent hooks, delivered to this thread
/// through the message loop. Not fatal if it fails: shell events still cover most cases.
pub(super) fn watch_window_changes() {
    let events = [
        (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        // Focus moved (3.1: e.g. Start opened/closed — Start isn't an app window, so no shell
        // event tells us; also keeps the focused-app pill fresh).
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        // Minimized / restored, or dragged somewhere (maybe to another monitor, or snapped
        // maximized): the dock's look may depend on it (3.7b).
        // (Two hooks: the IDs in between are scrolling, dialogs etc. — too chatty.)
        (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    ];
    for (first, last) in events {
        let hook = unsafe {
            SetWinEventHook(
                first,
                last,
                None,
                Some(on_window_event),
                0, // every process...
                0, // ...and thread
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            eprintln!("window event hook 0x{first:04X} failed; some apps may show up late");
        }
        // The hooks stay for the life of the process (Windows removes them when we exit).
    }
}

/// A window somewhere was shown / retitled / (un)cloaked. These fire a lot (tooltips, menus,
/// title updates), so only react when it matters: the window now passes the dock's rules but
/// isn't tracked yet, or is tracked but no longer passes them. Then ask for one re-scan.
pub(super) unsafe extern "system" fn on_window_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Focus changes are rare (one per user action) and always worth a look.
    if event == EVENT_SYSTEM_FOREGROUND {
        seen(hwnd); // its next alert may peek the dock again (7.1c)
        request_rescan();
        recheck_fullscreen_soon();
        if is_taskbar(hwnd) {
            TASKBAR_FOCUS_WAITS.set(0);
            TASKBAR_POPUP_SEEN.set(false);
            let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
            unsafe {
                SetTimer(
                    Some(main),
                    TASKBAR_FOCUS_TIMER,
                    TASKBAR_FOCUS_GRACE_MS,
                    None,
                );
            }
        }
        return;
    }
    if event == EVENT_SYSTEM_MINIMIZESTART {
        minimized_fx(hwnd); // however it was minimized (6.4)
    }
    if matches!(
        event,
        EVENT_SYSTEM_MOVESIZEEND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND
    ) {
        request_rescan(); // rare (one per user action); the re-scan looks at the scene too
        return;
    }
    // Whole top-level windows only, not parts inside them (buttons, text, ...).
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    if event == EVENT_OBJECT_LOCATIONCHANGE {
        // A window moved or changed size (maximize / restore have no event of their own).
        // Look once things have settled.
        let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
        unsafe { SetTimer(Some(main), SCENE_TIMER, SCENE_SETTLE_MS, None) };
        return;
    }
    let tracked = TRACKER.with(|t| {
        let t = t.try_borrow().ok()?;
        Some(t.as_ref()?.windows.iter().any(|w| w.hwnd == hwnd))
    });
    // Busy (None): can't tell, so re-scan to be safe.
    if tracked != Some(tracker::is_app_window(hwnd)) {
        if cfg!(debug_assertions) {
            eprintln!(
                "{} window event 0x{event:04X} on {:?}: re-scan",
                log_time(),
                hwnd.0
            );
        }
        request_rescan();
    }
}

/// Is `hwnd` Windows' (hidden) taskbar?
pub(super) fn is_taskbar(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd"
}

/// Watch window moves only while a "Maximized window" look is set: maximizing a window has no
/// event of its own, only "window moved", and that event fires for every mouse movement too
/// (the cursor counts as a moving object). Without such a look we don't need to know.
pub(super) fn watch_locations() {
    // Dodge windows (7.1b) needs to know when a window moves over the dock, too — unless
    // "Keep dock up" holds it up anyway.
    let wanted = look::overrides().get(look::State::Maximized).is_some()
        || (mode() == config::DockMode::Dodge && !stays_up());
    let hook = LOCATION_HOOK.get();
    if wanted == hook.is_some() {
        return;
    }
    unsafe {
        match hook {
            Some(hook) => {
                let _ = UnhookWinEvent(hook);
                LOCATION_HOOK.set(None);
            }
            None => {
                let hook = SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_window_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                );
                if hook.is_invalid() {
                    eprintln!("window-moved hook failed; maximize changes show on next focus");
                } else {
                    LOCATION_HOOK.set(Some(hook));
                }
            }
        }
    }
    if cfg!(debug_assertions) {
        eprintln!("{} watching window moves: {wanted}", log_time());
    }
}

/// Look at what's on screen and switch the dock's look if it calls for another (3.7b).
pub(super) fn update_scene() {
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let scene = TRACKER.with(|t| Some(scene::now(t.try_borrow().ok()?.as_ref()?, main)));
    if let Some(scene) = scene
        && look::set_scene(scene)
    {
        request_frame();
    }
    // Start / Search open: show what's typed into its box in our Search pill (6.2).
    if scene.is_some_and(|s| s.start_search) {
        crate::shell::search_box::watch(main.0 as isize, SEARCH_TEXT_MSG);
    } else {
        crate::shell::search_box::stop();
    }
    want_backdrop(); // and how bright it is behind the bar (6.2b)
    reconsider(main); // Dodge windows: covered now? (7.1b)
}

/// Step aside while a fullscreen app is in front on our monitor (hide the dock and the
/// show-desktop corner, like the Windows taskbar), and come back when it isn't. Hidden windows
/// draw nothing, so a game pays nothing for us.
pub(super) fn check_fullscreen(hwnd: HWND) {
    let now = fullscreen::in_front(hwnd);
    if FULLSCREEN.replace(now) == now {
        return;
    }
    if cfg!(debug_assertions) {
        let what = if now {
            "in front: hiding"
        } else {
            "gone: showing"
        };
        eprintln!("{} fullscreen app {what}", log_time());
    }
    // Slid away (7.1b): stays hidden after the app; only its edge strip comes back.
    corner::step_aside(now || is_gone());
    top_fullscreen(now); // the top bar steps aside too (8.0a)
    if now {
        preview::hide();
        crate::ui::switcher::close();
    }
    unsafe {
        if now {
            let _ = ShowWindow(hwnd, SW_HIDE);
            crate::shell::edge_reveal::hide();
            // A hidden window gets no WM_MOUSELEAVE: drop the hover by hand.
            drop_hover();
        } else if is_gone() {
            show_strip(hwnd);
        } else {
            // Back on top: the fullscreen app may have been topmost too.
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            request_frame();
            // The widgets paused while we were hidden: catch up now.
            tick_widgets(hwnd);
            want_backdrop();
        }
    }
}

/// The focus moved: look for a fullscreen app again a few times over the next second, while
/// the new window may still be growing to cover the screen (see `FULLSCREEN_TIMER`).
pub(super) fn recheck_fullscreen_soon() {
    FULLSCREEN_LEFT.set(FULLSCREEN_RECHECKS);
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    unsafe { SetTimer(Some(main), FULLSCREEN_TIMER, FULLSCREEN_RECHECK_MS, None) };
}

/// `FULLSCREEN_TIMER` fired: check, and stop once the re-checks are used up.
pub(super) fn fullscreen_recheck(hwnd: HWND) {
    check_fullscreen(hwnd);
    let left = FULLSCREEN_LEFT.get().saturating_sub(1);
    FULLSCREEN_LEFT.set(left);
    if left == 0 {
        unsafe {
            let _ = KillTimer(Some(hwnd), FULLSCREEN_TIMER);
        }
    }
}

/// Is one of the taskbar's own popups showing, e.g. the Win+X menu? On Windows 11 these are
/// XAML popup windows of Explorer's (`Xaml_WindowedPopupClass`, see 3.1); a closed one is
/// hidden or cloaked, and a just-opening one sits off-screen for a moment.
pub(super) fn taskbar_popup_open() -> bool {
    unsafe {
        let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) else {
            return false;
        };
        let mut explorer = 0;
        GetWindowThreadProcessId(tray, Some(&mut explorer));
        let mut after = None;
        while let Ok(popup) = FindWindowExW(None, after, w!("Xaml_WindowedPopupClass"), None) {
            after = Some(popup);
            let mut pid = 0;
            GetWindowThreadProcessId(popup, Some(&mut pid));
            let mut r = RECT::default();
            if pid == explorer
                && IsWindowVisible(popup).as_bool()
                && !tracker::is_cloaked(popup)
                && GetWindowRect(popup, &mut r).is_ok()
                && !MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_invalid()
            {
                return true;
            }
        }
        false
    }
}

/// Ask for a re-scan soon; any number of requests before it runs cost one re-scan.
pub(super) fn request_rescan() {
    if RESCAN_PENDING.replace(true) {
        return;
    }
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    unsafe {
        if PostMessageW(Some(hwnd), RESCAN_MSG, WPARAM(0), LPARAM(0)).is_err() {
            RESCAN_PENDING.set(false);
        }
    }
}

/// Re-scan the open windows and focus, and update the dock if anything changed (a redraw
/// follows). Returns false if the tracker or dock was busy further up the stack (we were
/// re-entered) — the caller may retry later.
pub(super) fn resync() -> bool {
    let busy =
        TRACKER.with(|t| t.try_borrow_mut().is_err()) || DOCK.with(|d| d.try_borrow_mut().is_err());
    if busy {
        return false;
    }
    let change = TRACKER.with(|t| {
        let mut t = t.borrow_mut();
        let Some(tracker) = t.as_mut() else {
            return Change::None;
        };
        if !tracker.sync() {
            return Change::None;
        }
        debug_overlay::update(tracker);
        DOCK.with(|d| d.borrow_mut().update(tracker))
    });
    // Focus changes come through here: has a fullscreen app come to the front, or left it?
    check_fullscreen(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _));
    update_app_name(); // the top bar's left end (8.0b)
    update_scene();
    if change != Change::None {
        preview::refresh(); // a window opened / closed / was retitled
    }
    // The window doesn't change size with the icons (it spans the monitor), so a different
    // set of apps is just a redraw (which also updates the region).
    if change != Change::None {
        if cfg!(debug_assertions) {
            eprintln!("{} windows changed: {change:?}", log_time());
        }
        request_frame();
    }
    true
}

/// A window flashed for attention (3.10): light its icon.
pub(super) fn note_flash(window: HWND) {
    let lit = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.flash(window)));
    if lit {
        if cfg!(debug_assertions) {
            eprintln!("{} attention: flash from {window:?}", log_time());
        }
        request_frame();
        // Slid away (7.1b): come up for a moment to show which app it is (7.1c).
        alert_peek(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _), window);
    }
}

/// The shell asked to redraw a window's button: if that window is flashing, this may be the
/// flash stopping — check again once a blink has had time to come back on (`FLASH_OFF_TIMER`).
pub(super) fn note_redraw(host: HWND, window: HWND) {
    let title = tracker::title(window);
    let maybe_off = DOCK.with(|d| {
        d.try_borrow_mut()
            .is_ok_and(|mut d| d.flash_maybe_off(window, &title))
    });
    if maybe_off {
        unsafe {
            SetTimer(Some(host), FLASH_OFF_TIMER, FLASH_OFF_MS, None);
        }
    }
}

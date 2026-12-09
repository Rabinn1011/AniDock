//! Dock modes (7.1b, the user's idea): **Reserve space** keeps the bottom strip for the dock
//! (maximized windows stop above it — as before). **Dodge windows** and **Auto-hide** reserve
//! nothing: windows get the whole screen, the dock floats over them and slides away —
//! Dodge while a window covers it (see `covered`), Auto-hide always — and comes back when the mouse rests on the
//! bottom edge (`edge_reveal`).
//!
//! The slide moves the composition tree's root (the drawing *and* the blur layers) down, an
//! animation Windows' compositor runs by itself: no frames from us. Once it's out of sight the
//! window is hidden, so the away dock draws nothing and its widgets pause, as for a fullscreen
//! app. Everything goes together: dock, status island and left island (user).
//!
//! Who decides:
//! - `reconsider`: something on screen changed (a window moved / maximized / closed, the mode
//!   changed). Dodge: covered → away, uncovered → back. Auto-hide: away unless the mouse is on it.
//! - the edge strip: the mouse reached the bottom edge → after `REVEAL_MS`, still there → back.
//!   The top bar does the same (user, after 8.2): resting on it brings the dock up too.
//! - `AWAY_TIMER`, while it's up over windows: the mouse has left it for `AWAY_ROUNDS` checks
//!   (≈ 1.5 s) → away.
//! - "Keep dock up" (user, after 8.2): in either floating mode the dock never goes away; it
//!   floats over maximized windows with the "Maximized window" look. Only a fullscreen app
//!   still hides it (`check_fullscreen`, as in every mode).
//! - 7.1c: an app starting to flash for attention peeks the away dock for ≈ 3 s (`peek`), and
//!   Win+Shift+D shows / hides it (`hotkey`). (Polling a few times a second only while the mouse is somewhere near the dock in these
//!   modes, instead of chasing WM_MOUSELEAVE across the dock, its previews and its menus.)

use super::*;
use crate::config::DockMode;
use crate::shell::edge_reveal;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey, VK_D,
};

thread_local! {
    static MODE: Cell<DockMode> = const { Cell::new(DockMode::Reserve) };
    /// The "Keep dock up" setting (config `keep_up`); counts only in the floating modes.
    static KEEP_UP: Cell<bool> = const { Cell::new(false) };
    /// The dock's size in the floating modes (config `overlay_size`) and in Reserve space
    /// (`reserve_size`, 7.2).
    static OVERLAY_SIZE: Cell<f32> = const { Cell::new(1.25) };
    static RESERVE_SIZE: Cell<f32> = const { Cell::new(1.0) };
    /// Physical px between the bar's bottom and the window's (= the screen's) bottom edge in the
    /// floating modes; 0 when reserving (the window ends at the bar). Set by `place_bar`.
    static BELOW_BAR: Cell<i32> = const { Cell::new(0) };
    /// The dock is away, or on its way there.
    static AWAY: Cell<bool> = const { Cell::new(false) };
    /// It has finished sliding away: the window is hidden and the edge strip is out.
    static GONE: Cell<bool> = const { Cell::new(false) };
    /// The mouse reached the edge; `REVEAL_TIMER` is running.
    static REVEAL_PENDING: Cell<bool> = const { Cell::new(false) };
    /// `AWAY_TIMER` checks in a row that found the mouse elsewhere.
    static OUTSIDE: Cell<u8> = const { Cell::new(0) };
    /// `AWAY_TIMER` is running: the countdown, not `reconsider`, decides when it goes.
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    /// Dodge: Win+Shift+D sent it away with nothing covering it (user, after v1.0: a way out
    /// when it's in the way). It stays away, as if covered, until it comes back (edge, top bar,
    /// hotkey, alert); then the usual rules again.
    static HIDDEN_BY_HAND: Cell<bool> = const { Cell::new(false) };
    /// A peek (alert or hotkey) holds it up until then, mouse or not.
    static HOLD_UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Windows whose alert already peeked: not again until you've been to them (`seen`). A
    /// window flashing on and on (Discord, Teams) would otherwise pop the dock up every few
    /// seconds — the flash detection sees each long pause as "stopped" (measured in 7.1c).
    static PEEKED: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
}

/// Posted to ourselves: the mode changed (picked in a menu, or config.toml was edited).
pub(super) const MODE_MSG: u32 = WM_APP + 15;

/// Timer IDs (after `BEHIND_TIMER` = 10).
pub(super) const REVEAL_TIMER: usize = 11;
pub(super) const AWAY_TIMER: usize = 12;
pub(super) const SLID_TIMER: usize = 13;

/// How long the mouse must stay on the bottom edge before the dock comes back (ms): long
/// enough that clicking an app's status bar along the bottom doesn't summon it.
const REVEAL_MS: u32 = 250;
/// While it's up over windows: check where the mouse is this often (ms), and slide away after
/// this many checks in a row found it elsewhere: ≈ 1.5 s (user: ½ s was too quick, "1 more second").
const AWAY_CHECK_MS: u32 = 250;
const AWAY_ROUNDS: u8 = 6;
/// A peek holds the dock up this long (ms); then the usual countdown: ≈ 3 s up in all (user).
const PEEK_HOLD_MS: u64 = 1500;
/// The show-the-dock shortcut (user picked Win+Shift+D: "D for dock"). Its id for WM_HOTKEY.
pub(super) const HOTKEY_ID: i32 = 1;

/// Slide durations (ms) and curves (CSS cubic-bezier): speeding up on the way out, slowing
/// down on the way in, like Windows' own taskbar.
const OUT_MS: u32 = 170;
const IN_MS: u32 = 220;
const EASE_OUT_CURVE: [f32; 4] = [0.7, 0.0, 1.0, 0.5];
const EASE_IN_CURVE: [f32; 4] = [0.1, 0.9, 0.2, 1.0];
/// How far below its place it slides (logical px, beyond the bar's own height): enough that
/// nothing drawn just above the bar (outlines, badges) stays peeking out.
const SLIDE_EXTRA: f32 = 8.0;
/// In the floating modes the dock sits this far above the screen's bottom edge (logical px at
/// the screen's scale; user: "lift them ~10 px").
const LIFT: f32 = 10.0;

/// The sizes from the config (Reserve space, floating modes). Applied like a mode change.
pub(super) fn want_sizes(reserve: f32, overlay: f32) {
    let (reserve, overlay) = (reserve.clamp(1.0, 1.5), overlay.clamp(1.0, 1.5));
    let reserve_changed = RESERVE_SIZE.replace(reserve) != reserve;
    let overlay_changed = OVERLAY_SIZE.replace(overlay) != overlay;
    if (reserving() && reserve_changed) || (!reserving() && overlay_changed) {
        post_mode_msg();
    }
}

/// Windows' taskbar setting from the config (7.2). The `--auto-hide-taskbar` flag wins.
pub(super) fn want_taskbar(setting: config::TaskbarSetting) {
    if TASKBAR_FORCED.get() {
        return;
    }
    let mode = match setting {
        config::TaskbarSetting::Hide => taskbar::Mode::Hidden,
        config::TaskbarSetting::AutoHide => taskbar::Mode::AutoHide,
    };
    if TASKBAR_MODE.replace(mode) != mode {
        post_mode_msg();
    }
}

/// "Keep dock up" from the config or the menu. Applied like a mode change.
pub(super) fn want_keep_up(on: bool) {
    if KEEP_UP.replace(on) != on {
        show_pins();
        post_mode_msg();
    }
}

/// Flip "Keep dock up" and save it (the menu item, a pin widget's click).
pub(super) fn toggle_keep_up() {
    let on = !KEEP_UP.get();
    want_keep_up(on);
    config::save_keep_up(on);
}

/// Tell the pin widgets the setting and whether it applies (widgets/pin.rs).
fn show_pins() {
    crate::widgets::pin::show(KEEP_UP.get(), !reserving());
}

/// The "Keep dock up" setting (for the menu's checkmark), whatever the mode.
pub(super) fn keep_up_wanted() -> bool {
    KEEP_UP.get()
}

/// Does the dock stay up no matter what covers it ("Keep dock up" in a floating mode)?
pub(super) fn stays_up() -> bool {
    KEEP_UP.get() && !reserving()
}

/// Before the taskbar is taken over, `take_over_taskbar` uses the new values anyway.
fn post_mode_msg() {
    let main = MAIN_HWND.load(Ordering::SeqCst);
    if main != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(main as *mut _)), MODE_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

/// Bring the real taskbar in line with `TASKBAR_MODE` once it's been taken over (7.2).
fn switch_taskbar(hwnd: HWND) {
    if !taskbar::active() {
        return;
    }
    let mode = TASKBAR_MODE.get();
    taskbar::switch(mode);
    if mode == taskbar::Mode::AutoHide {
        if let Err(e) = edge_guard::create(hwnd) {
            eprintln!("edge guard failed ({e}); taskbar may pop up at the screen edge");
        }
    } else {
        edge_guard::hide();
    }
}

/// The DPI the dock draws at, for a screen at `screen_dpi`: bigger in the floating modes. The
/// whole dock is drawn in logical px, so this one number grows everything in it together — bar,
/// icons, pills, widgets, text, both islands — as Windows' display scaling does.
pub(super) fn dock_dpi(screen_dpi: u32) -> u32 {
    let size = if reserving() {
        RESERVE_SIZE.get()
    } else {
        OVERLAY_SIZE.get()
    };
    (screen_dpi as f32 * size).round() as u32
}

/// Physical px per logical px of the dock right now.
pub(super) fn dock_scale(hwnd: HWND) -> f32 {
    dock_dpi(screen_dpi(hwnd)) as f32 / 96.0
}

/// How far above the screen's bottom edge the bar sits (physical px), for a screen at
/// `screen_dpi`: the gap, plus the lift in the floating modes.
pub(super) fn bar_lift(screen_dpi: u32) -> i32 {
    if reserving() {
        0
    } else {
        (LIFT * screen_dpi as f32 / 96.0).round() as i32
    }
}

/// `place_bar` placed the window this many physical px below the bar's bottom.
pub(super) fn set_below_bar(px: i32) {
    BELOW_BAR.set(px);
}

pub(super) fn below_bar() -> i32 {
    BELOW_BAR.get()
}

pub(super) fn mode() -> DockMode {
    MODE.get()
}

/// Does the dock keep its strip of the screen (Reserve space)?
pub(super) fn reserving() -> bool {
    mode() == DockMode::Reserve
}

/// Has the dock slid away (window hidden)?
pub(super) fn is_gone() -> bool {
    GONE.get()
}

/// The mode from the config or a menu. Takes effect from the message loop (`MODE_MSG`), outside
/// whatever is borrowed right now; at startup, `take_over_taskbar` picks it up instead.
pub(super) fn want_mode(new: DockMode) {
    if MODE.replace(new) == new {
        return;
    }
    show_pins();
    let main = MAIN_HWND.load(Ordering::SeqCst);
    if main != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(main as *mut _)), MODE_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

/// `MODE_MSG` (also sent for a new size or taskbar setting): claim or give back the strip, watch window moves if Dodge needs them, and see
/// whether the dock should be up.
pub(super) fn mode_changed(hwnd: HWND) {
    if cfg!(debug_assertions) {
        eprintln!("{} dock mode: {:?}", log_time(), mode());
    }
    stop_watching(hwnd); // a new mode decides afresh
    switch_taskbar(hwnd); // (or the taskbar setting changed: same message)
    relayout(hwnd, screen_dpi(hwnd));
    watch_locations();
    reconsider(hwnd);
}

/// Something on screen changed: should the dock be up or away?
pub(super) fn reconsider(hwnd: HWND) {
    let away = match mode() {
        DockMode::Reserve => false,
        _ if stays_up() => false,
        DockMode::AutoHide => !keep_up(hwnd),
        DockMode::Dodge if HIDDEN_BY_HAND.get() => !keep_up(hwnd),
        DockMode::Dodge => match covered(hwnd) {
            Some(covered) => covered && !keep_up(hwnd),
            None => return, // busy: the next event asks again
        },
    };
    if cfg!(debug_assertions) && away != AWAY.get() {
        let covered = covered(hwnd);
        let (menu, drag, near) = (MENU_OPEN.get(), DRAGGING.get(), mouse_near(hwnd));
        eprintln!(
            "{} dock: away={away} (covered {covered:?}, menu {menu}, drag {drag}, mouse near {near})",
            log_time()
        );
    }
    if away && WATCHING.get() {
        // The mouse left it a moment ago: the countdown has the last word, so a window event
        // can't cut the wait short.
    } else if away {
        go_away(hwnd);
    } else if AWAY.get() {
        come_back(hwnd);
    } else if mode() != DockMode::Reserve && !stays_up() && !WATCHING.get() && keep_up(hwnd) {
        // Up with the mouse on it: mind the mouse leaving. (Up because nothing covers it, the
        // mouse elsewhere: no countdown — a window maximized later hides it at once.)
        watch_mouse(hwnd);
    }
}

/// The edge strip saw the mouse: check again in a moment whether it stayed.
pub(super) fn mouse_at_edge(hwnd: HWND) {
    if !REVEAL_PENDING.replace(true) {
        unsafe { SetTimer(Some(hwnd), REVEAL_TIMER, REVEAL_MS, None) };
    }
}

/// The mouse moved on the top bar (user, after 8.2): like reaching the bottom edge — rest
/// there a moment and the away dock comes up. (Staying up while the mouse is on the bar needs
/// nothing extra: `mouse_near` counts every window of ours.)
pub(super) fn mouse_on_top_bar(hwnd: HWND) {
    if AWAY.get() && !FULLSCREEN.get() {
        mouse_at_edge(hwnd);
    }
}

/// `REVEAL_TIMER`: the mouse is still on the edge (or the top bar) → bring the dock back.
pub(super) fn reveal_check(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), REVEAL_TIMER);
    }
    REVEAL_PENDING.set(false);
    if AWAY.get() && !FULLSCREEN.get() && (at_edge(hwnd) || mouse_over_top_bar()) {
        come_back(hwnd);
    }
}

/// `AWAY_TIMER`: up over windows — slide away once the mouse has been elsewhere for a moment.
pub(super) fn away_check(hwnd: HWND) {
    let still_needed = !AWAY.get()
        && !stays_up()
        && match mode() {
            DockMode::Reserve => false,
            DockMode::AutoHide => true,
            // Nothing covering it any more: it just stays up.
            DockMode::Dodge => HIDDEN_BY_HAND.get() || covered(hwnd).unwrap_or(true),
        };
    if !still_needed {
        stop_watching(hwnd);
        return;
    }
    if keep_up(hwnd) {
        OUTSIDE.set(0);
        return;
    }
    let rounds = OUTSIDE.get() + 1;
    OUTSIDE.set(rounds);
    if rounds >= AWAY_ROUNDS {
        go_away(hwnd);
    }
}

/// `SLID_TIMER`: the slide away has finished → hide the window, put out the edge strip.
pub(super) fn slid_away(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), SLID_TIMER);
    }
    if !AWAY.get() || GONE.replace(true) {
        return;
    }
    corner::step_aside(true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
    drop_hover();
    if !FULLSCREEN.get() {
        show_strip(hwnd);
    }
    tick_widgets(hwnd); // pauses them (see `tick_widgets`)
}

/// Put the edge strip out along the bottom of the dock's monitor (also after a fullscreen app
/// went away while the dock was gone).
pub(super) fn show_strip(hwnd: HWND) {
    edge_reveal::show(hwnd, appbar::bottom_strip(hwnd, edge_reveal::HEIGHT));
}

fn go_away(hwnd: HWND) {
    if AWAY.replace(true) {
        return;
    }
    if cfg!(debug_assertions) {
        eprintln!("{} dock: sliding away", log_time());
    }
    preview::hide();
    stop_watching(hwnd);
    let ms = if animations_enabled() { OUT_MS } else { 0 };
    slide(hwnd, true, ms);
    if ms == 0 {
        slid_away(hwnd);
    } else {
        unsafe { SetTimer(Some(hwnd), SLID_TIMER, ms + 20, None) };
    }
}

fn come_back(hwnd: HWND) {
    if !AWAY.replace(false) {
        return;
    }
    HIDDEN_BY_HAND.set(false);
    if cfg!(debug_assertions) {
        eprintln!("{} dock: coming back", log_time());
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), SLID_TIMER);
    }
    edge_reveal::hide();
    if GONE.replace(false) {
        // Start from out of sight, then show the window (unless a fullscreen app is in front:
        // `check_fullscreen` shows it when that's gone).
        slide(hwnd, true, 0);
        if !FULLSCREEN.get() {
            unsafe {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            }
            corner::step_aside(false);
            request_frame(); // things may have changed while it was hidden (clock, apps)
            tick_widgets(hwnd); // they paused: catch up
            want_backdrop();
        }
    }
    let ms = if animations_enabled() { IN_MS } else { 0 };
    slide(hwnd, false, ms);
    if !stays_up() {
        watch_mouse(hwnd);
    }
}

/// `window` started flashing for attention (7.1c): an away dock slides up for a few seconds so
/// you see which app. Once per alert, and not over a fullscreen app (a game or a film stays
/// undisturbed).
pub(super) fn alert_peek(hwnd: HWND, window: HWND) {
    let first = PEEKED.with(|p| {
        let mut p = p.borrow_mut();
        p.retain(|&w| tracker::exists(w)); // forget closed windows
        let first = !p.contains(&window);
        if first {
            p.push(window);
        }
        first
    });
    if first {
        peek(hwnd);
    }
}

/// You went to `window` (it came to the front): its next alert may peek again.
pub(super) fn seen(window: HWND) {
    PEEKED.with(|p| p.borrow_mut().retain(|&w| w != window));
}

/// Bring an away dock up for a few seconds (an alert, or the hotkey).
fn peek(hwnd: HWND) {
    if reserving() || FULLSCREEN.get() {
        return;
    }
    if cfg!(debug_assertions) {
        eprintln!("{} dock: peek", log_time());
    }
    HOLD_UNTIL.set(Some(Instant::now() + Duration::from_millis(PEEK_HOLD_MS)));
    if AWAY.get() {
        come_back(hwnd);
    } else {
        watch_mouse(hwnd); // up already: the hold restarts its countdown
    }
}

/// Register Win+Shift+D (7.1c). Fails if another program took it first — then only the edge
/// brings the dock back.
pub(super) fn register_hotkey(hwnd: HWND) {
    let mods = MOD_WIN | MOD_SHIFT | MOD_NOREPEAT;
    if let Err(e) = unsafe { RegisterHotKey(Some(hwnd), HOTKEY_ID, mods, VK_D.0 as u32) } {
        eprintln!(
            "Win+Shift+D is taken by another program ({e}); the dock shows from the edge only"
        );
    }
}

/// Win+Shift+D: an away dock comes up (like an alert peek); an up one goes away. In Dodge
/// windows with nothing covering it, it stays away until brought back (`HIDDEN_BY_HAND`).
pub(super) fn hotkey(hwnd: HWND) {
    // Kept up: it's there already, and going away would undo the setting.
    if reserving() || stays_up() || FULLSCREEN.get() {
        return;
    }
    if AWAY.get() {
        peek(hwnd);
    } else {
        if mode() == DockMode::Dodge && covered(hwnd) != Some(true) {
            HIDDEN_BY_HAND.set(true);
        }
        HOLD_UNTIL.set(None);
        go_away(hwnd);
    }
}

/// Start the `AWAY_TIMER` checks (they stop themselves when not needed).
fn watch_mouse(hwnd: HWND) {
    OUTSIDE.set(0);
    WATCHING.set(true);
    unsafe { SetTimer(Some(hwnd), AWAY_TIMER, AWAY_CHECK_MS, None) };
}

fn stop_watching(hwnd: HWND) {
    WATCHING.set(false);
    unsafe {
        let _ = KillTimer(Some(hwnd), AWAY_TIMER);
    }
}

/// Slide the drawing out of sight (`away`) or back into place.
fn slide(hwnd: HWND, away: bool, ms: u32) {
    let scale = dock_scale(hwnd);
    let down = if away {
        (dock::BAR_HEIGHT + SLIDE_EXTRA) * scale + below_bar() as f32
    } else {
        0.0
    };
    let curve = if away { EASE_OUT_CURVE } else { EASE_IN_CURVE };
    RENDERER.with(|r| {
        if let Ok(r) = r.try_borrow()
            && let Some(renderer) = r.as_ref()
            && let Err(e) = renderer.slide(down, ms, curve)
        {
            eprintln!("slide failed: {e}");
        }
    });
}

/// Should the dock stay up? The mouse is on it (or one of its previews / menus), on the
/// bottom edge, or busy with it (a press, a drag, an open menu).
fn keep_up(hwnd: HWND) -> bool {
    let held = HOLD_UNTIL.get().is_some_and(|until| Instant::now() < until);
    held || MENU_OPEN.get() || DRAGGING.get() || PRESSED.get().is_some() || mouse_near(hwnd)
}

fn mouse_near(hwnd: HWND) -> bool {
    if at_edge(hwnd) {
        return true;
    }
    let mut pos = POINT::default();
    unsafe {
        if GetCursorPos(&mut pos).is_err() {
            return true; // can't tell (e.g. the secure desktop): don't yank it away
        }
        // Over any window of ours: the dock (its region = only the clickable part), a hover
        // preview, a menu, the drag ghost.
        let under = WindowFromPoint(pos);
        if under.is_invalid() {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(GetAncestor(under, GA_ROOT), Some(&mut pid));
        pid == std::process::id()
    }
}

/// Is the mouse on the bottom edge of the dock's monitor (the edge strip's rows)?
fn at_edge(hwnd: HWND) -> bool {
    let edge = appbar::bottom_strip(hwnd, edge_reveal::HEIGHT);
    let mut pos = POINT::default();
    let known = unsafe { GetCursorPos(&mut pos).is_ok() };
    known && pos.y >= edge.top && pos.y < edge.bottom && pos.x >= edge.left && pos.x < edge.right
}

/// Dodge: does an app window reach well into the dock, the status island or the left island
/// (where they are when up)? Maximized and snapped windows do, and so does a restored window
/// whose bottom sits over the dock (user, after v1.0: a restored Discord ~40 px into the bar
/// had its message box under the dock, with no way to get the dock out of the way). A window
/// that only grazes it (≤ `SLIP` deep) keeps the dock up, drawn over it (user, 7.x: a restored
/// VS Code 8 px into the bar hid the dock, which felt wrong). `None` = busy right now.
fn covered(hwnd: HWND) -> Option<bool> {
    let (x, y, _, _, dpi) = LAST_PLACEMENT.get();
    let scale = dpi.max(96) as f32 / 96.0;
    let slip = (SLIP * scale) as i32;
    let on_screen = |r: D2D_RECT_F| RECT {
        left: x + (r.left * scale) as i32,
        top: y + (r.top * scale) as i32,
        right: x + (r.right * scale) as i32,
        bottom: y + (r.bottom * scale) as i32,
    };
    let mut shapes = DOCK.with(|d| {
        let dock = d.try_borrow().ok()?;
        Some(vec![Some(dock.bar_rect()), dock.left_bar_rect()])
    })?;
    shapes.push(Some(STATUS.with(|s| Some(s.try_borrow().ok()?.rect()))?));
    let shapes: Vec<RECT> = shapes.into_iter().flatten().map(on_screen).collect();
    TRACKER.with(|t| {
        let t = t.try_borrow().ok()?;
        let tracker = t.as_ref()?;
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
        Some(tracker.windows.iter().any(|w| unsafe {
            IsWindowVisible(w.hwnd).as_bool()
                && !IsIconic(w.hwnd).as_bool()
                && !tracker::is_cloaked(w.hwnd)
                && MonitorFromWindow(w.hwnd, MONITOR_DEFAULTTOPRIMARY) == monitor
                && frame_of(w.hwnd)
                    .is_some_and(|f| shapes.iter().any(|s| reaches_into(&f, s, slip)))
        }))
    })
}

/// A window's visible frame on screen: without the invisible resize borders Windows 10/11 add
/// around it (GetWindowRect includes them — a window ending just above the dock would "touch" it).
fn frame_of(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .ok()
        .or_else(|| GetWindowRect(hwnd, &mut r).ok())?;
    }
    Some(r)
}

/// Does a window's frame sit over `shape` (side by side doesn't count) and reach more than
/// `slip` px down into it? Measured as the height they share, so a window dragged down past
/// the screen's edge counts as much as a maximized one.
fn reaches_into(frame: &RECT, shape: &RECT, slip: i32) -> bool {
    let side_by_side = frame.right <= shape.left || shape.right <= frame.left;
    let shared = frame.bottom.min(shape.bottom) - frame.top.max(shape.top);
    !side_by_side && shared > slip
}
/// How deep a window may dip into the dock and still leave it up (logical px).
const SLIP: f32 = 12.0;

/// The dock went out of sight: it won't get a WM_MOUSELEAVE, so drop the hover by hand.
pub(super) fn drop_hover() {
    set_pointer(None);
    STATUS.with(|s| {
        s.try_borrow_mut()
            .map(|mut s| s.set_hover(None) | s.set_pointer(None))
            .ok()
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn windows_reaching_well_into_the_dock_count() {
        let bar = rect(540, 995, 1380, 1060); // the user's dock at 1920 × 1080, Dodge
        let slip = 12;
        assert!(reaches_into(&rect(0, 0, 1920, 1080), &bar, slip)); // maximized
        assert!(reaches_into(&rect(960, 0, 1920, 1080), &bar, slip)); // snapped right
        assert!(reaches_into(&rect(300, 400, 900, 1200), &bar, slip)); // dragged past the edge
        assert!(reaches_into(&rect(30, 48, 1860, 1037), &bar, slip)); // restored Discord, 42 px in
        assert!(!reaches_into(&rect(209, 13, 1724, 1003), &bar, slip)); // VS Code, 8 px in
        assert!(!reaches_into(&rect(0, 0, 1920, 995), &bar, slip)); // ends right on top of it
        assert!(!reaches_into(&rect(0, 500, 540, 1080), &bar, slip)); // beside it
        assert!(reaches_into(&rect(1300, 900, 1500, 1030), &bar, slip)); // a corner, 35 px in
    }
}

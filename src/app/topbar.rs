//! The top bar (8.0a, the user's idea): a thin strip along the top of the screen holding the
//! status items — tray `^`, privacy icons, Wi-Fi, volume, battery, clock — so they stay in sight
//! while the dock is away (Dodge windows / Auto-hide) or covered. Its own switch in the config
//! (`[dock] top_bar`), independent of the dock mode.
//!
//! ```text
//!  ┌──────────────────────────────────────────────────────────────────────────────┐
//!  │                                            ^  (wifi) (vol) (bat 82%)  Wed 2 Dec  17:59 │
//!  └──────────────────────────────────────────────────────────────────────────────┘
//! ```
//!
//! **How.** A second window of ours, an appbar on the top edge (maximized windows stop under
//! it), drawn by a sibling renderer on the dock's GPU device and compositor (no second device).
//! The status island's own code draws and hit-tests the items, in its `Form::Bar` (one-line
//! clock, no surface of its own): while the bar is on, the bottom-right island is gone and the
//! dock has that room.
//!
//! **Cost.** It draws only when something in it changes: the clock once a minute, Wi-Fi /
//! volume / battery when Windows reports a change, hover fades. Its frames come through the
//! same message loop as the dock's (`run`), waiting on its own swap chain's "ready" signal.
//! Hidden (no frames) while a fullscreen app is in front.

use super::*;
use crate::render::look::Style;

/// The bar's height (logical px at 100% scaling). One height for everyone, no setting (user,
/// after seeing 34 live: "too thick is really ugly"; 28 = the mockup's Slim).
const HEIGHT: f32 = 28.0;
/// Room under the strip (logical px) for click effects to draw in: the window reaches this far
/// below the strip, click-through (window region) except while an effect plays there. Only the
/// strip is reserved, so maximized windows still stop right under it.
const ROOM: f32 = 56.0;
/// Click effects in the bar play at this size (the island's are 0.7): reach 104 × 0.5 = 52 px
/// around the button, which fits the room.
const BAR_FX: f32 = 0.5;
/// The room the app name keeps at the left, whatever the widgets want (logical px).
const NAME_ROOM: f32 = 150.0;

thread_local! {
    static TOP: RefCell<Option<TopBar>> = const { RefCell::new(None) };
    /// What the config or the menu asks for: on or off.
    static WANT: Cell<bool> = const { Cell::new(false) };
    /// The bar's own effect switches: hover trail, click effects (off by default).
    static FX_SWITCHES: Cell<(bool, bool)> = const { Cell::new((false, false)) };
    /// The bar's own look; `None` = the dock's (with its per-state looks and fades).
    static OWN_LOOK: Cell<Option<look::Look>> = const { Cell::new(None) };
    /// The clock alone in the middle of the bar (8.0b) instead of at the right end.
    static CLOCK_CENTRE: Cell<bool> = const { Cell::new(false) };
    /// The name of the app in front, at the left end (8.0b).
    static APP_NAME: RefCell<crate::ui::appname::AppName> = RefCell::new(Default::default());
    /// Dark content in the bar: its wallpaper band is light (its own decision, not the dock's).
    static TOP_DARK: Cell<bool> = const { Cell::new(false) };
    /// The app name is under the mouse / was pressed (8.0f: it opens the app switcher).
    static NAME_HOT: Cell<bool> = const { Cell::new(false) };
    static PRESSED_NAME: Cell<bool> = const { Cell::new(false) };
    /// The bar's widgets (8.0c), left of the status items.
    static BAR_WIDGETS: RefCell<crate::ui::barwidgets::BarWidgets> = RefCell::new(Default::default());
    /// The bar's widget under the mouse when the left button went down (a click counts only if
    /// it comes up on the same one), and where (logical x) — moving on from there drags it.
    static PRESSED_WIDGET: Cell<Option<usize>> = const { Cell::new(None) };
    static PRESSED_AT_X: Cell<f32> = const { Cell::new(0.0) };
    /// The bar's click effects (its own player: they draw on its surface, not the dock's).
    static TOP_FX: RefCell<crate::anim::fx::Fx> = RefCell::new(Default::default());
    /// The window region last set: the strip, and the effects' box (physical px).
    static TOP_REGION: Cell<Option<(RECT, Option<RECT>)>> = const { Cell::new(None) };
    /// The bar exists (the status items are up there). A plain flag, readable while `TOP` or
    /// `STATUS` are borrowed.
    static ON_TOP: Cell<bool> = const { Cell::new(false) };
    static TOP_NEEDS_FRAME: Cell<bool> = const { Cell::new(false) };
    static TOP_ANIMATING: Cell<bool> = const { Cell::new(false) };
    static TOP_LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// We asked for a WM_MOUSELEAVE on the bar (one-shot, like the dock's).
    static TOP_TRACKING: Cell<bool> = const { Cell::new(false) };
    /// The look and theme the bar was last drawn with: the dock's look changing (a state, a
    /// fade, the theme) redraws it too.
    static TOP_LOOK: Cell<Option<(Style, u32)>> = const { Cell::new(None) };
}

/// The bar's window handle, for the panic hook (which may run on another thread).
pub(super) static TOP_HWND: AtomicIsize = AtomicIsize::new(0);

/// Posted to the dock window: the top bar setting changed — make, re-place or remove the bar
/// from the message loop, outside whatever is borrowed now.
pub(super) const TOP_MSG: u32 = WM_APP + 16;
/// Posted to the bar to itself: it got the focus without a menu open — pass it on.
const TOP_FOCUS_MSG: u32 = WM_APP + 17;
/// Posted to the bar: the wallpaper's top band was judged (see `measure_top_ink`).
const TOP_INK_MSG: u32 = WM_APP + 18;
/// Sent to the bar by the Settings window (8.0d; its `settings/src/main.rs` has the same
/// number): how many of the bar's widgets got no room? Answers that count + 1 (0 = no answer:
/// the bar is off, or something else got the message).
const TOP_FIT_MSG: u32 = WM_APP + 19;

struct TopBar {
    hwnd: HWND,
    renderer: Renderer,
    /// Where it was last placed (physical px: rect, DPI).
    placed: Option<(RECT, u32)>,
}

/// The `[dock] top_bar` setting (startup, reload, menu).
pub(super) fn want_top_bar(on: bool) {
    if WANT.replace(on) == on {
        return;
    }
    let main = MAIN_HWND.load(Ordering::SeqCst);
    if main != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(main as *mut _)), TOP_MSG, WPARAM(0), LPARAM(0));
        }
    }
}

/// Is the mouse on the bar's strip right now? (Its window's region is the strip, plus the
/// click effects' box only while one plays.)
pub(super) fn mouse_over_top_bar() -> bool {
    let top = TOP_HWND.load(Ordering::SeqCst);
    if top == 0 {
        return false;
    }
    let mut pos = POINT::default();
    unsafe { GetCursorPos(&mut pos).is_ok() && WindowFromPoint(pos) == HWND(top as *mut _) }
}

/// Is it on (for the menu's checkmark)?
pub(super) fn top_bar_wanted() -> bool {
    WANT.get()
}

/// The `[dock] top_bar_trail` / `top_bar_effects` switches (startup, reload, menu).
pub(super) fn want_top_bar_fx(trail: bool, effects: bool) {
    FX_SWITCHES.set((trail, effects));
    STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_bar_trail(trail)).ok());
    if !effects {
        TOP_FX.with(|f| f.try_borrow_mut().map(|mut f| f.clear()).ok());
    }
}

/// The `[dock] top_bar_look` setting (startup, reload, menu): its own look, or `None` = the dock's.
pub(super) fn want_top_bar_look(own: Option<look::Look>) {
    if OWN_LOOK.replace(own) != own {
        request_top_frame();
    }
}

/// The `[[top_bar.item]]` widgets from the config (startup, reload).
pub(super) fn want_top_bar_widgets(items: Vec<config::WidgetItem>) {
    let now = Instant::now();
    let changed = BAR_WIDGETS.with(|b| {
        let mut b = b.borrow_mut();
        let same = b.items() == items;
        if !same {
            b.set(items, now);
        }
        !same
    });
    if changed && status_on_top() {
        request_top_frame();
        tick_widgets(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _)); // the new ones are due
    }
}

/// The bar's widgets that are due: update them (the widget timer, app/frame.rs). Only while the
/// bar is up — a fullscreen app pauses them, the dock sliding away doesn't (they're in sight).
/// Returns when the next is due.
pub(super) fn tick_bar_widgets(now: Instant) -> Option<Instant> {
    if !status_on_top() || FULLSCREEN.get() {
        return None;
    }
    let (changed, next) = BAR_WIDGETS
        .with(|b| b.try_borrow_mut().ok().map(|mut b| b.run_due(now)))
        .unwrap_or((false, None));
    if changed {
        request_top_frame();
    }
    next
}

/// Windows said devices changed (`soon`) / a widget watcher woke us (`now`): the bar's widgets
/// that care re-read by then. Returns whether any does.
pub(super) fn bar_widgets_due_by(at: Instant, devices: bool) -> bool {
    BAR_WIDGETS.with(|b| {
        b.try_borrow_mut().is_ok_and(|mut b| {
            b.due_by(at, |w| {
                if devices {
                    w.on_device_change()
                } else {
                    w.on_wake()
                }
            })
        })
    })
}

/// Hover label of the bar's widget `i` (key `topw:<i>`): (text, centre x, top y) in the bar.
pub(super) fn bar_widget_label(i: usize) -> Option<(String, f32, f32)> {
    BAR_WIDGETS.with(|b| b.try_borrow().ok()?.label(i))
}

/// The `[dock] top_bar_clock` setting (startup, reload, menu).
pub(super) fn want_top_bar_clock(place: config::ClockPlace) {
    let centre = place == config::ClockPlace::Center;
    if CLOCK_CENTRE.replace(centre) != centre && status_on_top() {
        STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_form(bar_form())).ok());
        request_top_frame();
    }
}

/// Where the clock sits, for the menu's checkmark.
pub(super) fn top_bar_clock() -> config::ClockPlace {
    if CLOCK_CENTRE.get() {
        config::ClockPlace::Center
    } else {
        config::ClockPlace::Right
    }
}

/// The status items' form in the bar.
fn bar_form() -> status::Form {
    status::Form::Bar {
        height: HEIGHT,
        centre: CLOCK_CENTRE.get(),
    }
}

/// The app name on its plate: under the mouse, or its switcher open (8.0f).
fn name_lit() -> bool {
    NAME_HOT.get() || crate::ui::switcher::is_open()
}

/// Is (x, y) (logical px in the bar) on the app name?
fn on_name(x: f32, y: f32) -> bool {
    APP_NAME.with(|a| a.try_borrow().is_ok_and(|a| a.hit(x, y, HEIGHT)))
}

/// A click on the app name: open the app switcher under it (8.0f), or close it.
fn toggle_switcher(bar: HWND) {
    use crate::ui::switcher;
    if switcher::is_open() {
        switcher::close();
        return;
    }
    if switcher::just_closed() {
        return; // this very click took its focus and closed it
    }
    let Some((entries, current)) = switcher_entries() else {
        return;
    };
    if cfg!(debug_assertions) {
        let windows: usize = entries.iter().map(|e| e.windows.len()).sum();
        eprintln!(
            "{} switcher: {} apps, {windows} windows",
            log_time(),
            entries.len()
        );
    }
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(bar, &mut r);
        let dpi = GetDpiForWindow(bar);
        let k = dpi as f32 / 96.0;
        switcher::open(switcher::Request {
            entries,
            current,
            // Under the name, a little gap below the strip.
            left: r.left + (2.0 * k) as i32,
            top: r.top + ((HEIGHT + 4.0) * k) as i32,
            dpi,
        });
    }
    request_top_frame();
}

/// The running apps for the switcher, most recently used first, each with its windows: the
/// dock's windows in Windows' stacking order (the window used last is on top — close to
/// "most recently used", with no history to keep), grouped by app. And the window in front.
fn switcher_entries() -> Option<(Vec<crate::ui::switcher::Entry>, Option<HWND>)> {
    use crate::ui::switcher::{Entry, Window};
    let order = stacking_order();
    TRACKER.with(|t| {
        let t = t.try_borrow().ok()?;
        let tracker = t.as_ref()?;
        let mut wins: Vec<&tracker::AppWindow> = tracker.windows.iter().collect();
        wins.sort_by_key(|w| {
            order
                .get(&(w.hwnd.0 as isize))
                .copied()
                .unwrap_or(usize::MAX)
        });
        let mut apps: Vec<(&str, Entry)> = Vec::new();
        DOCK.with(|d| {
            let d = d.try_borrow().ok();
            for w in wins {
                let minimized = unsafe { IsIconic(w.hwnd).as_bool() };
                let i = match apps.iter().position(|(id, _)| *id == w.app_id) {
                    Some(i) => i,
                    None => {
                        let pinned = d.as_ref().and_then(|d| d.pinned_name(w));
                        let name = pinned
                            .unwrap_or_else(|| crate::apps::names::of(&w.app_id, &w.exe_path));
                        let pixels = d.as_ref().and_then(|d| d.pixels_of(w.hwnd));
                        apps.push((
                            &w.app_id,
                            Entry {
                                name,
                                pixels,
                                windows: Vec::new(),
                            },
                        ));
                        apps.len() - 1
                    }
                };
                let title = if w.title.is_empty() {
                    apps[i].1.name.clone()
                } else {
                    w.title.clone()
                };
                apps[i].1.windows.push(Window {
                    hwnd: w.hwnd,
                    title,
                    minimized,
                });
            }
        });
        let entries = apps.into_iter().map(|(_, e)| e).collect();
        Some((entries, tracker.foreground))
    })
}

/// Every top-level window's place in Windows' stacking order (0 = on top), read now.
fn stacking_order() -> std::collections::HashMap<isize, usize> {
    let mut order = std::collections::HashMap::new();
    unsafe {
        let mut next = GetTopWindow(None);
        while let Ok(h) = next {
            if h.is_invalid() || order.len() > 20_000 {
                break;
            }
            order.insert(h.0 as isize, order.len());
            next = GetWindow(h, GW_HWNDNEXT);
        }
    }
    order
}

/// The window in front changed (or may have): show its app's name at the left end — the pin's
/// name if it's pinned (as on the dock), else Windows' (apps/names.rs). The desktop in front:
/// "Desktop". Anything else we don't track (a menu, a dialog of the shell): the name stays.
pub(super) fn update_app_name() {
    if !status_on_top() {
        return;
    }
    let name = TRACKER.with(|t| {
        let t = t.try_borrow().ok()?;
        let tracker = t.as_ref()?;
        let front = tracker.foreground?;
        let win = tracker.windows.iter().find(|w| w.hwnd == front)?;
        let pinned = DOCK.with(|d| d.try_borrow().ok()?.pinned_name(win));
        Some(pinned.unwrap_or_else(|| crate::apps::names::of(&win.app_id, &win.exe_path)))
    });
    let name = name.or_else(|| desktop_in_front().then(|| "Desktop".to_owned()));
    let Some(name) = name else {
        return;
    };
    let changed = APP_NAME.with(|a| a.try_borrow_mut().is_ok_and(|mut a| a.set(&name)));
    if changed {
        request_top_frame();
    }
}

/// Is the desktop itself in front (or nothing at all)?
fn desktop_in_front() -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return true;
        }
        let mut class = [0u16; 32];
        let n = GetClassNameW(front, &mut class) as usize;
        let class = String::from_utf16_lossy(&class[..n]);
        class == "Progman" || class == "WorkerW"
    }
}

/// The bar's own look, for the menu's checkmarks.
pub(super) fn top_bar_look() -> Option<look::Look> {
    OWN_LOOK.get()
}

/// What the bar draws with: its own look as it is, or the dock's style right now.
fn top_style() -> Style {
    OWN_LOOK.get().map_or_else(look::style, look::style_of)
}

/// (hover trail, click effects) in the top bar, for the menu's checkmarks.
pub(super) fn top_bar_fx() -> (bool, bool) {
    FX_SWITCHES.get()
}

/// The effect level changed: the bar's effects stop what it no longer allows.
pub(super) fn top_fx_level_changed() {
    TOP_FX.with(|f| f.try_borrow_mut().map(|mut f| f.level_changed()).ok());
}

/// Are the status items in the top bar (not in the bottom-right island)?
pub(super) fn status_on_top() -> bool {
    ON_TOP.get()
}

/// Something in the top bar changed: draw it at its next "ready" signal.
pub(super) fn request_top_frame() {
    TOP_NEEDS_FRAME.set(true);
}

/// The status items changed (clock, quick icons, hover): redraw wherever they are.
pub(super) fn request_status_frame() {
    if status_on_top() {
        request_top_frame();
    } else {
        request_frame();
    }
}

/// `TOP_MSG`: make the bar or remove it.
pub(super) fn sync_top_bar() {
    let exists = TOP.with(|t| t.borrow().is_some());
    match (WANT.get(), exists) {
        (true, false) => {
            if let Err(e) = create() {
                eprintln!("top bar failed: {e}");
                remove();
            }
        }
        (false, true) => remove(),
        _ => {}
    }
}

/// Make the bar's window, claim the top edge, give it a renderer, move the status items up.
fn create() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "TopBar");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(top_wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        // A second `create` (bar off and on again) finds the class already there: fine.
        RegisterClassW(&wc);
        // The same kind of window as the dock (see `run`): no frame, no Alt+Tab entry,
        // topmost, never takes the focus on a click.
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class_name,
            wide!(crate::brand::NAME, " top bar"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        TOP_HWND.store(hwnd.0 as isize, Ordering::SeqCst);
        if !appbar::register(hwnd) {
            let _ = DestroyWindow(hwnd);
            TOP_HWND.store(0, Ordering::SeqCst);
            return Err(windows::core::Error::from_thread());
        }
        let (strip, dpi) = reserve(hwnd);
        let (w, h) = window_size(strip, dpi);
        set_top_region(hwnd, strip, None);
        let renderer = RENDERER.with(|r| {
            let r = r.try_borrow().ok()?;
            Some(r.as_ref()?.sibling(hwnd, w as u32, h as u32, dpi as f32))
        });
        let renderer = match renderer {
            Some(Ok(renderer)) => renderer,
            other => {
                appbar::unregister(hwnd);
                let _ = DestroyWindow(hwnd);
                TOP_HWND.store(0, Ordering::SeqCst);
                return Err(match other {
                    Some(Err(e)) => e,
                    _ => windows::core::Error::from_hresult(windows::core::HRESULT(-1)),
                });
            }
        };
        TOP.with(|t| {
            *t.borrow_mut() = Some(TopBar {
                hwnd,
                renderer,
                placed: Some((strip, dpi)),
            })
        });
        ON_TOP.set(true);
        crate::ui::switcher::set_on_close(request_top_frame); // the name drops its plate
        STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_form(bar_form())).ok());
        update_app_name();
        if !FULLSCREEN.get() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        if cfg!(debug_assertions) {
            let strip_h = strip.bottom - strip.top;
            eprintln!(
                "{} top bar: on, {w}x{strip_h} px strip ({h} with effect room) at DPI {dpi}",
                log_time()
            );
        }
    }
    request_top_frame();
    request_frame(); // the dock: the island has gone, its room is free
    measure_top_ink();
    tick_widgets(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _)); // its widgets start (8.0c)
    Ok(())
}

/// Give the edge back, close the window, put the status items back in the island.
fn remove() {
    crate::ui::switcher::close();
    let bar = TOP.with(|t| t.borrow_mut().take());
    ON_TOP.set(false);
    TOP_LOOK.set(None);
    TOP_REGION.set(None);
    TOP_FX.with(|f| f.try_borrow_mut().map(|mut f| f.clear()).ok());
    STATUS.with(|s| {
        s.try_borrow_mut()
            .map(|mut s| s.set_form(status::Form::Island))
            .ok()
    });
    if let Some(bar) = bar {
        let hwnd = bar.hwnd;
        appbar::unregister(hwnd);
        drop(bar); // the renderer first: its composition target belongs to the window
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        if cfg!(debug_assertions) {
            eprintln!("{} top bar: off", log_time());
        }
    }
    TOP_HWND.store(0, Ordering::SeqCst);
    request_frame();
}

/// Closing the dock (WM_DESTROY / end of session): give the edge back now.
pub(super) fn release_top_bar() {
    remove();
}

/// Explorer restarted (TaskbarCreated): it forgot every appbar — claim the edge again.
pub(super) fn reclaim_top_bar() {
    let hwnd = TOP.with(|t| t.borrow().as_ref().map(|b| b.hwnd));
    if let Some(hwnd) = hwnd {
        appbar::register(hwnd);
        place_top();
    }
}

/// Reserve the strip (`HEIGHT` logical px at the bar's DPI) and put the window on it, reaching
/// `ROOM` further down. Returns the strip (physical px, screen) and the DPI.
fn reserve(hwnd: HWND) -> (RECT, u32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let px = (HEIGHT * dpi as f32 / 96.0).round() as i32;
    let strip = appbar::reserve_top(hwnd, px);
    let (w, h) = window_size(strip, dpi);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            strip.left,
            strip.top,
            w,
            h,
            SWP_NOACTIVATE,
        );
    }
    (strip, dpi)
}

/// The window's size (physical px): the strip, plus the effects' room under it.
fn window_size(strip: RECT, dpi: u32) -> (i32, i32) {
    let room = (ROOM * dpi as f32 / 96.0).round() as i32;
    (strip.right - strip.left, strip.bottom - strip.top + room)
}

/// Only the strip takes the mouse — plus, while a click effect plays, the box it draws in (as
/// on the dock: half a second). The rest of the window lets clicks through to the app under it.
/// The region clips drawing too. Set only when it changed (~1 ms each).
fn set_top_region(hwnd: HWND, strip: RECT, fx: Option<RECT>) {
    let local = RECT {
        left: 0,
        top: 0,
        right: strip.right - strip.left,
        bottom: strip.bottom - strip.top,
    };
    if TOP_REGION.replace(Some((local, fx))) == Some((local, fx)) {
        return;
    }
    unsafe {
        let region = CreateRectRgn(local.left, local.top, local.right, local.bottom);
        if let Some(r) = fx {
            let extra = CreateRectRgn(r.left, r.top, r.right, r.bottom);
            CombineRgn(Some(region), Some(region), Some(extra), RGN_OR);
            let _ = DeleteObject(extra.into());
        }
        // Windows owns the region from here on.
        SetWindowRgn(hwnd, Some(region), false);
    }
}

/// Place it again (another appbar moved, the screen or its scaling changed): re-size its
/// surface if the strip changed.
pub(super) fn place_top() {
    let changed = TOP.with(|t| {
        let mut t = t.try_borrow_mut().ok()?;
        let bar = t.as_mut()?;
        let (strip, dpi) = reserve(bar.hwnd);
        if bar.placed == Some((strip, dpi)) {
            return Some(false);
        }
        bar.placed = Some((strip, dpi));
        TOP_REGION.set(None);
        set_top_region(bar.hwnd, strip, None);
        let (w, h) = window_size(strip, dpi);
        if let Err(e) = bar.renderer.resize(w as u32, h as u32, dpi as f32) {
            eprintln!("top bar resize failed: {e}");
        }
        Some(true)
    });
    if changed == Some(true) {
        request_top_frame();
    }
}

/// A fullscreen app came (hide the bar: a game pays nothing for it) or went (show it again).
pub(super) fn top_fullscreen(now: bool) {
    let Some(hwnd) = TOP.with(|t| t.borrow().as_ref().map(|b| b.hwnd)) else {
        return;
    };
    unsafe {
        if now {
            let _ = ShowWindow(hwnd, SW_HIDE);
        } else {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            request_top_frame();
        }
    }
    if !now {
        // Its widgets paused behind the fullscreen app (even if the dock stays away): catch up.
        tick_widgets(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _));
    }
}

/// The bar is drawing or about to (the memory trim waits for it, see `trim_memory`).
pub(super) fn top_busy() -> bool {
    TOP_NEEDS_FRAME.get() || TOP_ANIMATING.get()
}

/// For the message loop: the bar's "ready for a frame" handle, while it wants one.
pub(super) fn top_waitable() -> Option<HANDLE> {
    if !(TOP_NEEDS_FRAME.get() || TOP_ANIMATING.get()) {
        return None;
    }
    TOP.with(|t| Some(t.try_borrow().ok()?.as_ref()?.renderer.frame_waitable()))
}

/// The dock's frame: if the look or theme it drew with isn't what the bar last drew with,
/// the bar draws again too (a fade between looks redraws it every frame of the fade).
pub(super) fn top_follow_look() {
    if !status_on_top() {
        return;
    }
    // (In its own colours: the dock flipping its ink over a light backdrop changes nothing here.)
    let now = Some(crate::render::ink::with_dark(TOP_DARK.get(), || {
        (top_style(), crate::theme::stamp())
    }));
    if TOP_LOOK.get() != now {
        request_top_frame();
    }
}

/// Draw the bar: its strip, then the status items at its right end — in its own colours: it
/// never floats over windows, so it goes by the wallpaper's top band, not by what's behind the
/// dock (user, 8.0b).
pub(super) fn render_top() {
    crate::render::ink::with_dark(TOP_DARK.get(), draw_top);
}

/// Judge the wallpaper's top band (the bar was made, or a setting — maybe the wallpaper —
/// changed): on a short-lived thread like the dock's measurements (the first read of a new
/// wallpaper asks the shell for a thumbnail, a few ms); the answer comes back as `TOP_INK_MSG`.
pub(super) fn measure_top_ink() {
    let Some(hwnd) = TOP.with(|t| t.borrow().as_ref().map(|b| b.hwnd)) else {
        return;
    };
    let target = hwnd.0 as isize;
    let _ = std::thread::Builder::new()
        .name("top ink".into())
        .stack_size(512 * 1024)
        .spawn(move || {
            let luminance =
                crate::shell::behind::wallpaper_top().map_or(-1.0, crate::render::ink::luminance);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(target as *mut _)),
                    TOP_INK_MSG,
                    WPARAM(luminance.to_bits() as usize),
                    LPARAM(0),
                );
            }
        });
}

/// `TOP_INK_MSG`: the wallpaper's top band was judged (`wparam` = luminance as f32 bits).
fn top_ink_measured(wparam: WPARAM) {
    let luminance = f32::from_bits(wparam.0 as u32);
    if luminance < 0.0 {
        return; // couldn't read it: keep what we have
    }
    let dark = crate::render::ink::decide_dark(TOP_DARK.get(), luminance);
    if TOP_DARK.replace(dark) != dark {
        request_top_frame();
    }
    if cfg!(debug_assertions) {
        let ink = if dark { "dark" } else { "light" };
        eprintln!(
            "{} top bar: wallpaper top {luminance:.2} → {ink} ink",
            log_time()
        );
    }
}

fn draw_top() {
    let now = Instant::now();
    let dt = match TOP_LAST_FRAME.get() {
        Some(last) if TOP_ANIMATING.get() => (now - last).as_secs_f32().min(1.0 / 30.0),
        _ => 1.0 / 60.0,
    };
    TOP_LAST_FRAME.set(Some(now));
    TOP_NEEDS_FRAME.set(false);
    let drawn = TOP.with(|t| {
        let t = t.try_borrow_mut().ok()?;
        let bar = t.as_ref()?;
        bar.renderer.frame_ready(); // the loop waited for this frame's signal
        STATUS.with(|s| {
            let mut status = s.try_borrow_mut().ok()?;
            let size = bar.renderer.size();
            status.set_surface(size);
            let mut moving = status.tick(dt);
            // The click effects: they stay where they started (nothing in the bar moves).
            moving |= TOP_FX.with(|f| f.try_borrow_mut().is_ok_and(|mut f| f.step(dt, |_| None)));
            // The strip is the top `HEIGHT` of the window; the rest is the effects' room.
            let strip = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: size.width,
                bottom: HEIGHT,
            };
            let style = top_style();
            TOP_LOOK.set(Some((style, crate::theme::stamp())));
            // The widgets (8.0c): ending just left of the status items, never over the centred
            // clock.
            let widgets_left = BAR_WIDGETS.with(|b| {
                let mut b = b.try_borrow_mut().ok()?;
                // Never over the centred clock, and the app name keeps its room.
                let floor = status
                    .centre_clock_right()
                    .map_or(crate::ui::appname::LEFT + NAME_ROOM, |r| r + 12.0);
                b.place(status.rect().left, floor, HEIGHT);
                moving |= b.tick(dt);
                b.leftmost()
            });
            // The app name's room: up to the widgets, the status items or the centred clock.
            let right_limit = widgets_left.map_or(status.leftmost(), |w| w.min(status.leftmost()));
            let name_room = crate::ui::appname::room(size.width, right_limit);
            Some((strip, style, moving, name_room))
        })
    });
    let Some((strip, style, moving, name_room)) = drawn else {
        request_top_frame(); // busy (re-entered): next time
        return;
    };
    let result = TOP.with(|t| {
        let mut t = t.try_borrow_mut().ok()?;
        let bar = t.as_mut()?;
        // The region (before this frame shows: it clips the drawing): the strip, plus the
        // effects' box while one plays.
        if let Some((placed, dpi)) = bar.placed {
            let k = dpi as f32 / 96.0;
            let fx = TOP_FX.with(|f| f.try_borrow().ok()?.bounds());
            let fx = fx.map(|r| RECT {
                left: (r.left * k).floor() as i32,
                top: (r.top * k).floor().max(0.0) as i32,
                right: (r.right * k).ceil() as i32,
                bottom: (r.bottom * k).ceil() as i32,
            });
            set_top_region(bar.hwnd, placed, fx);
        }
        // The blur under the strip (Acrylic / Mica), square-cornered, edge to edge.
        let shapes = [Some(strip), None, None];
        if let Err(e) = bar
            .renderer
            .set_backdrops(style.blur, style.blur_opacity, shapes, 0.0)
        {
            eprintln!("top bar backdrop failed: {e}");
        }
        Some(bar.renderer.draw_with(|dc, _| unsafe {
            let ink = crate::render::ink::ink(crate::theme::Role::Ink, 1.0);
            let brush = dc.CreateSolidColorBrush(&ink, None)?;
            crate::render::surface::paint_strip(dc, &brush, strip, style);
            APP_NAME.with(|a| {
                a.try_borrow_mut().map_or(Ok(()), |mut a| {
                    a.paint(dc, &brush, HEIGHT / 2.0, name_room, name_lit())
                })
            })?;
            STATUS.with(|s| s.try_borrow().map_or(Ok(()), |s| s.paint(dc)))?;
            BAR_WIDGETS.with(|b| {
                b.try_borrow_mut()
                    .map_or(Ok(()), |mut b| b.paint(dc, &brush))
            })?;
            TOP_FX.with(|f| f.try_borrow().map(|f| f.paint(dc)).ok());
            Ok(())
        }))
    });
    match result {
        Some(Ok(())) => {
            if TOP_ANIMATING.replace(moving) && !moving {
                arm_trim();
            }
        }
        Some(Err(e)) => eprintln!("top bar draw failed: {e}"),
        None => request_top_frame(),
    }
}

/// Hover-label keys of the bar's widgets: this + the widget's index.
pub(super) const WIDGET_KEY: &str = "topw:";
/// The bar's right-click entries (8.0c): Remove, and Add widget + i of `widgets::KNOWN`.
const CMD_TOP_REMOVE: u32 = 120;
const CMD_TOP_ADD: u32 = 130;

/// A click in the bar at `at`: its click effect — only if its switch is on (and the effect
/// level allows it).
fn play_bar_fx(at: Option<(f32, f32)>) {
    let Some(at) = at.filter(|_| FX_SWITCHES.get().1) else {
        return;
    };
    let played = TOP_FX.with(|f| {
        f.try_borrow_mut()
            .is_ok_and(|mut f| f.play(&crate::anim::fx::IMPACT, 0, at, BAR_FX))
    });
    if played {
        request_top_frame();
    }
}

/// End a widget drag (if one is on): save the new order if it changed, redraw.
fn finish_widget_drag() {
    let moved = BAR_WIDGETS.with(|b| b.try_borrow_mut().is_ok_and(|mut b| b.end_drag()));
    if moved {
        let items = BAR_WIDGETS.with(|b| b.try_borrow().map(|b| b.items()).unwrap_or_default());
        config::save_top_bar_widgets(&items);
    }
    request_top_frame();
}

/// Which of the bar's widgets is at (`x`, `y`), and `x` from its left edge.
fn top_widget(x: f32, y: f32) -> Option<(usize, f32)> {
    BAR_WIDGETS.with(|b| b.try_borrow().ok()?.hit(x, y))
}

/// Right-click on the bar: "Remove from top bar" (on widget `on`), "Add widget to top bar ▸",
/// "Task Manager", then the app menu. Changes are saved to the config (whose reload then
/// finds them the same: no second change). The menu opens downwards from the strip's bottom
/// edge under the mouse (`at` = its x), never over the strip.
fn top_menu(on: Option<usize>, at: POINT) {
    let menu = app_menu_with(|m| {
        if on.is_some() {
            m.item(CMD_TOP_REMOVE, "Remove from top bar");
        }
        // Greyed out when it wouldn't fit (user: adding past the room pushed the oldest out).
        let add = crate::ui::menu::Menu::new()?;
        for (i, (name, label)) in crate::widgets::KNOWN.iter().enumerate() {
            let fits = BAR_WIDGETS.with(|b| b.try_borrow().is_ok_and(|b| b.fits(name)));
            add.item_if(CMD_TOP_ADD + i as u32, label, fits);
        }
        m.submenu("Add widget to top bar", add);
        m.separator();
        task_manager_entry(m);
        Ok(())
    });
    let Ok(menu) = menu else {
        return;
    };
    let strip = TOP.with(|t| t.borrow().as_ref()?.placed.map(|(strip, _)| strip));
    let at = match strip {
        Some(strip) => POINT {
            x: at.x,
            y: strip.bottom,
        },
        None => at,
    };
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    run_app_menu(main, at, strip, menu, |picked| {
        let known = crate::widgets::KNOWN.len() as u32;
        let changed = match picked {
            CMD_TOP_REMOVE => on.is_some_and(|i| {
                BAR_WIDGETS.with(|b| b.try_borrow_mut().map(|mut b| b.remove(i)).is_ok())
            }),
            cmd if (CMD_TOP_ADD..CMD_TOP_ADD + known).contains(&cmd) => {
                let (name, _) = crate::widgets::KNOWN[(cmd - CMD_TOP_ADD) as usize];
                BAR_WIDGETS.with(|b| {
                    b.try_borrow_mut()
                        .map(|mut b| b.add(name, Instant::now()))
                        .is_ok()
                })
            }
            _ => return false, // not ours: the app menu's
        };
        if changed {
            let items = BAR_WIDGETS.with(|b| b.try_borrow().map(|b| b.items()).unwrap_or_default());
            config::save_top_bar_widgets(&items);
            request_top_frame();
            tick_widgets(main); // a new one reads right away
        }
        true
    });
}

/// The mouse at `lparam` (a client-area mouse message), in the bar's logical px.
fn top_point(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let (x, y) = mouse_px(lparam);
    let k = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    (x as f32 / k, y as f32 / k)
}

/// Which status part is at (`x`, `y`) in the bar.
fn top_part(x: f32, y: f32) -> Option<status::Part> {
    STATUS.with(|s| s.try_borrow().ok()?.hit(x, y))
}

/// The bar's window procedure: the status items' hover, clicks and scrolling (as on the
/// island, see wndproc.rs), the right-click menu, and its appbar duties.
extern "system" fn top_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            appbar::CALLBACK_MSG => {
                match wparam.0 as u32 {
                    ABN_POSCHANGED => place_top(),
                    ABN_FULLSCREENAPP => {
                        check_fullscreen(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _))
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                place_top();
                LRESULT(0)
            }
            WM_WINDOWPOSCHANGED => {
                let flags = (*(lparam.0 as *const WINDOWPOS)).flags;
                let unmoved = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER;
                if !flags.contains(unmoved) {
                    appbar::notify_moved(hwnd);
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_ACTIVATE => {
                appbar::notify_activated(hwnd);
                let activated = wparam.0 & 0xFFFF != WA_INACTIVE as usize;
                if activated && !MENU_OPEN.get() {
                    let _ = PostMessageW(Some(hwnd), TOP_FOCUS_MSG, WPARAM(0), LPARAM(0));
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            TOP_INK_MSG => {
                top_ink_measured(wparam);
                LRESULT(0)
            }
            TOP_FIT_MSG => {
                let hidden = BAR_WIDGETS.with(|b| b.try_borrow().map(|b| b.hidden()).unwrap_or(0));
                LRESULT(hidden as isize + 1)
            }
            // The capture was taken away mid-drag (a window popped up, Alt+Tab): drop it where
            // it is.
            WM_CAPTURECHANGED => {
                PRESSED_WIDGET.set(None);
                finish_widget_drag();
                LRESULT(0)
            }
            TOP_FOCUS_MSG => {
                if GetForegroundWindow() == hwnd && !MENU_OPEN.get() {
                    winops::hand_focus_away(&[]);
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if !TOP_TRACKING.get() {
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TOP_TRACKING.set(TrackMouseEvent(&mut tme).is_ok());
                }
                let (x, y) = top_point(hwnd, lparam);
                // Pressed on a widget and moved past Windows' drag threshold: drag it to
                // another place in the row (user, 8.0c).
                if let Some(i) = PRESSED_WIDGET.get()
                    && wparam.0 & MK_LBUTTON != 0
                {
                    let started = BAR_WIDGETS.with(|b| {
                        b.try_borrow_mut().is_ok_and(|mut b| {
                            b.dragging()
                                || (past_drag_threshold(lparam)
                                    && b.begin_drag(i, PRESSED_AT_X.get()))
                        })
                    });
                    if started {
                        preview::hide();
                        BAR_WIDGETS.with(|b| b.try_borrow_mut().map(|mut b| b.drag_to(x)).ok());
                        request_top_frame();
                        return LRESULT(0);
                    }
                }
                let part = top_part(x, y);
                let changed = STATUS.with(|s| {
                    s.try_borrow_mut()
                        .is_ok_and(|mut s| s.set_hover(part) | s.set_pointer(Some((x, y))))
                });
                // A widget of the bar's (8.0c): its highlight and its label.
                let widget = top_widget(x, y).map(|(i, _)| i);
                let lit =
                    BAR_WIDGETS.with(|b| b.try_borrow_mut().is_ok_and(|mut b| b.set_hover(widget)));
                if changed || lit {
                    request_top_frame();
                }
                // On the battery, the speaker or a privacy icon: its label, under the bar.
                let label = STATUS.with(|s| {
                    let s = s.try_borrow().ok()?;
                    if s.on_battery(x, y) {
                        Some(BATTERY_KEY.to_owned())
                    } else if s.on_speaker(x, y) {
                        Some(SPEAKER_KEY.to_owned())
                    } else {
                        s.privacy_at(x, y).map(|p| privacy_key(p).to_owned())
                    }
                });
                let label = label.or_else(|| widget.map(|i| format!("{WIDGET_KEY}{i}")));
                set_pointer_or(None, label.as_deref());
                // Resting here brings an away dock up, as the bottom edge does (user).
                mouse_on_top_bar(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _));
                // The app name: a plate under the mouse, it's a button (8.0f).
                let hot = on_name(x, y);
                if NAME_HOT.replace(hot) != hot {
                    request_top_frame();
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                TOP_TRACKING.set(false);
                let changed = STATUS.with(|s| {
                    s.try_borrow_mut()
                        .is_ok_and(|mut s| s.set_hover(None) | s.set_pointer(None))
                });
                let unlit =
                    BAR_WIDGETS.with(|b| b.try_borrow_mut().is_ok_and(|mut b| b.set_hover(None)));
                if changed || unlit {
                    request_top_frame();
                }
                if PRESSED_STATUS.get().is_none() {
                    release_squash();
                }
                if NAME_HOT.replace(false) {
                    request_top_frame();
                }
                set_pointer_or(None, None);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                preview::hide();
                let (x, y) = top_point(hwnd, lparam);
                // The app name opens / closes the switcher on release; anything else closes it.
                let name = on_name(x, y);
                PRESSED_NAME.set(name);
                if !name {
                    crate::ui::switcher::close();
                }
                let widget = top_widget(x, y).map(|(i, _)| i);
                PRESSED_WIDGET.set(widget);
                if widget.is_some() {
                    // Keep getting the mouse while the button is down: a drag may leave the bar.
                    PRESS_AT.set(mouse_px(lparam));
                    PRESSED_AT_X.set(x);
                    SetCapture(hwnd);
                }
                if let Some(part) = top_part(x, y) {
                    PRESSED_STATUS.set(Some(part));
                    TRAY_WAS_OPEN.set(tray::flyout_open());
                    press_squash(None, Some(part));
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                release_squash();
                if PRESSED_NAME.take() {
                    let (x, y) = top_point(hwnd, lparam);
                    if on_name(x, y) && mouse_over(hwnd) {
                        toggle_switcher(hwnd);
                    }
                    return LRESULT(0);
                }
                // A widget dragged to a new place: drop it there (and save the order).
                if BAR_WIDGETS.with(|b| b.try_borrow().is_ok_and(|b| b.dragging())) {
                    PRESSED_WIDGET.set(None);
                    let _ = ReleaseCapture(); // (WM_CAPTURECHANGED finds the drag already over)
                    finish_widget_drag();
                    return LRESULT(0);
                }
                // A widget of the bar's (8.0c): what a click on its dock tile does.
                if let Some(i) = PRESSED_WIDGET.take() {
                    let _ = ReleaseCapture();
                    let (x, y) = top_point(hwnd, lparam);
                    let at = top_widget(x, y).filter(|&(j, _)| j == i && mouse_over(hwnd));
                    if let Some((_, dx)) = at {
                        play_bar_fx(BAR_WIDGETS.with(|b| b.try_borrow().ok()?.centre(i)));
                        let action = BAR_WIDGETS.with(|b| b.try_borrow().ok()?.click(i, dx));
                        match action {
                            // The volume widget (A.1): the mixer, under it.
                            Some(winops::Action::Mixer) => open_mixer(&format!("{WIDGET_KEY}{i}")),
                            Some(action) => winops::perform(action),
                            None => {}
                        }
                        request_top_frame();
                        preview::refresh(); // its label shows the new state (muted, ...)
                    }
                    return LRESULT(0);
                }
                let Some(pressed) = PRESSED_STATUS.take() else {
                    return LRESULT(0);
                };
                let (x, y) = top_point(hwnd, lparam);
                if top_part(x, y) != Some(pressed) || !mouse_over(hwnd) {
                    return LRESULT(0);
                }
                // As on the island (wndproc.rs), with the bar's click effect.
                play_bar_fx(STATUS.with(|s| Some(s.try_borrow().ok()?.fx_spot(pressed, x))));
                let sensor = STATUS.with(|s| s.try_borrow().ok()?.privacy_at(x, y));
                if let Some(sensor) = sensor
                    && pressed == status::Part::Quick
                {
                    winops::launch(sensor.settings(), "");
                    return LRESULT(0);
                }
                match pressed {
                    status::Part::Tray => {
                        // The flyout hangs under the bar, its right edge under our `^`'s
                        // group, 8 px below.
                        let mut r = RECT::default();
                        let _ = GetWindowRect(hwnd, &mut r);
                        let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                        let right = STATUS
                            .with(|s| Some(s.try_borrow().ok()?.rect().right))
                            .map_or(r.right, |right| r.left + (right * k) as i32);
                        let place = tray::Place::Below {
                            top: r.bottom + (8.0 * k) as i32,
                            right,
                        };
                        tray::toggle(TRAY_WAS_OPEN.get(), place);
                    }
                    status::Part::Clock => winops::press_keys(&[VK_LWIN, VK_N]),
                    status::Part::Quick => winops::press_keys(&[VK_LWIN, VK_A]),
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let notches = wheel_notches(wparam);
                if notches == 0 {
                    return LRESULT(0);
                }
                // Screen coordinates in this message: into the bar's logical px.
                let (sx, sy) = mouse_px(lparam);
                let mut p = POINT { x: sx, y: sy };
                let _ = ScreenToClient(hwnd, &mut p);
                let k = GetDpiForWindow(hwnd) as f32 / 96.0;
                let (x, y) = (p.x as f32 / k, p.y as f32 / k);
                if STATUS.with(|s| s.try_borrow().is_ok_and(|s| s.on_speaker(x, y))) {
                    status::quick::step_volume(notches);
                    preview::refresh(); // its label follows: "Volume 46%"
                } else if let Some((i, _)) = top_widget(x, y) {
                    // A widget that takes the wheel (volume, brightness).
                    let used = BAR_WIDGETS
                        .with(|b| b.try_borrow_mut().is_ok_and(|mut b| b.scroll(i, notches)));
                    if used {
                        request_top_frame();
                        preview::refresh();
                    }
                }
                LRESULT(0)
            }
            // Right-click on the bar: Add widget / Remove (8.0c), and the app menu.
            WM_RBUTTONUP => {
                preview::hide();
                crate::ui::switcher::close();
                let (x, y) = top_point(hwnd, lparam);
                let on = top_widget(x, y).map(|(i, _)| i);
                let mut at = POINT::default();
                let _ = GetCursorPos(&mut at);
                top_menu(on, at);
                LRESULT(0)
            }
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    appbar::unregister(hwnd);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

// Kiradock — a magnifying dock replacing the Windows taskbar: pinned + running apps; click to
// launch / focus / minimize / cycle. The bar reserves the bottom edge, moves the real taskbar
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

mod anim; // src/anim.rs
mod appbar; // src/appbar.rs
mod config; // src/config.rs
mod debug_overlay; // src/debug_overlay.rs
mod dock; // src/dock.rs
mod edge_guard; // src/edge_guard.rs
mod fx; // src/fx.rs
mod icons; // src/icons.rs
mod pins; // src/pins.rs
mod render; // src/render.rs
mod taskbar; // src/taskbar.rs
mod tracker; // src/tracker.rs
mod watchdog; // src/watchdog.rs
mod winops; // src/winops.rs

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dock::{Change, Dock};
use render::Renderer;
use tracker::Tracker;
use windows::Win32::Foundation::{
    HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, SetWindowRgn};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, INFINITE, TerminateProcess};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::Shell::ABN_POSCHANGED;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

/// Gap above and below the bar inside the reserved strip (logical pixels). Bar height and
/// headroom live in dock.rs.
const GAP: i32 = 4;

// The window procedure is a plain function Windows calls, so it can't receive our state as an
// argument. Thread-locals are the simple way to share it: only the UI thread touches them.
// `RefCell`/`Cell` allow changing them at runtime (borrowing is checked by Rust).
thread_local! {
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static TRACKER: RefCell<Option<Tracker>> = const { RefCell::new(None) };
    static DOCK: RefCell<Dock> = RefCell::new(Dock::default());
    /// Guards against re-entering layout: talking to the shell can deliver messages to us
    /// while we're still in the middle of positioning.
    static IN_LAYOUT: Cell<bool> = const { Cell::new(false) };
    /// Where the bar was last placed (x, y, width, height, dpi), to skip no-op relayouts.
    static LAST_PLACEMENT: Cell<(i32, i32, i32, i32, u32)> = const { Cell::new((0, 0, 0, 0, 0)) };
    /// We asked Windows for a WM_MOUSELEAVE (it's one-shot: re-ask after each one).
    static TRACKING_MOUSE: Cell<bool> = const { Cell::new(false) };
    /// Icon the left button went down on; the click only counts if it comes up on the same one.
    static PRESSED: Cell<Option<usize>> = const { Cell::new(None) };
    /// The window region last set (physical px), to skip setting an identical one.
    static LAST_REGION: Cell<Option<RECT>> = const { Cell::new(None) };
    /// Something changed: draw a frame at the next opportunity.
    static NEEDS_FRAME: Cell<bool> = const { Cell::new(false) };
    /// An animation is running: keep drawing a frame per screen refresh until it settles.
    static ANIMATING: Cell<bool> = const { Cell::new(false) };
    /// When the previous frame was drawn (to know how far to advance animations).
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// A RESCAN_MSG is already on its way (many window events coalesce into one re-scan).
    static RESCAN_PENDING: Cell<bool> = const { Cell::new(false) };
    /// Debug builds: frames drawn in the current burst, and when the burst began.
    static BURST: Cell<(u32, Option<Instant>)> = const { Cell::new((0, None)) };
}

/// Our window handle, readable from the Ctrl+C handler (which runs on another thread).
/// Window handles aren't thread-safe types in Rust, so we store the raw number.
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

/// Set once WM_DESTROY has finished cleaning up (the console handler waits for it).
static CLEANED_UP: AtomicBool = AtomicBool::new(false);

/// ID of the "TaskbarCreated" message, which Explorer broadcasts when it (re)starts.
/// Registered messages get their number at runtime, so it can't be a `const`.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// ID of the "SHELLHOOK" message: a window was created/destroyed/activated/retitled...
static SHELL_HOOK: AtomicU32 = AtomicU32::new(0);
/// `hover_trail` from the config (re-combined with the Windows animation setting when that
/// changes).
static TRAIL_SETTING: AtomicBool = AtomicBool::new(true);

/// Windows' "Animation effects" switch (Settings → Accessibility → Visual effects). Off =
/// the user asked for less motion: decorative effects stay off (PROJECT_SCOPE §8).
fn animations_enabled() -> bool {
    let mut on = BOOL(1);
    unsafe {
        // Fills `on`; if the call fails we keep "on" (the Windows default).
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut on as *mut BOOL as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    on.as_bool()
}

/// "The mouse left the window" (asked for with `TrackMouseEvent`). It's defined in the
/// windows crate's UI::Controls module, which we don't otherwise need, so spelled out here.
/// (Careful in `match`: an unknown name there silently becomes a catch-all variable.)
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Mouse-message wparam flag: Shift was held (from the SystemServices module, not otherwise
/// needed).
const MK_SHIFT: usize = 0x0004;

/// Posted to ourselves: re-scan the windows (see `on_window_event`).
const RESCAN_MSG: u32 = WM_APP + 5;

/// While a frame is wanted, wait at most this long for the swap chain's "ready" signal
/// before drawing anyway (see the frame loop).
const FRAME_WAIT_MS: u32 = 100;

/// Posted to ourselves to re-layout once a paint that blocked the resize has finished.
const RELAYOUT_LATER_MSG: u32 = WM_APP + 3;

/// Timer ID for `--test-panic`.
#[cfg(debug_assertions)]
const TEST_PANIC_TIMER: usize = 1;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
    // Default: hide the taskbar completely. Auto-hide alone lets Windows pop the taskbar up
    // over the dock whenever it gets focus (closing Search/Start, closing the last window) —
    // found in 1.9; user chose hide-completely as the default, now that 1.4's crash safety
    // brings the taskbar back if we die.
    let mode = if args.iter().any(|a| a == "--auto-hide-taskbar") {
        taskbar::Mode::AutoHide
    } else {
        taskbar::Mode::Hidden
    };

    // If any Rust code panics (on any thread): put the taskbar back, release our screen edge,
    // let the default hook print the error (`take_hook` hands it to us), then end the process.
    //
    // Why end it ourselves: a panic inside `wndproc` can't unwind into Windows, so Rust would
    // abort — and an aborted process is held frozen by Windows Error Reporting for several
    // seconds (dead bar stuck on screen). `TerminateProcess` exits at once and skips DLL
    // shutdown code, which can't hang. 101 is Rust's usual "panicked" exit code.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        taskbar::restore();
        let raw = MAIN_HWND.load(Ordering::SeqCst);
        if raw != 0 {
            appbar::unregister(HWND(raw as *mut _));
        }
        default_hook(info);
        unsafe {
            let _ = TerminateProcess(GetCurrentProcess(), 101);
        }
    }));
    // Safety net for crashes a panic hook can't see (killed, access violation...). Started
    // before we touch the taskbar, so there's no window where we've changed it unguarded.
    watchdog::spawn();

    unsafe {
        // The shell's icon APIs are COM objects, which need COM set up on this thread.
        // "Apartment threaded" = the usual mode for a UI thread.
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;

        // Handle DPI scaling ourselves, per monitor (otherwise Windows blurs us on high-DPI).
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;

        let instance = GetModuleHandleW(None)?;
        let class_name = w!("KiradockBar");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default() // no background brush: the GPU draws everything
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }

        // A dock-style window:
        //  WS_POPUP                  no title bar or borders
        //  WS_EX_NOREDIRECTIONBITMAP no classic window surface; DirectComposition provides it
        //  WS_EX_TOOLWINDOW          doesn't appear in Alt+Tab or the taskbar
        //  WS_EX_TOPMOST             stays above normal windows
        //  WS_EX_NOACTIVATE          clicking it doesn't steal focus from your app
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class_name,
            w!("Kiradock"),
            WS_POPUP,
            0,
            0,
            0,
            0, // real size is set by `layout`
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        MAIN_HWND.store(hwnd.0 as isize, Ordering::SeqCst);

        // Ctrl+C / closing the console: close the window properly so the edge reservation is
        // released, instead of being killed mid-way.
        SetConsoleCtrlHandler(Some(on_console_ctrl), true)?;

        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::SeqCst,
        );

        // Move the real taskbar aside *before* claiming the edge, so our first layout already
        // gets the bottom of the screen. (If it settles later, ABN_POSCHANGED re-lays us out.)
        taskbar::take_over(mode);
        // Auto-hide mode: block the taskbar's edge reveal (see edge_guard.rs). Hidden mode
        // doesn't need it — there's nothing left to reveal.
        if mode == taskbar::Mode::AutoHide
            && let Err(e) = edge_guard::create(hwnd)
        {
            eprintln!("edge guard failed ({e}); taskbar may pop up at the screen edge");
        }

        if !appbar::register(hwnd) {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
            return Err(windows::core::Error::from_thread());
        }

        // Pins and open apps first: the bar's width depends on how many there are.
        let config = config::load_or_create();
        SHELL_HOOK.store(tracker::shell_hook_msg(), Ordering::SeqCst);
        let tracker = Tracker::new(hwnd);
        watch_window_changes();
        DOCK.with(|d| {
            let mut dock = d.borrow_mut();
            dock.set_pins(config.pinned);
            dock.set_magnification(config.dock.magnification);
            TRAIL_SETTING.store(config.dock.hover_trail, Ordering::SeqCst);
            dock.set_trail(config.dock.hover_trail && animations_enabled());
            dock.update(&tracker);
        });

        // Reserve the edge, place the bar, then create the renderer and draw once.
        let dpi = GetDpiForWindow(hwnd);
        let (width, height, _) = layout(hwnd, dpi)?;
        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32)?;
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));
        request_frame();

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // The overlay is a dev tool, so failing to create it shouldn't stop the dock.
        if args.iter().any(|a| a == "--debug-windows") {
            match debug_overlay::create() {
                Ok(()) => debug_overlay::update(&tracker),
                Err(e) => eprintln!("debug overlay failed: {e}"),
            }
        }
        TRACKER.with(|t| *t.borrow_mut() = Some(tracker));
        #[cfg(debug_assertions)]
        if args.iter().any(|a| a == "--test-panic") {
            SetTimer(Some(hwnd), TEST_PANIC_TIMER, 2000, None);
        }
        println!(
            "Kiradock bar up: {width}x{height}px at DPI {dpi}, taskbar {mode:?}. Right-click or Ctrl+C to quit."
        );

        // The loop: handle messages; draw frames only when something changed or is animating.
        //
        // `MsgWaitForMultipleObjectsEx` sleeps until a message arrives — or, while there's
        // something to draw, until the swap chain's waitable object says "ready for the next
        // frame" (about once per screen refresh). Idle = no handle to wait on = we just sleep
        // until the next message: zero frames, ~0% CPU.
        let mut msg = MSG::default();
        loop {
            let want_frame = NEEDS_FRAME.get() || ANIMATING.get();
            let waitable =
                RENDERER.with(|r| r.try_borrow().ok()?.as_ref().map(Renderer::frame_waitable));
            let handles: Vec<HANDLE> = waitable.filter(|_| want_frame).into_iter().collect();
            let woke = MsgWaitForMultipleObjectsEx(
                Some(&handles),
                if handles.is_empty() {
                    INFINITE
                } else {
                    FRAME_WAIT_MS
                },
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            // Safety net (found in 2.4): now and then the swap chain's "ready" signal never
            // came after an idle spell, so a requested frame was never drawn — e.g. the dock
            // stayed magnified after the mouse left. If it hasn't come within FRAME_WAIT_MS,
            // draw anyway (at worst Present waits for one screen refresh).
            let timed_out = woke == WAIT_TIMEOUT;
            if timed_out && cfg!(debug_assertions) {
                eprintln!(
                    "frame: swap chain didn't signal ready in {FRAME_WAIT_MS} ms; drawing anyway"
                );
            }
            if !handles.is_empty() && (woke == WAIT_OBJECT_0 || timed_out) {
                render_frame();
                continue;
            }
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    exit_now();
                }
                let _ = TranslateMessage(&msg);
                let started = Instant::now();
                DispatchMessageW(&msg);
                // Debug builds: a slow message means a frozen dock (no hover, no clicks)
                // for that long — log which one, to find what blocked.
                let took = started.elapsed();
                if cfg!(debug_assertions) && took > Duration::from_millis(50) {
                    eprintln!(
                        "{} slow message 0x{:04X}: {took:?}",
                        log_time(),
                        msg.message
                    );
                }
            }
        }
    }
}

/// End the process at once, skipping Windows' process teardown. Only called once WM_DESTROY
/// has done all our cleanup (screen edge and taskbar given back, GPU objects released).
///
/// Why: measured in 2.2, the process took ~9 s to disappear *after* `main` was done — DLL
/// shutdown code (graphics driver, shell extensions) we don't control. The user saw nothing
/// (the bar was gone, the taskbar back), but an invisible dock lingering that long would
/// overlap a restart. The panic hook ends the process the same way. `-> !` = never returns.
fn exit_now() -> ! {
    use std::io::Write; // brings `flush` into scope
    let _ = std::io::stdout().flush(); // `println!` output may still be buffered
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
    std::process::exit(0) // not reached; satisfies the "never returns" type
}

/// Reserve the bottom strip (bar + gap above and below) and place our window over it.
///
/// The window is deliberately bigger than the strip we reserve (1.9 spike, option "one tall
/// window"): full monitor width, and `HEADROOM` taller than the bar, so magnified icons can
/// grow up and out without being cut off. Only the strip is reserved — the AppBar API takes
/// whatever rectangle we give it, regardless of our window's real size — so maximized windows
/// still stop at the strip. The extra area is transparent, and the window region (set in
/// `update_region`, after each frame) makes it click-through.
///
/// A fixed-size window also means opening/closing apps never resizes the GPU surface.
/// Returns the window size in physical pixels, and whether its placement changed.
fn layout(hwnd: HWND, dpi: u32) -> Result<(i32, i32, bool)> {
    let scale = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
    let bar_height = scale(dock::BAR_HEIGHT);
    let gap = scale(GAP as f32);

    let strip = appbar::reserve_bottom(hwnd, bar_height + 2 * gap);
    let bar_bottom = strip.bottom - gap;
    let height = bar_height + scale(dock::HEADROOM);
    let (x, y, width) = (strip.left, bar_bottom - height, strip.right - strip.left);
    let moved = LAST_PLACEMENT.replace((x, y, width, height, dpi)) != (x, y, width, height, dpi);
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )?;
    }
    if moved {
        LAST_REGION.set(None); // force the region to be re-set
    }
    // The guard fills the gap under the bar, full width, down to the screen edge.
    edge_guard::place(RECT {
        top: bar_bottom,
        ..strip
    });
    Ok((width, height, moved))
}

/// Re-run layout after something changed (taskbar moved, resolution or scaling changed,
/// apps opened/closed). If the bar's placement changed, resize the surface and redraw.
/// Returns whether it did.
///
/// The no-change check matters: Explorer sends a burst of ABN_POSCHANGED while the taskbar
/// animates (e.g. right after we switch on auto-hide), and redrawing for each one showed up
/// as idle CPU.
fn relayout(hwnd: HWND, dpi: u32) -> bool {
    if IN_LAYOUT.get() {
        return false;
    }
    IN_LAYOUT.set(true);
    let redrawn = match layout(hwnd, dpi) {
        Ok((_, _, false)) => false, // same place, same size: nothing to do
        Ok((width, height, true)) => {
            // Borrow the renderer only after layout is done (it can trigger nested messages).
            // If it's busy (we were re-entered mid-paint), forget the placement and retry
            // once the paint is over.
            let resized = RENDERER.with(|r| {
                let Ok(mut r) = r.try_borrow_mut() else {
                    return false;
                };
                if let Some(renderer) = r.as_mut()
                    && let Err(e) = renderer.resize(width as u32, height as u32, dpi as f32)
                {
                    eprintln!("resize failed: {e}");
                }
                true
            });
            if resized {
                request_frame();
            } else {
                LAST_PLACEMENT.set((0, 0, 0, 0, 0));
                unsafe {
                    let _ = PostMessageW(Some(hwnd), RELAYOUT_LATER_MSG, WPARAM(0), LPARAM(0));
                }
            }
            resized
        }
        Err(e) => {
            eprintln!("layout failed: {e}");
            false
        }
    };
    IN_LAYOUT.set(false);
    redrawn
}

/// The mouse's x in logical px from our window's left edge. `lparam` of a mouse message holds
/// the position in physical pixels relative to the window: x in the low 16 bits (signed).
fn mouse_x(hwnd: HWND, lparam: LPARAM) -> f32 {
    let x_physical = (lparam.0 & 0xFFFF) as i16 as f32;
    let dpi = unsafe { GetDpiForWindow(hwnd) } as f32;
    x_physical * 96.0 / dpi
}

/// Which icon is under the mouse?
fn icon_at(hwnd: HWND, lparam: LPARAM) -> Option<usize> {
    let x = mouse_x(hwnd, lparam);
    // `try_borrow`: if we got here re-entrantly while the dock is busy, just say "nothing".
    DOCK.with(|d| d.try_borrow().ok()?.hit_test(x))
}

/// Ask Windows for one WM_MOUSELEAVE when the mouse leaves our window (it's one-shot).
fn track_mouse_leave(hwnd: HWND) {
    let mut tme = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    TRACKING_MOUSE.set(unsafe { TrackMouseEvent(&mut tme) }.is_ok());
}

/// Is the mouse over our window's clickable part right now? (`WindowFromPoint` respects the
/// window region, so the click-through headroom doesn't count.)
fn mouse_over(hwnd: HWND) -> bool {
    let mut pos = POINT::default();
    unsafe { GetCursorPos(&mut pos).is_ok() && WindowFromPoint(pos) == hwnd }
}

/// Wall-clock time of day (UTC) as `hh:mm:ss.mmm`, for debug logs — so a log line can be
/// matched to "I clicked at about ...".
pub fn log_time() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let s = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        s / 3600 % 24,
        s / 60 % 60,
        s % 60,
        ms % 1000
    )
}

/// Some windows become dock-worthy *without* a shell-hook event: Store apps start cloaked
/// (hidden by the compositor) for ~250 ms and uncloak silently; Firefox's cold start shows a
/// placeholder window before the real one (found in 2.4: Firefox's pill appeared only when
/// some unrelated event happened). So also watch, system-wide, for windows being shown,
/// retitled, cloaked or uncloaked — out-of-context WinEvent hooks, delivered to this thread
/// through the message loop. Not fatal if it fails: shell events still cover most cases.
fn watch_window_changes() {
    let events = [
        (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
        (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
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
unsafe extern "system" fn on_window_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Whole top-level windows only, not parts inside them (buttons, text, ...).
    if id_object != OBJID_WINDOW.0 || id_child != CHILDID_SELF as i32 {
        return;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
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

/// Ask for a re-scan soon; any number of requests before it runs cost one re-scan.
fn request_rescan() {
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
fn resync() -> bool {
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

/// Tell the dock where the mouse is (`None` = it left): drives magnification and hover.
fn set_pointer(x: Option<f32>) {
    let changed = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.set_pointer(x)));
    if changed {
        request_frame();
    }
}

/// Something visible changed: draw a frame at the next screen refresh. (Cheap — just a flag;
/// many changes in one go still cost one frame. Safe to call from anywhere, even re-entrantly.)
fn request_frame() {
    NEEDS_FRAME.set(true);
}

/// Advance animations and draw one frame. Called only from the message loop, so nothing else
/// is borrowed here (painting may still re-enter `wndproc` via icon loading — those handlers
/// use `try_borrow` and treat "busy" as "skip").
fn render_frame() {
    let now = Instant::now();
    // Time since the previous frame, while animating. After idle there's no previous frame
    // worth measuring from, so assume one 60 Hz frame. Capped so a hiccup (or waking from
    // sleep) doesn't fling animations forward.
    let dt = match LAST_FRAME.get() {
        Some(last) if ANIMATING.get() => (now - last).as_secs_f32().min(1.0 / 30.0),
        _ => 1.0 / 60.0,
    };
    LAST_FRAME.set(Some(now));
    NEEDS_FRAME.set(false);

    let drawn = RENDERER.with(|r| {
        let r = r.try_borrow().ok()?;
        let renderer = r.as_ref()?;
        DOCK.with(|d| {
            let mut dock = d.try_borrow_mut().ok()?;
            dock.set_surface(renderer.size());
            let moving = dock.tick(dt);
            // The region clips drawing too, so set it *before* this frame goes on screen:
            // otherwise a growing icon would be cut off for one frame.
            update_region(&dock);
            Some((renderer.draw_with(|dc, _| dock.paint(dc)), moving))
        })
    });
    match drawn {
        Some((Ok(()), moving)) => {
            let was = ANIMATING.replace(moving);
            if cfg!(debug_assertions) {
                count_frame(was, moving, now);
            }
        }
        Some((Err(e), _)) => eprintln!("draw failed: {e}"),
        None => request_frame(), // busy (re-entered): try again next frame
    }
}

/// Debug builds: print how many frames each burst of animation took, to prove the loop goes
/// idle again (no message = no frames).
fn count_frame(was_animating: bool, animating: bool, now: Instant) {
    let (mut frames, mut start) = BURST.get();
    if !was_animating {
        (frames, start) = (0, Some(now));
    }
    frames += 1;
    if !animating && frames > 1 {
        let ms = start.map_or(0, |s| now.duration_since(s).as_millis());
        eprintln!("anim: {frames} frames in {ms} ms, now idle");
    }
    BURST.set((frames, start));
}

/// Make only the dock's "hot" part (see `Dock::hot_rect`) take mouse input; the rest of our
/// tall window lets clicks through to whatever is behind it.
///
/// A window region is a shape Windows uses for hit-testing — and it also clips what
/// DirectComposition shows of us. Regions are in physical pixels relative to the window. Once
/// set, Windows owns the region object (we must not delete it). Setting one costs ~1.3 ms, so
/// we skip it when nothing changed (most frames).
fn update_region(dock: &Dock) {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let r = dock.hot_rect();
    // Round outwards, so the region never clips the antialiased edge of what we draw.
    let rect = RECT {
        left: (r.left * scale).floor() as i32,
        top: (r.top * scale).floor() as i32,
        right: (r.right * scale).ceil() as i32,
        bottom: (r.bottom * scale).ceil() as i32,
    };
    if LAST_REGION.replace(Some(rect)) == Some(rect) {
        return;
    }
    let started = Instant::now();
    unsafe {
        let region = CreateRectRgn(rect.left, rect.top, rect.right, rect.bottom);
        // `false` = don't repaint: DirectComposition draws us, not WM_PAINT.
        SetWindowRgn(hwnd, Some(region), false);
    }
    if cfg!(debug_assertions) && std::env::var_os("KIRADOCK_LOG_REGION").is_some() {
        eprintln!("region: {rect:?} in {:?}", started.elapsed());
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Explorer restarted: the new taskbar starts visible and has forgotten every
            // appbar, so claim our edge again and re-apply auto-hide / hide.
            m if m != 0 && m == TASKBAR_CREATED.load(Ordering::SeqCst) => {
                println!("Explorer restarted; re-applying.");
                taskbar::apply();
                appbar::register(hwnd);
                relayout(hwnd, GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            // The shell says something changed on our edge (e.g. the taskbar moved/resized).
            appbar::CALLBACK_MSG => {
                if wparam.0 as u32 == ABN_POSCHANGED {
                    relayout(hwnd, GetDpiForWindow(hwnd));
                }
                LRESULT(0)
            }
            // A system setting changed — maybe "Animation effects" (Settings → Accessibility →
            // Visual effects). Cheap to re-check whatever it was.
            WM_SETTINGCHANGE => {
                let on = TRAIL_SETTING.load(Ordering::SeqCst) && animations_enabled();
                DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.set_trail(on)).ok());
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // Screen resolution changed.
            WM_DISPLAYCHANGE => {
                relayout(hwnd, GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            // Scaling changed (Settings → Display → Scale). New DPI = low 16 bits of wparam.
            WM_DPICHANGED => {
                relayout(hwnd, (wparam.0 & 0xFFFF) as u32);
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
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // A window was created/destroyed/activated/retitled: re-scan, redraw if changed.
            m if m != 0 && m == SHELL_HOOK.load(Ordering::SeqCst) => {
                // Busy further up the stack (we were re-entered)? Handle this event again
                // once that's done, rather than panicking on a double borrow.
                if !resync() {
                    let _ = PostMessageW(Some(hwnd), msg, wparam, lparam);
                }
                LRESULT(0)
            }
            // `--test-panic`: crash on purpose to test the restore paths (debug builds only;
            // `#[cfg]` removes this match arm from release builds entirely).
            #[cfg(debug_assertions)]
            WM_TIMER if wparam.0 == TEST_PANIC_TIMER => panic!("--test-panic"),
            // Mouse over the dock: magnify around it (or highlight the icon under it).
            WM_MOUSEMOVE => {
                if !TRACKING_MOUSE.get() {
                    track_mouse_leave(hwnd);
                }
                set_pointer(Some(mouse_x(hwnd, lparam)));
                LRESULT(0)
            }
            // Also sent when the region shrinks away from under a still mouse.
            WM_MOUSELEAVE => {
                TRACKING_MOUSE.set(false);
                // Windows also sends this when our window region changes (magnify on/off)
                // with the mouse still on the dock — seen in 2.4 as bursts of false "left"
                // events. If the mouse is in fact still over us, keep tracking instead.
                if mouse_over(hwnd) {
                    track_mouse_leave(hwnd);
                    return LRESULT(0);
                }
                PRESSED.set(None);
                set_pointer(None);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                PRESSED.set(icon_at(hwnd, lparam));
                LRESULT(0)
            }
            // Act on release, like the Windows taskbar (lets you change your mind by
            // dragging off the icon before letting go).
            WM_LBUTTONUP => {
                // Decide on fresh facts: re-scan windows and focus first. Focus is otherwise
                // only re-read on shell events; if one was missed, a stale "this app is
                // focused" turned a click into minimizing a window that was already behind
                // another — so the click seemed to do nothing (found in 2.4 with Firefox).
                resync();
                let at = icon_at(hwnd, lparam);
                if let Some(i) = at
                    && PRESSED.take() == Some(i)
                {
                    // Shift+click = new instance, as on the Windows taskbar.
                    let shift = wparam.0 & MK_SHIFT != 0;
                    // Decide while borrowing the dock, act after the borrow ends.
                    let action = DOCK.with(|d| d.try_borrow().ok()?.click(i, shift));
                    if cfg!(debug_assertions) {
                        eprintln!("{} click icon {i}: {action:?}", log_time());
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
                    }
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
            RELAYOUT_LATER_MSG => {
                relayout(hwnd, GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            // Temporary way to quit until we have a menu.
            WM_RBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            // Logging off / shutting down: we may not get WM_DESTROY, so restore now.
            WM_ENDSESSION => {
                if wparam.0 != 0 {
                    appbar::unregister(hwnd);
                    taskbar::restore();
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                appbar::unregister(hwnd); // give the screen edge back first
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

/// Runs on a separate thread when Ctrl+C is pressed or the console is closed.
/// We ask the UI thread to close the window (unregister appbar, restore taskbar) and wait for
/// it: when the console window is closed, Windows kills us as soon as this returns.
unsafe extern "system" fn on_console_ctrl(_ctrl_type: u32) -> BOOL {
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        for _ in 0..200 {
            if CLEANED_UP.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    taskbar::restore(); // no-op if the UI thread already did it
    true.into()
}

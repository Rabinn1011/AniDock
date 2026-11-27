// Kiradock — a magnifying dock replacing the Windows taskbar: pinned + running apps; click to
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

mod anim; // src/anim.rs
mod appbar; // src/appbar.rs
mod autostart; // src/autostart.rs
mod config; // src/config.rs
mod corner; // src/corner.rs
mod debug_overlay; // src/debug_overlay.rs
mod dock; // src/dock.rs
mod edge_guard; // src/edge_guard.rs
mod fullscreen; // src/fullscreen.rs
mod fx; // src/fx.rs
mod ghost; // src/ghost.rs
mod icons; // src/icons.rs
mod jumplist; // src/jumplist.rs
mod look; // src/look.rs
mod menu; // src/menu.rs
mod pins; // src/pins.rs
mod preview; // src/preview.rs
mod quick; // src/quick.rs
mod render; // src/render.rs
mod scene; // src/scene.rs
mod status; // src/status.rs
mod taskbar; // src/taskbar.rs
mod tracker; // src/tracker.rs
mod tray; // src/tray.rs
mod trayicon; // src/trayicon.rs
mod watchdog; // src/watchdog.rs
mod winops; // src/winops.rs

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use dock::{Change, Dock};
use render::Renderer;
use tracker::Tracker;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, MONITOR_DEFAULTTONULL, MonitorFromRect, RGN_OR,
    SetWindowRgn,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx,
};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, INFINITE, TerminateProcess,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_A, VK_LBUTTON, VK_LWIN, VK_N, VK_X,
};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

/// Gap above and below the bar inside the reserved strip (logical pixels): maximized windows
/// stop just above the bar, and the bar sits just off the screen edge (user tried 4/4, 0/0,
/// 0/2 and picked 1/1). Bar height and headroom live in dock.rs.
const GAP: i32 = 1;

// The window procedure is a plain function Windows calls, so it can't receive our state as an
// argument. Thread-locals are the simple way to share it: only the UI thread touches them.
// `RefCell`/`Cell` allow changing them at runtime (borrowing is checked by Rust).
thread_local! {
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static TRACKER: RefCell<Option<Tracker>> = const { RefCell::new(None) };
    static DOCK: RefCell<Dock> = RefCell::new(Dock::default());
    /// The status island in the bottom-right corner: clock and date (3.2).
    static STATUS: RefCell<status::Status> = RefCell::new(status::Status::default());
    /// The left button went down on this part of the status island.
    static PRESSED_STATUS: Cell<Option<status::Part>> = const { Cell::new(None) };
    /// The hidden-icons flyout was open when the `^` was pressed (then the click closes it).
    static TRAY_WAS_OPEN: Cell<bool> = const { Cell::new(false) };
    /// Network / volume / battery watchers for the island's quick icons (3.3).
    static QUICK: RefCell<Option<quick::Watchers>> = const { RefCell::new(None) };
    /// Guards against re-entering layout: talking to the shell can deliver messages to us
    /// while we're still in the middle of positioning.
    static IN_LAYOUT: Cell<bool> = const { Cell::new(false) };
    /// Where the bar was last placed (x, y, width, height, dpi), to skip no-op relayouts.
    static LAST_PLACEMENT: Cell<(i32, i32, i32, i32, u32)> = const { Cell::new((0, 0, 0, 0, 0)) };
    /// We asked Windows for a WM_MOUSELEAVE (it's one-shot: re-ask after each one).
    static TRACKING_MOUSE: Cell<bool> = const { Cell::new(false) };
    /// Icon the left button went down on; the click only counts if it comes up on the same one.
    static PRESSED: Cell<Option<usize>> = const { Cell::new(None) };
    /// The left button went down on the Start button or Search pill (the keys it presses) —
    /// and whether Start/Search was open then (clicking our dock may close it on its own;
    /// then we mustn't reopen it).
    static PRESSED_SHELL: Cell<Option<&'static [VIRTUAL_KEY]>> = const { Cell::new(None) };
    static START_WAS_OPEN: Cell<bool> = const { Cell::new(false) };
    /// Where it went down (physical px in our window): moving past the drag threshold from
    /// there turns the press into a drag.
    static PRESS_AT: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    /// An icon is being dragged (we hold the mouse capture).
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// A fullscreen app is in front: the dock is hidden (3.5).
    static FULLSCREEN: Cell<bool> = const { Cell::new(false) };
    /// The app whose icon is under the mouse (for the hover preview, 3.8).
    static HOVER_APP: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The click that closed an icon's menu (on that same icon): when it was, so the press
    /// that follows is ignored (see `show_menu`).
    static SWALLOW_PRESS: Cell<Option<Instant>> = const { Cell::new(None) };
    /// The window-moved hook, while a "Maximized window" look is set (see `watch_locations`).
    static LOCATION_HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    /// A right-click menu is open (the dock has the focus on purpose).
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    /// The drag window (ghost.rs), while a drag or its landing / poof plays.
    static GHOST: RefCell<Option<ghost::Ghost>> = const { RefCell::new(None) };
    /// The window region last set (physical px), to skip setting an identical one.
    static LAST_REGION: Cell<Option<(RECT, RECT)>> = const { Cell::new(None) };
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

/// Mouse-message wparam flags: left button / Shift held (from the SystemServices module, not
/// otherwise needed).
const MK_LBUTTON: usize = 0x0001;
const MK_SHIFT: usize = 0x0004;

/// Posted to ourselves: we got the focus without a menu open — pass it on (see WM_ACTIVATE).
const HAND_FOCUS_MSG: u32 = WM_APP + 6;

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

/// Timer ID for the clock: fires just after each minute turns (re-armed every time).
const CLOCK_TIMER: usize = 2;

/// Timer ID: the hidden taskbar got the focus a moment ago — check whether it still has it.
const TASKBAR_FOCUS_TIMER: usize = 3;
/// How long the hidden taskbar may keep the focus: Win+B / Win+X sequences pass through it
/// on their way to the flyout or menu.
const TASKBAR_FOCUS_GRACE_MS: u32 = 600;

/// Timer ID: windows moved (maybe maximized / restored) — look at the screen once they've
/// settled. Every move restarts it, so a burst of moves costs one check.
const SCENE_TIMER: usize = 4;
/// Timer ID: draws frames while a menu is open (see `settle_for_menu`).
const MENU_FRAME_TIMER: usize = 5;
/// Timer ID (3.10): a flashing window went "off" — if it hasn't flashed "on" again by the time
/// this fires, it stopped flashing (see `Dock::flash_maybe_off`). Windows blinks every
/// ~530 ms (the caret blink time), so 700 ms is past one blink without feeling laggy.
const FLASH_OFF_TIMER: usize = 6;
const FLASH_OFF_MS: u32 = 700;

/// Shell hook codes (wParam of the "SHELLHOOK" message) for flashing (3.10): `HSHELL_FLASH`
/// = `HSHELL_REDRAW | HSHELL_HIGHBIT` (the `windows` crate only has the parts).
const HSHELL_FLASH: usize = (HSHELL_REDRAW | HSHELL_HIGHBIT) as usize;
const SCENE_SETTLE_MS: u32 = 60;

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
    // One dock at a time (3.6): a second copy would stack a second bar on the edge. A named
    // mutex is Windows' usual "am I already running?" check — creating one that exists still
    // succeeds but reports ERROR_ALREADY_EXISTS. Windows frees it when we exit (crash
    // included), so a stale one can't block the next start. `Local\` = this sign-in session.
    // The handle is never closed: it has to live as long as the process.
    let _single = unsafe { CreateMutexW(None, false, w!(r"Local\Kiradock.Dock")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        println!("Kiradock is already running.");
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
            trayicon::remove(HWND(raw as *mut _));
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
        menu::follow_dark_mode();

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
        if let Err(e) = corner::create(hwnd) {
            eprintln!("show-desktop corner failed: {e}");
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
            dock.set_sections(config.sections);
            dock.set_magnification(config.dock.magnification);
            look::set_animate(animations_enabled());
            look::choose(config.dock.look);
            look::set_overrides(config.dock.look_when);
            TRAIL_SETTING.store(config.dock.hover_trail, Ordering::SeqCst);
            dock.set_trail(config.dock.hover_trail && animations_enabled());
            STATUS.with(|s| {
                s.borrow_mut()
                    .set_trail(config.dock.hover_trail && animations_enabled())
            });
            dock.update(&tracker);
        });

        // Reserve the edge, place the bar, then create the renderer and draw once.
        let dpi = GetDpiForWindow(hwnd);
        let (width, height, _) = layout(hwnd, dpi)?;
        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32)?;
        look::set_wallpaper_supported(renderer.supports(look::Blur::Wallpaper));
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));
        request_frame();

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        trayicon::add(hwnd);

        // The overlay is a dev tool, so failing to create it shouldn't stop the dock.
        if args.iter().any(|a| a == "--debug-windows") {
            match debug_overlay::create() {
                Ok(()) => debug_overlay::update(&tracker),
                Err(e) => eprintln!("debug overlay failed: {e}"),
            }
        }
        TRACKER.with(|t| *t.borrow_mut() = Some(tracker));
        update_scene();
        watch_locations();
        preview::set_source(preview_facts);
        tick_clock(hwnd);
        QUICK.with(|q| *q.borrow_mut() = Some(quick::Watchers::start(hwnd)));
        refresh_quick();
        #[cfg(debug_assertions)]
        if args.iter().any(|a| a == "--test-panic") {
            SetTimer(Some(hwnd), TEST_PANIC_TIMER, 2000, None);
        }
        println!(
            "Kiradock bar up: {width}x{height}px at DPI {dpi}, taskbar {mode:?}. Quit: right-click → Kiradock → Exit, or Ctrl+C."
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
                // (A right-click waits in the menu until you choose: not slow, just open.)
                if cfg!(debug_assertions)
                    && took > Duration::from_millis(50)
                    && msg.message != WM_RBUTTONUP
                {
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
    // Show-desktop sliver in the bottom-right corner, the strip's full height (placed after
    // the guard, so it's on top of it).
    corner::place(RECT {
        left: strip.right - scale(corner::WIDTH),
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

/// The mouse's y in logical px from our window's top edge (high 16 bits, signed: negative
/// above the window, which happens while we hold the mouse capture during a drag).
fn mouse_y(hwnd: HWND, lparam: LPARAM) -> f32 {
    let y_physical = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    let dpi = unsafe { GetDpiForWindow(hwnd) } as f32;
    y_physical * 96.0 / dpi
}

/// The mouse position in physical px, as the message gave it.
fn mouse_px(lparam: LPARAM) -> (i32, i32) {
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    (x, y)
}

/// Has the mouse moved far enough from where the button went down to count as a drag?
/// Windows' own threshold (a few px; the same one Explorer uses), so a slightly shaky click
/// stays a click.
fn past_drag_threshold(lparam: LPARAM) -> bool {
    let ((x, y), (x0, y0)) = (mouse_px(lparam), PRESS_AT.get());
    let (dx, dy) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
    (x - x0).abs() > dx || (y - y0).abs() > dy
}

/// Pressed on icon `index` and moved: lift it off the dock and open the drag window.
fn start_drag(hwnd: HWND, index: usize, lparam: LPARAM) {
    let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
    // `Option<Option<Pixels>>`: outer = did the drag start, inner = does the icon have pixels.
    let started = DOCK.with(|d| {
        let mut dock = d.try_borrow_mut().ok()?;
        dock.begin_drag(index, x, y).then(|| dock.drag_pixels())
    });
    let Some(pixels) = started else {
        return;
    };
    PRESSED.set(None); // no click when the button comes up
    DRAGGING.set(true);
    if cfg!(debug_assertions) {
        eprintln!("{} drag icon {index}", log_time());
    }
    // Made after the dock borrow ends: creating a window sends messages.
    match ghost::Ghost::new(pixels.as_ref(), unsafe { GetDpiForWindow(hwnd) }) {
        Ok(g) => GHOST.with(|cell| *cell.borrow_mut() = Some(g)),
        Err(e) => eprintln!("drag window failed: {e}"), // the drag still works, unseen
    }
    drag_to(hwnd, lparam);
}

fn drag_to(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
    DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.drag_to(x, y)).ok());
    request_frame();
}

/// The button came up (or, `cancelled`, the capture was taken away): drop the icon, save
/// the pins if they changed, give the mouse back.
fn finish_drag(hwnd: HWND, cancelled: bool) {
    DRAGGING.set(false); // first: ReleaseCapture below re-enters with WM_CAPTURECHANGED
    let pins = DOCK.with(|d| {
        let mut dock = d.try_borrow_mut().ok()?;
        if cancelled {
            dock.cancel_drag();
            None
        } else {
            dock.end_drag()
        }
    });
    if cfg!(debug_assertions) {
        let what = if cancelled { "cancelled" } else { "dropped" };
        let saved = pins.as_ref().map_or(0, Vec::len);
        eprintln!("{} drag {what}; sections saved: {saved}", log_time());
    }
    if let Some(pins) = pins {
        config::save_sections(&pins);
    }
    unsafe {
        let _ = ReleaseCapture();
    }
    resync();
    // Dropped somewhere off the dock: it isn't hovered any more.
    if !mouse_over(hwnd) {
        set_pointer(None);
    }
    request_frame();
}

/// Show (or end) the drag window for this frame. Called from `render_frame` with the dock.
fn update_ghost(dock: &Dock) {
    let Some(view) = dock.ghost_view() else {
        return; // `render_frame` drops the window after the dock borrow ends
    };
    let (x, y, ..) = LAST_PLACEMENT.get(); // our window's top-left on screen
    GHOST.with(|g| {
        if let Ok(mut g) = g.try_borrow_mut()
            && let Some(ghost) = g.as_mut()
            && let Err(e) = ghost.show(&view, (x, y))
        {
            eprintln!("drag window draw failed: {e}");
        }
    });
}

// Right-click menu commands (any non-zero numbers; the menu returns the one picked).
const CMD_LAUNCH: u32 = 1;
const CMD_PIN: u32 = 2;
const CMD_UNPIN: u32 = 3;
const CMD_CLOSE: u32 = 4;
const CMD_EXIT: u32 = 100;
const CMD_BOOT: u32 = 101;
/// Jump-list entry number i (3.9) is CMD_JUMP + i.
const CMD_JUMP: u32 = 1000;
/// Appearance → Desktop → look number i is CMD_LOOK + i.
const CMD_LOOK: u32 = 200;
/// Appearance → state s (in `State::MENU` order) → CMD_STATE_LOOK + 10·s, + 0 = Don't change,
/// + 1 + i = look i of `Look::ALL`.
const CMD_STATE_LOOK: u32 = 300;

/// The Kiradock menu (like TranslucentTB's tray menu: the dock's own settings; just Exit
/// for now — "Open at boot", looks per state etc. join it in Phase 3). Opened from our tray
/// icon, the bar's empty ends, and as a submenu of every icon's menu.
fn kiradock_menu() -> windows::core::Result<menu::Menu> {
    let mut m = menu::Menu::new()?;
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
    m.submenu("Appearance", appearance);
    m.check_item(CMD_BOOT, "Open at boot", autostart::enabled());
    m.separator();
    m.item(CMD_EXIT, "Exit");
    Ok(m)
}

/// Settings picked in the Kiradock menu (wherever it was opened from). Exit is handled by the
/// callers (they must stop touching the dock afterwards).
fn kiradock_command(picked: Option<u32>) {
    match picked {
        Some(CMD_BOOT) => autostart::set(!autostart::enabled()),
        Some(cmd) if (CMD_LOOK..CMD_LOOK + look::Look::ALL.len() as u32).contains(&cmd) => {
            let chosen = look::Look::ALL[(cmd - CMD_LOOK) as usize];
            look::choose(chosen);
            config::save_look(chosen);
            request_frame();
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
        }
        _ => {}
    }
}

/// The menu for one icon: its jump list (3.9), launch, pin/unpin, close, then the Kiradock
/// submenu.
fn icon_menu(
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
    m.submenu("Kiradock", kiradock_menu()?);
    Ok(m)
}

/// Right-click on the dock: show the menu, then do what was picked.
fn show_menu(hwnd: HWND, lparam: LPARAM) {
    // Fresh facts (window count, running or not), as for clicks.
    resync();
    let facts =
        icon_at(hwnd, lparam).and_then(|i| DOCK.with(|d| d.try_borrow().ok()?.menu_facts(i)));
    // Its jump list (3.9), read now (a few ms; nothing kept afterwards). Apps without an
    // AppUserModelID (keyed by exe path) have none we can find.
    let jump = facts
        .as_ref()
        .filter(|f| !tracker::is_path_id(&f.app_id))
        .map(|f| {
            let started = Instant::now();
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            let jump = jumplist::load(&f.app_id, menu::icon_size(dpi));
            if cfg!(debug_assertions) {
                let n = jump.entries().count();
                eprintln!("jump list: {n} entries in {:?}", started.elapsed());
            }
            jump
        });
    let built = match &facts {
        Some(facts) => icon_menu(facts, jump.as_ref()),
        None => kiradock_menu(),
    };
    let Ok(menu) = built else {
        return;
    };
    // Above the icon, centred on it; on the empty ends, above the mouse.
    let (ox, oy, ..) = LAST_PLACEMENT.get();
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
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
    kiradock_command(picked);
    if picked == Some(CMD_EXIT) {
        unsafe {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
        }
        return;
    }
    // Give the focus back — unless that window is about to close: then to the next app
    // (otherwise Windows hands it to the dock once it's gone).
    let closing: &[HWND] = match (&facts, picked) {
        (Some(f), Some(CMD_CLOSE)) => &f.windows,
        _ => &[],
    };
    give_focus_back(hwnd, previous, closing);
    MENU_OPEN.set(false);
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
            _ => {}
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
fn settle_for_menu(hwnd: HWND) {
    set_pointer(None);
    let changed = STATUS.with(|s| {
        s.try_borrow_mut()
            .is_ok_and(|mut s| s.set_hover(None) | s.set_pointer(None))
    });
    if changed {
        request_frame();
    }
    // About once per screen refresh; Present waits for the refresh anyway.
    unsafe { SetTimer(Some(hwnd), MENU_FRAME_TIMER, 15, None) };
}

/// The menu closed: our own loop draws again.
fn menu_closed(hwnd: HWND) {
    unsafe {
        let _ = KillTimer(Some(hwnd), MENU_FRAME_TIMER);
    }
}

/// Our tray icon was clicked: the Kiradock menu, opening upwards from the icon.
fn show_tray_menu(hwnd: HWND, at: POINT) {
    let Ok(menu) = kiradock_menu() else {
        return;
    };
    // Windows lets the owner of a clicked tray icon take the focus, which the menu needs.
    let previous = unsafe { GetForegroundWindow() };
    MENU_OPEN.set(true);
    settle_for_menu(hwnd);
    let picked = menu.show(hwnd, at);
    menu_closed(hwnd);
    drop(menu);
    if cfg!(debug_assertions) {
        eprintln!("{} tray menu: picked {picked:?}", log_time());
    }
    kiradock_command(picked);
    if picked == Some(CMD_EXIT) {
        unsafe {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
        }
        return;
    }
    give_focus_back(hwnd, previous, &[]);
    MENU_OPEN.set(false);
}

/// A menu closed: hand the focus back to the window that had it (`previous`) — unless that's
/// gone or about to go (`closing`), or was the dock / hidden taskbar / hidden-icons flyout
/// (which closes when our menu takes the focus): then to the top app window. Otherwise
/// Windows leaves the focus on the dock, or somewhere invisible.
fn give_focus_back(hwnd: HWND, previous: HWND, closing: &[HWND]) {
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

/// Which part of the status island is at (`x`, `y`) (window coordinates, logical px)?
fn status_part(x: f32, y: f32) -> Option<status::Part> {
    STATUS.with(|s| s.try_borrow().ok()?.hit(x, y))
}

/// Is the mouse on the Start button?
fn on_start(hwnd: HWND, lparam: LPARAM) -> bool {
    let x = mouse_x(hwnd, lparam);
    DOCK.with(|d| d.try_borrow().is_ok_and(|d| d.start_hit(x)))
}

/// Is the mouse on the Start button or the Search pill? Gives the keys that open it.
///
/// Both open Start (the Windows key): Start's panel has its search field at the top and
/// typing goes straight into it. Win+S was tried first (3.1), but with the user's taskbar set
/// to "Search box", Windows draws Search's input field where the hidden taskbar's search
/// box would be — right over our dock.
fn shell_button_at(hwnd: HWND, lparam: LPARAM) -> Option<&'static [VIRTUAL_KEY]> {
    let x = mouse_x(hwnd, lparam);
    let search = DOCK.with(|d| d.try_borrow().is_ok_and(|d| d.search_hit(x)));
    (on_start(hwnd, lparam) || search).then_some(&[VK_LWIN])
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
unsafe extern "system" fn on_window_event(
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
        request_rescan();
        if is_taskbar(hwnd) {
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
fn is_taskbar(hwnd: HWND) -> bool {
    let mut class = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..n]);
    class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd"
}

/// Watch window moves only while a "Maximized window" look is set: maximizing a window has no
/// event of its own, only "window moved", and that event fires for every mouse movement too
/// (the cursor counts as a moving object). Without such a look we don't need to know.
fn watch_locations() {
    let wanted = look::overrides().get(look::State::Maximized).is_some();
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
fn update_scene() {
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let scene = TRACKER.with(|t| Some(scene::now(t.try_borrow().ok()?.as_ref()?, main)));
    if let Some(scene) = scene
        && look::set_scene(scene)
    {
        request_frame();
    }
}

/// Step aside while a fullscreen app is in front on our monitor (hide the dock and the
/// show-desktop corner, like the Windows taskbar), and come back when it isn't. Hidden windows
/// draw nothing, so a game pays nothing for us.
fn check_fullscreen(hwnd: HWND) {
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
    corner::step_aside(now);
    if now {
        preview::hide();
    }
    unsafe {
        if now {
            let _ = ShowWindow(hwnd, SW_HIDE);
            // A hidden window gets no WM_MOUSELEAVE: drop the hover by hand.
            set_pointer(None);
            STATUS.with(|s| {
                s.try_borrow_mut()
                    .map(|mut s| s.set_hover(None) | s.set_pointer(None))
                    .ok()
            });
        } else {
            // Back on top: the fullscreen app may have been topmost too.
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            request_frame();
        }
    }
}

/// Is one of the taskbar's own popups showing, e.g. the Win+X menu? On Windows 11 these are
/// XAML popup windows of Explorer's (`Xaml_WindowedPopupClass`, see 3.1); a closed one is
/// hidden or cloaked, and a just-opening one sits off-screen for a moment.
fn taskbar_popup_open() -> bool {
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
    // Focus changes come through here: has a fullscreen app come to the front, or left it?
    check_fullscreen(HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _));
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
fn note_flash(window: HWND) {
    let lit = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.flash(window)));
    if lit {
        if cfg!(debug_assertions) {
            eprintln!("{} attention: flash from {window:?}", log_time());
        }
        request_frame();
    }
}

/// The shell asked to redraw a window's button: if that window is flashing, this may be the
/// flash stopping — check again once a blink has had time to come back on (`FLASH_OFF_TIMER`).
fn note_redraw(host: HWND, window: HWND) {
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

/// Tell the dock where the mouse is (`None` = it left): drives magnification and hover.
fn set_pointer(x: Option<f32>) {
    let changed = DOCK.with(|d| d.try_borrow_mut().is_ok_and(|mut d| d.set_pointer(x)));
    if changed {
        request_frame();
    }
    // Hover preview (3.8): only when the icon under the mouse changes.
    let app = x.and_then(|x| {
        DOCK.with(|d| {
            let d = d.try_borrow().ok()?;
            d.app_id_at(d.hit_test(x)?).map(str::to_owned)
        })
    });
    let changed = HOVER_APP.with(|h| {
        let mut h = h.borrow_mut();
        (*h != app).then(|| *h = app.clone()).is_some()
    });
    if changed {
        preview::hover(app.as_deref());
    }
}

/// The hover preview asks what's at an icon (see preview.rs). `None` = busy right now.
fn preview_facts(app_id: &str) -> Option<Option<preview::Facts>> {
    let facts = DOCK.with(|d| Some(d.try_borrow().ok()?.preview_facts(app_id)))?;
    let main = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let dpi = unsafe { GetDpiForWindow(main) };
    let scale = dpi as f32 / 96.0;
    let mut r = RECT::default();
    unsafe { GetWindowRect(main, &mut r).ok()? };
    Some(facts.map(|f| preview::Facts {
        app_id: app_id.to_owned(),
        name: f.name,
        windows: f.windows,
        pixels: f.pixels,
        x: r.left + (f.x * scale).round() as i32,
        bottom: r.top + (f.bottom * scale).round() as i32,
        dpi,
    }))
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
        let mut r = r.try_borrow_mut().ok()?;
        let renderer = r.as_mut()?;
        DOCK.with(|d| {
            let mut dock = d.try_borrow_mut().ok()?;
            dock.set_surface(renderer.size());
            let mut moving = dock.tick(dt);
            moving |= look::tick(dt); // fading from one look to another
            STATUS.with(|s| {
                let mut status = s.try_borrow_mut().ok()?;
                status.set_surface(renderer.size());
                moving |= status.tick(dt);
                // The region clips drawing too, so set it *before* this frame goes on screen:
                // otherwise a growing icon would be cut off for one frame.
                update_region(&dock, &status);
                // The blur under the bar and the island (Acrylic / Mica), in step with them.
                let shapes = [Some(dock.bar_rect()), Some(status.rect())];
                let style = look::style();
                let (blur, opacity) = (style.blur, style.blur_opacity);
                if let Err(e) = renderer.set_backdrops(blur, opacity, shapes, dock::BAR_RADIUS) {
                    eprintln!("backdrop failed: {e}");
                }
                Some(())
            })?;
            let drawn = renderer.draw_with(|dc, _| {
                dock.paint(dc)?;
                STATUS.with(|s| s.try_borrow().map_or(Ok(()), |s| s.paint(dc)))
            });
            update_ghost(&dock);
            Some((drawn, moving, dock.ghost_view().is_some()))
        })
    });
    // The lifted icon has landed / poofed: close the drag window (outside the dock borrow —
    // destroying a window sends messages).
    if let Some((_, _, false)) = drawn {
        GHOST.with(|g| g.try_borrow_mut().map(|mut g| g.take()).ok());
    }
    let drawn = drawn.map(|(result, moving, _)| (result, moving));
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
fn update_region(dock: &Dock, status: &status::Status) {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    let scale = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    // Round outwards, so the region never clips the antialiased edge of what we draw.
    let physical = |r: D2D_RECT_F| RECT {
        left: (r.left * scale).floor() as i32,
        top: (r.top * scale).floor() as i32,
        right: (r.right * scale).ceil() as i32,
        bottom: (r.bottom * scale).ceil() as i32,
    };
    // The dock and the status island (3.2): two rectangles, joined.
    let rects = (physical(dock.hot_rect()), physical(status.rect()));
    if LAST_REGION.replace(Some(rects)) == Some(rects) {
        return;
    }
    let started = Instant::now();
    unsafe {
        let (a, b) = rects;
        let region = CreateRectRgn(a.left, a.top, a.right, a.bottom);
        let island = CreateRectRgn(b.left, b.top, b.right, b.bottom);
        CombineRgn(Some(region), Some(region), Some(island), RGN_OR);
        let _ = DeleteObject(island.into()); // copied into `region`; ours to free
        // `false` = don't repaint: DirectComposition draws us, not WM_PAINT.
        SetWindowRgn(hwnd, Some(region), false);
    }
    if cfg!(debug_assertions) && std::env::var_os("KIRADOCK_LOG_REGION").is_some() {
        eprintln!("region: {rects:?} in {:?}", started.elapsed());
    }
}

/// Re-read network / volume / battery and redraw the island if they changed.
fn refresh_quick() {
    let state = QUICK.with(|q| Some(q.try_borrow_mut().ok()?.as_mut()?.read()));
    let changed = state.is_some_and(|state| {
        STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.set_quick(state)))
    });
    if cfg!(debug_assertions) {
        eprintln!("{} quick: {state:?} changed {changed}", log_time());
    }
    if changed {
        request_frame();
    }
}

/// Clock: re-read the time (redraw if the text changed) and wake again just after the next
/// minute turns. Also called when the time, the locale or the power state changed.
fn tick_clock(hwnd: HWND) {
    let changed = STATUS.with(|s| s.try_borrow_mut().is_ok_and(|mut s| s.refresh()));
    if changed {
        request_frame();
    }
    unsafe {
        SetTimer(Some(hwnd), CLOCK_TIMER, status::ms_to_next_minute(), None);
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
                trayicon::add(hwnd); // the new Explorer has an empty tray
                relayout(hwnd, GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            // The shell says something changed on our edge (e.g. the taskbar moved/resized).
            appbar::CALLBACK_MSG => {
                match wparam.0 as u32 {
                    ABN_POSCHANGED => {
                        relayout(hwnd, GetDpiForWindow(hwnd));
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
                menu::follow_dark_mode(); // maybe the app colour mode (light/dark) changed
                look::set_animate(animations_enabled());
                trayicon::refresh(hwnd); // maybe the Windows mode (light/dark) changed
                if look::refresh() {
                    request_frame(); // transparency effects switched: blur on/off
                }
                tick_clock(hwnd); // maybe the time/date format changed
                let on = TRAIL_SETTING.load(Ordering::SeqCst) && animations_enabled();
                DOCK.with(|d| d.try_borrow_mut().map(|mut d| d.set_trail(on)).ok());
                STATUS.with(|s| s.try_borrow_mut().map(|mut s| s.set_trail(on)).ok());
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
                    // 3.4: right-click on the sparkle, menu vanished after 600 ms). Look
                    // again later; cheap, and only while the hidden taskbar has the focus.
                    if taskbar_popup_open() {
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
            WM_TIMER if wparam.0 == SCENE_TIMER => {
                let _ = KillTimer(Some(hwnd), SCENE_TIMER);
                update_scene();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == CLOCK_TIMER => {
                tick_clock(hwnd);
                LRESULT(0)
            }
            // The system time was changed, or the PC woke up: the clock is stale.
            WM_TIMECHANGE => {
                tick_clock(hwnd);
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                match wparam.0 as u32 {
                    PBT_APMRESUMEAUTOMATIC => {
                        tick_clock(hwnd);
                        refresh_quick();
                    }
                    // Battery percentage / plugged in or out (registered in quick.rs).
                    // (Energy saver switches blur off: look::refresh.)
                    PBT_POWERSETTINGCHANGE | PBT_APMPOWERSTATUSCHANGE => {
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
                // Over the status island: highlight it, and the dock isn't hovered.
                let (x, y) = (mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
                let part = status_part(x, y);
                let changed = STATUS.with(|s| {
                    s.try_borrow_mut().is_ok_and(|mut s| {
                        // `|` (not `||`): do both.
                        s.set_hover(part) | s.set_pointer(Some((x, y)))
                    })
                });
                if changed {
                    request_frame();
                }
                set_pointer(part.is_none().then_some(x));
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
                set_pointer(None);
                let changed = STATUS.with(|s| {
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
                // The click that just closed this icon's menu (see `show_menu`): not a click.
                if SWALLOW_PRESS
                    .take()
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(500))
                {
                    return LRESULT(0);
                }
                if let Some(part) = status_part(mouse_x(hwnd, lparam), mouse_y(hwnd, lparam)) {
                    PRESSED_STATUS.set(Some(part));
                    TRAY_WAS_OPEN.set(tray::flyout_open());
                    return LRESULT(0);
                }
                if let Some(keys) = shell_button_at(hwnd, lparam) {
                    PRESSED_SHELL.set(Some(keys));
                    START_WAS_OPEN.set(tracker::start_menu_open());
                    return LRESULT(0);
                }
                let at = icon_at(hwnd, lparam);
                PRESSED.set(at);
                if at.is_some() {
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
                LRESULT(0)
            }
            // Act on release, like the Windows taskbar (lets you change your mind by
            // dragging off the icon before letting go).
            WM_LBUTTONUP => {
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
                    let at = status_part(mouse_x(hwnd, lparam), mouse_y(hwnd, lparam));
                    if at == Some(pressed) && mouse_over(hwnd) {
                        match pressed {
                            status::Part::Tray => {
                                // Keep the flyout above the island (8 px gap).
                                let (_, window_top, ..) = LAST_PLACEMENT.get();
                                let scale = GetDpiForWindow(hwnd) as f32 / 96.0;
                                let bar_top = window_top + (dock::HEADROOM * scale) as i32;
                                tray::toggle(TRAY_WAS_OPEN.get(), bar_top - (8.0 * scale) as i32)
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
            // Our tray icon was clicked (left or right): the Kiradock menu.
            trayicon::CALLBACK_MSG => {
                if let Some(at) = trayicon::menu_at(wparam, lparam) {
                    show_tray_menu(hwnd, at);
                }
                LRESULT(0)
            }
            // Network / volume changed (posted from Windows' threads, see quick.rs).
            quick::QUICK_MSG => {
                refresh_quick();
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
            RELAYOUT_LATER_MSG => {
                relayout(hwnd, GetDpiForWindow(hwnd));
                LRESULT(0)
            }
            // Temporary way to quit until we have a menu.
            // Right-click: the icon's menu, or the Kiradock menu on the bar's empty ends.
            // On the Start button: Windows' own Win+X menu (Power User menu), as on the taskbar.
            WM_RBUTTONUP => {
                preview::hide();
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
                    trayicon::remove(hwnd);
                    taskbar::restore();
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                appbar::unregister(hwnd); // give the screen edge back first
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

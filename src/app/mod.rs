//! The dock process: startup (`run`), the state shared by the dock window's code, and
//! its message IDs and timers. The rest is split by job:
//!   wndproc.rs  every window message, handed to the parts below
//!   frame.rs    drawing frames, the window region and placement, the clock tick
//!   mouse.rs    hover, clicks, previews, dragging
//!   menus.rs    right-click / app / tray menus
//!   sections.rs the menus' section entries: add widget, new / rename / move / delete (4.4c)
//!   reload.rs   live config reload (4.5)
//!   events.rs   window events, flashing, desktop state, fullscreen, re-sync
//!   hiding.rs   dock modes: reserve the edge, or slide away over windows (7.1b)
//!   topbar.rs   the top bar: the status items in a strip along the top of the screen (8.0a)

mod behind;
mod events;
mod frame;
mod fx;
mod hiding;
mod menus;
mod mouse;
pub(crate) mod profile;
mod reload;
mod sections;
mod topbar;
mod wndproc;

// The app's files call each other's functions; these make them all visible in every
// file (each one starts with `use super::*`).
use behind::*;
use events::*;
use frame::*;
use fx::*;
use hiding::*;
use menus::*;
use mouse::*;
use reload::*;
use sections::*;
use topbar::*;
use wndproc::*;

use crate::apps::{jumplist, tracker, winops};
use crate::config;
use crate::render::look;
use crate::shell::{
    appbar, autostart, edge_guard, fullscreen, power, scene, taskbar, tray, trayicon, watchdog,
};
use crate::ui::status::{self, quick};
use crate::ui::{corner, debug_overlay, dock, ghost, menu, namebox, preview};
use crate::widgets;

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use crate::render::Renderer;
use dock::{Change, Dock};
use tracker::Tracker;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0,
    WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, DeleteObject, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
    MonitorFromRect, MonitorFromWindow, RGN_OR, ScreenToClient, SetWindowRgn,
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
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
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
/// 0/2 and picked 1/1). Bar height and headroom live in ui/dock/mod.rs.
const GAP: i32 = 1;

// The window procedure is a plain function Windows calls, so it can't receive our state as an
// argument. Thread-locals are the simple way to share it: only the UI thread touches them.
// `RefCell`/`Cell` allow changing them at runtime (borrowing is checked by Rust).
/// The window region's parts (physical px): the dock, the status island, an effect's box (6.3)
/// and the left island (6.7b).
type RegionRects = (RECT, RECT, Option<RECT>, Option<RECT>);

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
    /// Fullscreen re-checks still to go after the last focus change (see `FULLSCREEN_TIMER`).
    static FULLSCREEN_LEFT: Cell<u8> = const { Cell::new(0) };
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
    static LAST_REGION: Cell<Option<RegionRects>> = const { Cell::new(None) };
    /// Something changed: draw a frame at the next opportunity.
    static NEEDS_FRAME: Cell<bool> = const { Cell::new(false) };
    /// An animation is running: keep drawing a frame per screen refresh until it settles.
    static ANIMATING: Cell<bool> = const { Cell::new(false) };
    /// How the real taskbar is put aside (command line), for `take_over_taskbar`.
    static TASKBAR_MODE: Cell<taskbar::Mode> = const { Cell::new(taskbar::Mode::Hidden) };
    /// `--auto-hide-taskbar` was given: the config's `taskbar` setting doesn't apply.
    static TASKBAR_FORCED: Cell<bool> = const { Cell::new(false) };
    /// When the previous frame was drawn (to know how far to advance animations).
    static LAST_FRAME: Cell<Option<Instant>> = const { Cell::new(None) };
    /// A RESCAN_MSG is already on its way (many window events coalesce into one re-scan).
    static RESCAN_PENDING: Cell<bool> = const { Cell::new(false) };
    /// While the hidden taskbar holds the focus: extra grace rounds used so far, and whether a
    /// taskbar popup (Win+X menu) has shown since. Reset each time the taskbar gets the focus.
    static TASKBAR_FOCUS_WAITS: Cell<u8> = const { Cell::new(0) };
    static TASKBAR_POPUP_SEEN: Cell<bool> = const { Cell::new(false) };
    /// Windows' change notification on the config folder (4.5): the main loop waits on it.
    static CONFIG_WATCH: RefCell<Option<config::Watch>> = const { RefCell::new(None) };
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
/// Message (6.2): the text in Windows' Search box changed (shell/search_box.rs).
const SEARCH_TEXT_MSG: u32 = WM_APP + 11;

/// While a frame is wanted, wait at most this long for the swap chain's "ready" signal
/// before drawing anyway (see the frame loop).
const FRAME_WAIT_MS: u32 = 100;

/// Posted to ourselves to re-layout once a paint that blocked the resize has finished.
const RELAYOUT_LATER_MSG: u32 = WM_APP + 3;
/// Posted by a launch thread (6.7): Windows refused to start what we launched.
const LAUNCH_FAILED_MSG: u32 = WM_APP + 12;
/// Posted once the first frame is on screen (cold start): now take the taskbar's place.
const TAKE_OVER_MSG: u32 = WM_APP + 13;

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
/// Extra grace rounds while no popup has shown yet: the Win+X menu's first opening (XAML
/// warming up) can take well over 600 ms. 4 more rounds = up to 3 s in all.
const TASKBAR_FOCUS_MAX_WAITS: u8 = 4;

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
/// Timer ID (4.2): the next widget is due (see `tick_widgets`). Windows may move it by up
/// to `WIDGET_TOLERANCE_MS` to batch it with other wake-ups (saves power; widgets don't
/// mind a 1 s reading taken 0.1 s late).
const WIDGET_TIMER: usize = 7;
const WIDGET_TOLERANCE_MS: u32 = 100;
/// Timer ID (4.5): the config folder changed and has been quiet since (see reload.rs).
const CONFIG_TIMER: usize = 8;
/// Timer ID (6.0, user): re-check for a fullscreen app a few times after the focus moved.
/// A PowerPoint slideshow takes the focus *before* it has grown to cover the screen, and grows
/// without another focus change — the dock stayed up over the show until something else
/// (a screenshot) moved the focus. `FULLSCREEN_RECHECKS` checks, `FULLSCREEN_RECHECK_MS` apart.
const FULLSCREEN_TIMER: usize = 9;
const FULLSCREEN_RECHECK_MS: u32 = 250;
const FULLSCREEN_RECHECKS: u8 = 4;
/// Timer ID (fix after 8.0f, user: back on a dark wallpaper the top bar kept dark text): look at
/// the wallpaper again 1 s and 3 s after a setting changed. Windows 11's Settings sends ONE
/// announcement ("WindowsThemeElement") *before* the new picture is in place — measured at once,
/// it still found the old one — and nothing after.
const WALLPAPER_TIMER: usize = 14;
const WALLPAPER_RECHECK_MS: [u32; 2] = [1000, 2000];
/// Timer ID (fix after 8.5): everything has been still this long since an animation ended —
/// give back the drawing memory kept from it (see `trim_memory`).
const TRIM_TIMER: usize = 15;
const TRIM_AFTER_MS: u32 = 10_000;
// Timer 16: the battery's re-checks after plugging in (ui/status/battery.rs `RECHECK_TIMER`).

thread_local! {
    /// The wallpaper re-checks still to come (`WALLPAPER_TIMER`).
    static WALLPAPER_CHECKS: Cell<usize> = const { Cell::new(0) };
}

/// The DPI of the screen `hwnd` is on, read from the monitor (8.2). Windows doesn't reliably
/// tell the dock window its DPI changed: after Settings → Display → Scale the top bar and the
/// corner got WM_DPICHANGED, the dock window never did (only WM_DISPLAYCHANGE), and
/// `GetDpiForWindow` kept the old value — the dock stayed at the old size and reserved the old
/// strip. The monitor's own DPI is always current.
pub(crate) fn screen_dpi(hwnd: HWND) -> u32 {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY);
        let (mut x, mut y) = (0, 0);
        match GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) {
            Ok(()) if x > 0 => x,
            _ => GetDpiForWindow(hwnd),
        }
    }
}

/// Shell hook codes (wParam of the "SHELLHOOK" message) for flashing (3.10): `HSHELL_FLASH`
/// = `HSHELL_REDRAW | HSHELL_HIGHBIT` (the `windows` crate only has the parts).
const HSHELL_FLASH: usize = (HSHELL_REDRAW | HSHELL_HIGHBIT) as usize;
const SCENE_SETTLE_MS: u32 = 60;

/// Run the dock: claim the screen edge, hide the taskbar, open the bar, and handle
/// messages until it's closed. (`--watchdog` / `--restore-taskbar` never get here.)
pub fn run(args: &[String]) -> Result<()> {
    // One dock at a time (3.6): a second copy would stack a second bar on the edge. A named
    // mutex is Windows' usual "am I already running?" check — creating one that exists still
    // succeeds but reports ERROR_ALREADY_EXISTS. Windows frees it when we exit (crash
    // included), so a stale one can't block the next start. `Local\` = this sign-in session.
    // The handle is never closed: it has to live as long as the process.
    // Opening the app again while it runs (Start menu, search, its shortcut) opens Settings
    // instead (user, after v1.0: right-click was the only way there). Not on every start:
    // autostart runs this same exe at sign-in, and Settings shouldn't pop up then.
    let _single = unsafe { CreateMutexW(None, false, wide!("Local\\", crate::brand::ID, ".Dock")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        println!(
            "{} is already running: opening Settings.",
            crate::brand::NAME
        );
        menus::open_settings_and_quit();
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
        let top = TOP_HWND.load(Ordering::SeqCst);
        if top != 0 {
            appbar::unregister(HWND(top as *mut _)); // the top bar's strip too (8.0a)
        }
        default_hook(info);
        unsafe {
            let _ = TerminateProcess(GetCurrentProcess(), 101);
        }
    }));
    // Safety net for crashes a panic hook can't see (killed, access violation...). Started
    // before we touch the taskbar, so there's no window where we've changed it unguarded.
    watchdog::spawn();
    // The GPU device takes ~0.5 s to make (the graphics driver loading): on its own thread,
    // while the rest of startup goes on (budget check 2026-12-01).
    let device = crate::render::start_device();
    TASKBAR_MODE.set(mode);
    TASKBAR_FORCED.set(mode == taskbar::Mode::AutoHide);

    unsafe {
        // The shell's icon APIs are COM objects, which need COM set up on this thread.
        // "Apartment threaded" = the usual mode for a UI thread.
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;

        // Handle DPI scaling ourselves, per monitor (otherwise Windows blurs us on high-DPI).
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        menu::follow_dark_mode();

        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "Bar");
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
            wide!(crate::brand::NAME),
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

        // The taskbar is moved aside only once the first frame is on screen (TAKE_OVER_MSG,
        // `take_over_taskbar`): Explorer takes ~0.6 s to switch it, and the dock appearing
        // waited for that (budget check 2026-12-01).
        if let Err(e) = corner::create(hwnd) {
            eprintln!("show-desktop corner failed: {e}");
        }

        if !appbar::register(hwnd) {
            let _ = DestroyWindow(hwnd); // WM_DESTROY restores the taskbar
            return Err(windows::core::Error::from_thread());
        }

        // Pins and open apps first: the bar's width depends on how many there are.
        let (config, config_problem) = config::load_or_create();
        SHELL_HOOK.store(tracker::shell_hook_msg(), Ordering::SeqCst);
        let tracker = Tracker::new(hwnd);
        watch_window_changes();
        DOCK.with(|d| {
            let mut dock = d.borrow_mut();
            dock.set_sections(config.sections);
            look::set_animate(animations_enabled());
            apply_settings(&mut dock, config.dock);
            dock.update(&tracker);
        });
        want_top_bar_widgets(config.top_bar.widgets()); // (8.0c)
        // The theme config.toml names (6.1), and an example theme file to start from.
        crate::theme::write_example();
        refresh_theme();
        // Live reload (4.5): from now on, saving config.toml updates the dock.
        CONFIG_WATCH.with(|w| *w.borrow_mut() = config::Watch::start());

        // Place the bar where its strip will be (reserved once the taskbar is out of the way),
        // then the renderer (its GPU device should be ready by now), and draw once.
        let dpi = screen_dpi(hwnd);
        let (width, height, _) = place_bar(hwnd, dpi, false)?;
        let renderer = Renderer::new(
            hwnd,
            width as u32,
            height as u32,
            dock_dpi(dpi) as f32,
            device,
        )?;
        look::set_wallpaper_supported(renderer.supports(look::Blur::Wallpaper));
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));
        request_frame();

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        // The first frame now (topmost, it covers the taskbar for the moment), then — after
        // the rest of startup — the taskbar steps aside.
        render_frame();
        let _ = PostMessageW(Some(hwnd), TAKE_OVER_MSG, WPARAM(0), LPARAM(0));
        trayicon::add(hwnd);
        register_hotkey(hwnd); // Win+Shift+D shows the slid-away dock (7.1c)
        // Don't let a config problem pass silently (it once looked like "all my pins are gone").
        if let Some(problem) = config_problem {
            trayicon::notify(hwnd, &problem.title, &problem.text);
        }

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
        widgets::set_target(hwnd); // before the first update: the media widget's watch wakes us
        tick_widgets(hwnd);
        QUICK.with(|q| *q.borrow_mut() = Some(quick::Watchers::start(hwnd)));
        refresh_quick();
        #[cfg(debug_assertions)]
        if args.iter().any(|a| a == "--test-panic") {
            SetTimer(Some(hwnd), TEST_PANIC_TIMER, 2000, None);
        }
        let app = crate::brand::NAME;
        println!(
            "{app} bar up: {width}x{height}px at DPI {dpi}, taskbar {mode:?}. Quit: right-click → {app} → Exit, or Ctrl+C."
        );

        // The loop: handle messages; draw frames only when something changed or is animating.
        //
        // `MsgWaitForMultipleObjectsEx` sleeps until a message arrives — or, while there's
        // something to draw, until the swap chain's waitable object says "ready for the next
        // frame" (about once per screen refresh). Idle = no handle to wait on = we just sleep
        // until the next message: zero frames, ~0% CPU.
        let mut msg = MSG::default();
        loop {
            let want_frame = NEEDS_FRAME.get() || ANIMATING.get() || profile::spin();
            let waitable =
                RENDERER.with(|r| r.try_borrow().ok()?.as_ref().map(Renderer::frame_waitable));
            let mut handles: Vec<HANDLE> = waitable.filter(|_| want_frame).into_iter().collect();
            let frame = !handles.is_empty();
            // The top bar's frames (8.0a), on its own swap chain's signal, after the dock's.
            let top = top_waitable();
            handles.extend(top);
            // The config folder's change handle (4.5) is always waited on, after the frames'.
            let watch = CONFIG_WATCH.with(|w| w.borrow().as_ref().map(config::Watch::handle));
            handles.extend(watch);
            let timeout = if frame || top.is_some() {
                FRAME_WAIT_MS
            } else {
                INFINITE
            };
            let woke = MsgWaitForMultipleObjectsEx(
                Some(&handles),
                timeout,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            let top_index = WAIT_OBJECT_0.0 + frame as u32;
            let watch_index = top_index + top.is_some() as u32;
            if watch.is_some() && woke.0 == watch_index {
                config_folder_changed(hwnd);
                continue;
            }
            // The top bar is ready for its frame (or it didn't signal in time: draw anyway).
            if top.is_some() && (woke.0 == top_index || (woke == WAIT_TIMEOUT && !frame)) {
                render_top();
                continue;
            }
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
            if frame && (woke == WAIT_OBJECT_0 || timed_out) {
                // This frame's "ready" signal is taken (or given up on): the renderer mustn't
                // wait for another one.
                RENDERER.with(|r| r.try_borrow().ok()?.as_ref().map(Renderer::frame_ready));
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
                if profile::on() {
                    let kind = match msg.message {
                        WM_MOUSEMOVE => "mousemove",
                        _ => "other messages",
                    };
                    profile::add(kind, took);
                }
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

/// Windows refused a launch (called from the launch thread, apps/winops): the bouncing icon
/// lands with a sweat drop (6.7). Posted, so the dock is touched on its own thread.
pub fn launch_failed() {
    let hwnd = HWND(MAIN_HWND.load(Ordering::SeqCst) as *mut _);
    unsafe {
        let _ = PostMessageW(Some(hwnd), LAUNCH_FAILED_MSG, WPARAM(0), LPARAM(0));
    }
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

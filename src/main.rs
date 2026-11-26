// Kiradock — Phase 1.5: tracks open app windows. The bar reserves the bottom edge, moves the real taskbar aside, and
// a panic hook + watchdog process put the taskbar back even if the dock crashes.
//
// Flags:  --hide-taskbar     hide the real taskbar completely (default: Windows auto-hide)
//         --restore-taskbar  undo a previous run that died without restoring, then exit
//         --debug-windows    show the tracked-window list (overlay + console)
//         --watchdog <pid>   (internal) the crash watchdog; started by the dock itself
//         --test-panic       (debug builds only) panic inside the window procedure after 2 s
//
// In debug builds we keep the console window so `println!` logs are visible.
// In release builds the "windows" subsystem means no console pops up.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appbar; // src/appbar.rs
mod debug_overlay; // src/debug_overlay.rs
mod edge_guard; // src/edge_guard.rs
mod render; // src/render.rs
mod taskbar; // src/taskbar.rs
mod tracker; // src/tracker.rs
mod watchdog; // src/watchdog.rs

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::time::Duration;

use render::Renderer;
use tracker::Tracker;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ABN_POSCHANGED;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Result, w};

/// Bar size, and the gap above and below it inside the reserved strip (logical pixels).
const BAR_WIDTH: i32 = 720;
const BAR_HEIGHT: i32 = 56; // Windows 11's own taskbar is 48
const GAP: i32 = 4;

// The window procedure is a plain function Windows calls, so it can't receive our state as an
// argument. Thread-locals are the simple way to share it: only the UI thread touches them.
// `RefCell`/`Cell` allow changing them at runtime (borrowing is checked by Rust).
thread_local! {
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static TRACKER: RefCell<Option<Tracker>> = const { RefCell::new(None) };
    /// Guards against re-entering layout: talking to the shell can deliver messages to us
    /// while we're still in the middle of positioning.
    static IN_LAYOUT: Cell<bool> = const { Cell::new(false) };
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
    let mode = if args.iter().any(|a| a == "--hide-taskbar") {
        taskbar::Mode::Hidden
    } else {
        taskbar::Mode::AutoHide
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
            BAR_WIDTH,
            BAR_HEIGHT,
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

        // Reserve the edge, place the bar, then create the renderer and draw once.
        let dpi = GetDpiForWindow(hwnd);
        let (width, height) = layout(hwnd, dpi)?;
        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32)?;
        renderer.draw()?;
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Start following app windows. The overlay is a dev tool, so failing to create it
        // shouldn't stop the dock.
        SHELL_HOOK.store(tracker::shell_hook_msg(), Ordering::SeqCst);
        let tracker = Tracker::new(hwnd);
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

        // Message loop: sleeps until Windows has something for us → ~0% CPU when idle.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Reserve the bottom strip (bar + gap above and below) and centre the bar inside it.
/// Returns the bar's size in physical pixels.
fn layout(hwnd: HWND, dpi: u32) -> Result<(i32, i32)> {
    let scale = |v: i32| v * dpi as i32 / 96;
    let (width, height) = (scale(BAR_WIDTH), scale(BAR_HEIGHT));

    let strip = appbar::reserve_bottom(hwnd, height + 2 * scale(GAP));
    let x = strip.left + (strip.right - strip.left - width) / 2;
    let y = strip.top + scale(GAP);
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
    // The guard fills the gap under the bar, full width, down to the screen edge.
    edge_guard::place(RECT {
        top: strip.bottom - scale(GAP),
        ..strip
    });
    Ok((width, height))
}

/// Re-run layout after something changed (taskbar moved, resolution or scaling changed),
/// then resize the drawing surface and redraw.
fn relayout(hwnd: HWND, dpi: u32) {
    if IN_LAYOUT.get() {
        return;
    }
    IN_LAYOUT.set(true);
    match layout(hwnd, dpi) {
        // Borrow the renderer only after layout is done (layout can trigger nested messages).
        Ok((width, height)) => RENDERER.with(|r| {
            if let Some(renderer) = r.borrow_mut().as_mut() {
                let result = renderer.resize(width as u32, height as u32, dpi as f32);
                if let Err(e) = result.and_then(|_| renderer.draw()) {
                    eprintln!("redraw failed: {e}");
                }
            }
        }),
        Err(e) => eprintln!("layout failed: {e}"),
    }
    IN_LAYOUT.set(false);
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
            // Appbars are asked to tell the shell when they move or get activated.
            WM_WINDOWPOSCHANGED => {
                appbar::notify_moved(hwnd);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_ACTIVATE => {
                appbar::notify_activated(hwnd);
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // A window was created/destroyed/activated/retitled: re-scan, redraw if changed.
            m if m != 0 && m == SHELL_HOOK.load(Ordering::SeqCst) => {
                TRACKER.with(|t| {
                    if let Some(tracker) = t.borrow_mut().as_mut()
                        && tracker.sync()
                    {
                        debug_overlay::update(tracker);
                    }
                });
                LRESULT(0)
            }
            // `--test-panic`: crash on purpose to test the restore paths (debug builds only;
            // `#[cfg]` removes this match arm from release builds entirely).
            #[cfg(debug_assertions)]
            WM_TIMER if wparam.0 == TEST_PANIC_TIMER => panic!("--test-panic"),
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
                RENDERER.with(|r| r.borrow_mut().take()); // then release GPU objects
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

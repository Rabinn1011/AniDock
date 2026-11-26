// Kiradock — Phase 1.2: the bar reserves the bottom screen edge (AppBar).
//
// In debug builds we keep the console window so `println!` logs are visible.
// In release builds the "windows" subsystem means no console pops up.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod appbar; // src/appbar.rs
mod render; // src/render.rs

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicIsize, Ordering};

use render::Renderer;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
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
    /// Guards against re-entering layout: talking to the shell can deliver messages to us
    /// while we're still in the middle of positioning.
    static IN_LAYOUT: Cell<bool> = const { Cell::new(false) };
}

/// Our window handle, readable from the Ctrl+C handler (which runs on another thread).
/// Window handles aren't thread-safe types in Rust, so we store the raw number.
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

fn main() -> Result<()> {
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

        if !appbar::register(hwnd) {
            let _ = DestroyWindow(hwnd);
            return Err(windows::core::Error::from_thread());
        }

        // Reserve the edge, place the bar, then create the renderer and draw once.
        let dpi = GetDpiForWindow(hwnd);
        let (width, height) = layout(hwnd, dpi)?;
        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32)?;
        renderer.draw()?;
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        println!(
            "Kiradock bar up: {width}x{height}px at DPI {dpi}. Right-click or Ctrl+C to quit."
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
            // Temporary way to quit until we have a menu.
            WM_RBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                appbar::unregister(hwnd); // give the screen edge back first
                RENDERER.with(|r| r.borrow_mut().take()); // then release GPU objects
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Runs on a separate thread when Ctrl+C is pressed or the console is closed.
/// We ask the UI thread to close the window (which unregisters the appbar), and return TRUE
/// meaning "handled, don't kill us yet".
unsafe extern "system" fn on_console_ctrl(_ctrl_type: u32) -> BOOL {
    let raw = MAIN_HWND.load(Ordering::SeqCst);
    if raw != 0 {
        let hwnd = HWND(raw as *mut _);
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    true.into()
}

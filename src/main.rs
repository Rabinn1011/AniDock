// Kiradock — Phase 1.1: a transparent, GPU-drawn rounded dock bar.
//
// In debug builds we keep the console window so `println!` logs are visible.
// In release builds the "windows" subsystem means no console pops up.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod render; // = the code in src/render.rs

use std::cell::RefCell;

use render::Renderer;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// Bar size and gap from the bottom of the screen, in logical pixels (100% scaling).
const BAR_WIDTH: i32 = 720;
const BAR_HEIGHT: i32 = 64;
const BOTTOM_GAP: i32 = 8;

// The window procedure is a plain function that Windows calls, so it can't easily receive our
// Renderer as an argument. A thread-local is the simple way to share it: we only ever touch it
// from the UI thread. `RefCell` lets us borrow it mutably at runtime (checked by Rust).
thread_local! {
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
}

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

        // Size/position for this monitor's DPI, then create the renderer and draw once.
        let dpi = GetDpiForWindow(hwnd);
        let (width, height) = place_bar(hwnd, dpi)?;
        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32)?;
        renderer.draw()?;
        RENDERER.with(|r| *r.borrow_mut() = Some(renderer));

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        println!("Kiradock bar up: {width}x{height}px at DPI {dpi}. Right-click the bar to quit.");

        // Message loop: sleeps until Windows has something for us → ~0% CPU when idle.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

/// Centre the bar horizontally, just above the bottom of the work area (the screen minus the
/// real taskbar — that changes in step 1.2). Returns the size in physical pixels.
fn place_bar(hwnd: HWND, dpi: u32) -> Result<(i32, i32)> {
    let scale = |v: i32| v * dpi as i32 / 96;
    let (width, height) = (scale(BAR_WIDTH), scale(BAR_HEIGHT));

    let mut work = RECT::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let x = work.left + (work.right - work.left - width) / 2;
        let y = work.bottom - height - scale(BOTTOM_GAP);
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

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Temporary way to quit until we have a menu.
            WM_RBUTTONUP => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                RENDERER.with(|r| r.borrow_mut().take()); // release GPU objects first
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Monitor scaling changed (e.g. Settings → Display → Scale): re-place and redraw.
            // The new DPI is in the low 16 bits of wparam.
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                if let Ok((width, height)) = place_bar(hwnd, dpi) {
                    RENDERER.with(|r| {
                        if let Some(renderer) = r.borrow_mut().as_mut() {
                            let resized = renderer.resize(width as u32, height as u32, dpi as f32);
                            if let Err(e) = resized.and_then(|_| renderer.draw()) {
                                eprintln!("redraw after DPI change failed: {e}");
                            }
                        }
                    });
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

// Kiradock — Phase 0.3: a blank native Win32 window.
//
// In debug builds we keep the console window so `println!` logs are visible.
// In release builds the "windows" subsystem means no console pops up.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::CreateSolidBrush;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Result, w};

/// Window size in "logical" pixels (what it would be at 100% display scaling).
const LOGICAL_WIDTH: i32 = 640;
const LOGICAL_HEIGHT: i32 = 160;

fn main() -> Result<()> {
    // Tell Windows we handle DPI scaling ourselves, per monitor. Without this, Windows
    // bitmap-stretches our window on high-DPI screens and everything looks blurry.
    // Must happen before any window is created.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };

    // `unsafe` = "I promise this call is used correctly". Rust can't check Win32 C APIs,
    // so every raw Windows call lives inside an unsafe block.
    unsafe {
        let instance = GetModuleHandleW(None)?; // handle to our own .exe

        // 1) Register a window class: a template describing how our windows behave.
        //    `w!` makes a UTF-16 string literal, which is what Windows "W" APIs expect.
        let class_name = w!("KiradockWindow");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wndproc), // the function that receives this window's messages
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // Background colour, as 0x00BBGGRR (Windows stores colours backwards).
            hbrBackground: CreateSolidBrush(COLORREF(0x002A_1E1E)),
            style: CS_HREDRAW | CS_VREDRAW,
            ..Default::default() // every other field = zero/empty
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }

        // 2) Create the window (at 100% size first; we rescale for the monitor's DPI below).
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            w!("Kiradock"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            LOGICAL_WIDTH,
            LOGICAL_HEIGHT,
            None,                   // no parent window
            None,                   // no menu
            Some(instance.into()),  // which module owns it
            None,                   // no extra creation data
        )?;

        // 3) Scale to the monitor's DPI. 96 DPI = 100% scaling; 144 = 150%, etc.
        let dpi = GetDpiForWindow(hwnd) as i32;
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            LOGICAL_WIDTH * dpi / 96,
            LOGICAL_HEIGHT * dpi / 96,
            SWP_NOMOVE | SWP_NOZORDER,
        )?;
        println!("Kiradock window created (DPI {dpi}, scale {}%)", dpi * 100 / 96);

        // 4) The message loop. GetMessageW *sleeps* until Windows has something for us
        //    (mouse, keyboard, repaint, close...). That's why an idle window uses ~0% CPU —
        //    the whole dock will follow the same rule: no work unless something happens.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg); // turns key presses into character messages
            DispatchMessageW(&msg); // hands the message to wndproc below
        }
    }
    Ok(())
}

/// The window procedure: Windows calls this for every message sent to our window.
/// `extern "system"` = use the Windows calling convention so C code can call it.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Window was closed → tell the message loop to finish (GetMessageW returns false).
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            // Window was dragged to a monitor with a different scaling. Windows suggests a
            // new rect (in lparam) that keeps the window the same physical size — use it.
            WM_DPICHANGED => {
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                LRESULT(0)
            }
            // Everything else: let Windows do the default behaviour (move, resize, paint bg...).
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

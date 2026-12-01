// Kiradock's settings window (Phase 7): a normal Windows window with a WebView2 page in it.
//
// It's its own program on purpose: the browser engine (WebView2 = the Edge engine that comes with
// Windows 11) never touches the dock's process, and the whole thing exits when the window closes —
// it costs nothing while you aren't changing settings. The page edits config.toml; the dock already
// watches that file and applies changes live, so the two never need to talk to each other directly.
//
// Started by the dock (Kiradock menu → Settings) as `kiradock-settings.exe` from the dock's folder.
// A second start just brings the open window to the front.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod config;

use std::cell::RefCell;
use std::num::NonZeroIsize;

use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};
use wry::{MemoryUsageLevel, PageLoadEvent, WebContext, WebView, WebViewBuilder};
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

const CLASS: PCWSTR = w!("KiradockSettings");
/// Window size in logical pixels (× the monitor's scale).
const WIDTH: i32 = 760;
const HEIGHT: i32 = 640;
const MIN_WIDTH: i32 = 520;
const MIN_HEIGHT: i32 = 380;

/// The page: plain HTML/CSS/JS in one file, built into the exe (no files to ship, no network).
const PAGE: &str = include_str!("page.html");

/// Extra Chromium switches, picked to keep the engine small (7.1 measured each, total RAM of all
/// its processes: wry's defaults 67 MB → 44.8 MB). The first line is what wry passes by default
/// (ours replace it, so it's repeated).
const BROWSER_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection",
    // A settings page needs no background updates, sync or spare renderers (−3 MB).
    " --disable-background-networking --disable-component-update --disable-sync",
    " --renderer-process-limit=1",
    // Draw in software: a still page doesn't need the GPU, whose process alone was 19 MB (−10 MB).
    " --disable-gpu",
    // Fold what's left of the GPU process and the network process into the main one (−9 MB).
    " --in-process-gpu --enable-features=NetworkServiceInProcess2",
);

thread_local! {
    // The page, once built. A thread-local because window messages and the page's messages both
    // arrive on this (the only UI) thread and need to reach it. `RefCell` = borrow-checked at
    // run time instead of compile time.
    static WEBVIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
}

fn main() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        // Single instance: if the window is already open, bring it forward instead.
        // (The mutex is released by Windows when this process exits.)
        let _mutex = CreateMutexW(None, false, w!("Local\\KiradockSettings"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(hwnd) = FindWindowW(CLASS, None) {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(());
        }

        let hwnd = create_window()?;
        let webview = build_page(hwnd).map_err(|e| {
            show_error(&format!(
                "The settings window needs Microsoft Edge WebView2, which comes with Windows 11.\n\n{e}"
            ));
            windows::core::Error::empty()
        })?;
        WEBVIEW.with(|w| *w.borrow_mut() = Some(webview));

        // The usual Windows message loop: wait for a message, hand it to the window procedure.
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Close the page before the process ends, so the engine shuts down cleanly.
        WEBVIEW.with(|w| w.borrow_mut().take());
    }
    Ok(())
}

/// A normal resizable window, hidden until the page has loaded (no white flash), centred on the
/// monitor under the mouse (where the Kiradock menu was).
unsafe fn create_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The dock's own icon from its exe would be nicer; the default app icon for now.
            hIcon: LoadIconW(None, IDI_APPLICATION)?,
            ..Default::default()
        };
        RegisterClassW(&class);

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut dpi, mut unused) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
        let scale = |v: i32| v * dpi as i32 / 96;
        let work = info.rcWork;
        let (w, h) = (
            scale(WIDTH).min(work.right - work.left),
            scale(HEIGHT).min(work.bottom - work.top),
        );
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS,
            w!("Kiradock Settings"),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        style_frame(hwnd);
        Ok(hwnd)
    }
}

/// A dark title bar in dark mode, like Windows' own apps.
///
/// No Mica (the tinted-wallpaper backdrop of Windows' Settings): it needs a transparent page, and
/// a transparent page needs the engine's GPU drawing — 7.1 measured that at +15 MB (60 vs 45 MB).
/// Solid Windows 11 colours instead (the page's `--bg`).
unsafe fn style_frame(hwnd: HWND) {
    unsafe {
        let dark = BOOL::from(apps_use_dark_mode());
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as _,
            size_of::<BOOL>() as u32,
        );
    }
}

/// Windows' "Choose your app mode" (Settings → Personalization → Colors): dark unless it says light.
fn apps_use_dark_mode() -> bool {
    let mut light: u32 = 1;
    let mut size = size_of::<u32>() as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut light as *mut u32 as _),
            Some(&mut size),
        )
    };
    read.is_ok() && light == 0
}

/// wry wants "something that has a window handle" (the `raw-window-handle` crate's trait, shared by
/// all Rust windowing libraries). Our window is a bare HWND, so we wrap it and say how to get it.
struct Parent(HWND);

impl HasWindowHandle for Parent {
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let handle = NonZeroIsize::new(self.0.0 as isize).ok_or(HandleError::Unavailable)?;
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(handle));
        // Safe here: the window outlives the page (the page is dropped first, in `main`).
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

/// Build the WebView2 page inside the window. wry fills the window with it and keeps it sized.
fn build_page(hwnd: HWND) -> wry::Result<WebView> {
    // WebView2 keeps a profile folder (cache, cookies). Default is next to the exe; keep it with
    // the dock's other local data instead.
    let data = std::env::var_os("LOCALAPPDATA").map(|d| {
        std::path::PathBuf::from(d)
            .join("Kiradock")
            .join("WebView2")
    });
    let mut context = WebContext::new(data);
    let dock = config::Dock::load();
    // The page reads its starting values from `window.kd` (set before any of its own script runs).
    let init = format!(
        "window.kd = {{ magnification: {}, hover_trail: {}, mode: \"{}\", overlay_size: {}, \
         reserve_size: {}, taskbar: \"{}\", start_with_windows: {} }};",
        dock.magnification,
        dock.hover_trail,
        dock.mode,
        dock.overlay_size,
        dock.reserve_size,
        dock.taskbar,
        autostart::enabled(),
    );
    let hwnd_value = hwnd.0 as isize; // closures below must be 'static: copy the handle as a number
    WebViewBuilder::new_with_web_context(&mut context)
        .with_html(PAGE)
        .with_initialization_script(init)
        // The page's own background (page.html `--bg`), so even the very first frame matches.
        .with_background_color(if apps_use_dark_mode() {
            (0x20, 0x20, 0x20, 255)
        } else {
            (0xf3, 0xf3, 0xf3, 255)
        })
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(false)
        .with_default_context_menus(cfg!(debug_assertions))
        .with_browser_accelerator_keys(false)
        .with_general_autofill_enabled(false)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_ipc_handler(|request| on_message(request.body()))
        .with_on_page_load_handler(move |event, _url| {
            if let PageLoadEvent::Finished = event {
                // Show the window only now that there's something in it.
                let hwnd = HWND(hwnd_value as _);
                unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        })
        .build(&Parent(hwnd))
}

/// A message from the page (`window.ipc.postMessage(...)`). Format: `set <key> <value>`.
fn on_message(text: &str) {
    let mut parts = text.splitn(3, ' ');
    let reply = match (parts.next(), parts.next(), parts.next()) {
        // Start with Windows lives in the registry, not config.toml (see autostart.rs).
        (Some("set"), Some("start_with_windows"), Some(on)) => autostart::set(on == "true"),
        (Some("set"), Some(key), Some(value)) => config::set(key, value),
        _ => Err(format!("Unknown message: {text}")),
    };
    if let Err(e) = &reply {
        eprintln!("settings: {e}");
    }
    // Tell the page how it went (it shows a short "Saved" or the problem).
    let js = match reply {
        Ok(()) => "kdSaved(null)".to_owned(),
        Err(e) => format!("kdSaved({})", js_string(&e)),
    };
    WEBVIEW.with(|w| {
        // `try_borrow`: never panic if the page somehow messages us mid-borrow.
        if let Ok(guard) = w.try_borrow()
            && let Some(webview) = guard.as_ref()
        {
            let _ = webview.evaluate_script(&js);
        }
    });
}

/// `text` as a JavaScript string literal.
fn js_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn show_error(text: &str) {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("Kiradock Settings"),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Our window's messages. (wry also watches it, to keep the page the size of the window.)
extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_GETMINMAXINFO => {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd).max(96) as i32;
                info.ptMinTrackSize = POINT {
                    x: MIN_WIDTH * dpi / 96,
                    y: MIN_HEIGHT * dpi / 96,
                };
                LRESULT(0)
            }
            // Dragged to a monitor with another scale: take the size Windows suggests.
            WM_DPICHANGED => {
                let r = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                LRESULT(0)
            }
            // Minimized: let the engine drop caches it can rebuild. Back: normal again.
            WM_SIZE => {
                let level = if wparam.0 == SIZE_MINIMIZED as usize {
                    MemoryUsageLevel::Low
                } else {
                    MemoryUsageLevel::Normal
                };
                WEBVIEW.with(|w| {
                    if let Ok(guard) = w.try_borrow()
                        && let Some(webview) = guard.as_ref()
                    {
                        let _ = webview.set_memory_usage_level(level);
                    }
                });
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

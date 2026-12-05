// the app's settings window (Phase 7): a normal Windows window with a WebView2 page in it.
//
// It's its own program on purpose: the browser engine (WebView2 = the Edge engine that comes with
// Windows 11) never touches the dock's process, and the whole thing exits when the window closes —
// it costs nothing while you aren't changing settings. The page edits config.toml; the dock already
// watches that file and applies changes live, so the two never need to talk to each other directly.
// (One exception, `top_fit`: the top bar card asks the running bar which widgets got no room.)
//
// Started by the dock (app menu → Settings) as the settings exe from the dock's folder.
// A second start just brings the open window to the front.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The app's name: the dock's brand.rs, compiled into this program too.
#[macro_use]
#[path = "../../src/brand.rs"]
mod brand;
mod apps;
mod autostart;
mod config;
mod icons;
mod sections;
mod themes;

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
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, GetDpiForWindow,
    GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};
use wry::{MemoryUsageLevel, PageLoadEvent, WebContext, WebView, WebViewBuilder};
use wry::{WebViewBuilderExtWindows, WebViewExtWindows};

const CLASS: PCWSTR = wide!(crate::brand::ID, "Settings");
/// Window size in logical pixels (× the monitor's scale).
const WIDTH: i32 = 860; // room for the little dock on the Sections page (7.3)
const HEIGHT: i32 = 640;
const MIN_WIDTH: i32 = 520;
const MIN_HEIGHT: i32 = 380;

/// Load the next app icon for the Sections page (one per message, see icons.rs).
const ICON_MSG: u32 = WM_APP + 1;
/// How often we look whether the dock changed config.toml's sections (ms). Only the file's
/// time is read unless it changed.
const WATCH_TIMER: usize = 1;
const WATCH_MS: u32 = 800;
/// From a second start with `--page sections` (the dock's "Edit sections…") or `--page tips`
/// (its "Tips & tricks…", 8.9): show that page; WPARAM = its index in `REOPEN_PAGES`.
/// (`--page apps` opens Pin apps first, on a fresh start.)
const PAGE_MSG: u32 = WM_APP + 2;
const REOPEN_PAGES: [&str; 2] = ["sections", "tips"];
/// Sent to the dock's top bar (8.0d; the dock's `TOP_FIT_MSG` in src/app/topbar.rs): how many of
/// its widgets got no room? It answers that count + 1.
const TOP_FIT_MSG: u32 = WM_APP + 19;

/// `--page <name>` on the command line, if any.
fn page_arg() -> String {
    std::env::args()
        .skip_while(|a| a != "--page")
        .nth(1)
        .unwrap_or_default()
}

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

/// `BROWSER_ARGS`, plus in debug builds the DevTools port named by `<ENV>_DEBUG_PORT`, so
/// tests can drive the page from outside (clicks, drags) without the real mouse.
fn browser_args() -> String {
    match std::env::var(crate::brand::env("DEBUG_PORT")) {
        Ok(port) if cfg!(debug_assertions) => {
            format!("{BROWSER_ARGS} --remote-debugging-port={port}")
        }
        _ => BROWSER_ARGS.to_owned(),
    }
}

thread_local! {
    // The page, once built. A thread-local because window messages and the page's messages both
    // arrive on this (the only UI) thread and need to reach it. `RefCell` = borrow-checked at
    // run time instead of compile time.
    static WEBVIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    /// Our window (for messages to ourselves from the page's handlers).
    static WINDOW: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// The Sections page has been opened: it wants app icons (none are loaded before that).
    static ICONS_WANTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn main() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        // The shell's icons (icons.rs) are COM objects: this thread must say how it uses COM.
        // (WebView2 wants the same "apartment" kind, so whoever asks first, it works.)
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        // Single instance: if the window is already open, bring it forward instead.
        // (The mutex is released by Windows when this process exits.)
        let _mutex = CreateMutexW(None, false, wide!("Local\\", crate::brand::ID, "Settings"))?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(hwnd) = FindWindowW(CLASS, None) {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                if let Some(i) = REOPEN_PAGES.iter().position(|p| *p == page_arg()) {
                    let _ = PostMessageW(Some(hwnd), PAGE_MSG, WPARAM(i), LPARAM(0));
                }
            }
            return Ok(());
        }

        let hwnd = create_window()?;
        WINDOW.set(hwnd.0 as isize);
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
/// monitor under the mouse (where the app menu was).
unsafe fn create_window() -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The app's icon, built into this exe (build.rs); `set_icons` picks the sizes.
            hIcon: LoadIconW(Some(instance.into()), ICON)?,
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
            wide!(crate::brand::NAME, " Settings"),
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
        set_icons(hwnd);
        Ok(hwnd)
    }
}

/// The app icon's resource number in this exe (build.rs writes it).
const ICON: PCWSTR = PCWSTR(1 as _);

/// The title bar's and Alt+Tab's icons at the window's scale, each drawn for its size (the
/// class icon alone gets shrunk, blurry). Again when the window moves to another scale.
fn set_icons(hwnd: HWND) {
    unsafe {
        let dpi = GetDpiForWindow(hwnd).max(96);
        let Ok(instance) = GetModuleHandleW(None) else {
            return;
        };
        for (which, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let side = GetSystemMetricsForDpi(metric, dpi);
            let Ok(icon) = LoadImageW(
                Some(instance.into()),
                ICON,
                IMAGE_ICON,
                side,
                side,
                LR_SHARED,
            ) else {
                continue;
            };
            let _ = SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(which as usize)),
                Some(LPARAM(icon.0 as isize)),
            );
        }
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
            .join(crate::brand::ID)
            .join("WebView2")
    });
    let mut context = WebContext::new(data);
    let dock = config::Dock::load();
    // The Sections page's model (7.3), or why there's none.
    let (sections, problem) = match sections::model() {
        Ok(model) => (model, "null".to_owned()),
        Err(e) => ("null".to_owned(), js_string(&e)),
    };
    // The page reads its starting values from `window.kd` (set before any of its own script runs).
    let init = format!(
        "window.kd = {{ magnification: {}, hover_trail: {}, mode: \"{}\", keep_up: {}, \
         overlay_size: {}, reserve_size: {}, taskbar: \"{}\", start_with_windows: {}, top_bar: {}, \
         top_bar_trail: {}, top_bar_effects: {}, top_bar_clock: \"{}\", sections: {sections}, \
         sections_problem: {problem}, drives: {}, system_drive: {}, page: {} }};",
        dock.magnification,
        dock.hover_trail,
        dock.mode,
        dock.keep_up,
        dock.overlay_size,
        dock.reserve_size,
        dock.taskbar,
        autostart::enabled(),
        dock.top_bar,
        dock.top_bar_trail,
        dock.top_bar_effects,
        dock.top_bar_clock,
        sections::drives(),
        js_string(&std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into())),
        // `--page sections` opens that page first.
        js_string(&page_arg()),
    );
    let hwnd_value = hwnd.0 as isize; // closures below must be 'static: copy the handle as a number
    WebViewBuilder::new_with_web_context(&mut context)
        .with_html(
            PAGE.replace("{{APP_NAME}}", crate::brand::NAME)
                .replace("{{EXE}}", crate::brand::EXE),
        )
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
        .with_additional_browser_args(browser_args())
        .with_ipc_handler(|request| on_message(request.body()))
        .with_on_page_load_handler(move |event, _url| {
            if let PageLoadEvent::Finished = event {
                // Show the window only now that there's something in it.
                let hwnd = HWND(hwnd_value as _);
                unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                    let _ = SetForegroundWindow(hwnd);
                    // From now on, follow the dock's edits.
                    SetTimer(Some(hwnd), WATCH_TIMER, WATCH_MS, None);
                }
            }
        })
        .build(&Parent(hwnd))
}

/// A message from the page (`window.ipc.postMessage(...)`): `set <key> <value>`, or from the
/// Sections page `layout` + a new line + the layout (sections.rs), or `undo`.
fn on_message(text: &str) {
    if let Some(layout) = text.strip_prefix("layout\n") {
        return send_sections(sections::apply(layout));
    }
    if text == "undo" {
        return send_sections(sections::undo());
    }
    if text == "icons" {
        // The Sections page was opened for the first time.
        ICONS_WANTED.set(true);
        return load_icons();
    }
    if text == "theme" {
        // The Theme page was opened (every time: a theme file saved meanwhile shows up).
        return run_script(&format!("kdTheme({})", themes::page_json()));
    }
    if text == "topfit" {
        return run_script(&format!("kdTopFit({})", top_fit()));
    }
    if text == "open themes" {
        if let Err(e) = themes::open_folder() {
            run_script(&format!("kdSaved({})", js_string(&e)));
        }
        return;
    }
    if text == "apps" {
        // The Pin apps page was opened for the first time: the Start menu's apps.
        ICONS_WANTED.set(true);
        return run_script(&format!("kdApps({})", apps::list_json()));
    }
    if let Some(ids) = text.strip_prefix("appicons\n") {
        // Rows of the Pin apps page that came into view.
        let wanted = ids
            .lines()
            .filter_map(apps::find)
            .map(|(id, exe)| icons::Wanted {
                key: format!("app:{id}"),
                folder_id: id,
                shortcut: String::new(),
                app_id: String::new(),
                exe,
            })
            .collect();
        icons::want(wanted);
        return load_icons();
    }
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
    run_script(&match reply {
        Ok(()) => "kdSaved(null)".to_owned(),
        Err(e) => format!("kdSaved({})", js_string(&e)),
    });
}

/// How many of the top bar's widgets the dock had no room for, or -1 when there's no bar to ask
/// (it's off, or the dock isn't running). The bar answers from what it last laid out; a
/// timeout keeps a busy dock from freezing this window.
fn top_fit() -> i64 {
    unsafe {
        let Ok(bar) = FindWindowW(wide!(crate::brand::ID, "TopBar"), PCWSTR::null()) else {
            return -1;
        };
        let mut answer = 0usize;
        let sent = SendMessageTimeoutW(
            bar,
            TOP_FIT_MSG,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            300,
            Some(&mut answer),
        );
        if sent.0 == 0 || answer == 0 {
            return -1;
        }
        answer as i64 - 1
    }
}

/// Hand the Sections page its model after a save: the new one, or on a problem the file's
/// current one (so the page always ends up showing what's really saved) and what went wrong.
fn send_sections(result: std::result::Result<String, String>) {
    let js = match result {
        Ok(model) => format!("kdSections({model}, null)"),
        Err(e) => {
            eprintln!("settings: {e}");
            let model = sections::model().unwrap_or_else(|_| "null".into());
            format!("kdSections({model}, {})", js_string(&e))
        }
    };
    run_script(&js);
    // New apps in it: their icons follow.
    load_icons();
}

/// Start loading the icons the page doesn't have yet (one per `ICON_MSG`) — once the
/// Sections page has been opened.
fn load_icons() {
    if ICONS_WANTED.get() {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(WINDOW.get() as _)),
                ICON_MSG,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// Run some JavaScript in the page.
fn run_script(js: &str) {
    WEBVIEW.with(|w| {
        // `try_borrow`: never panic if the page somehow messages us mid-borrow.
        if let Ok(guard) = w.try_borrow()
            && let Some(webview) = guard.as_ref()
        {
            let _ = webview.evaluate_script(js);
        }
    });
}

/// `text` as a JavaScript string literal (also valid JSON).
pub fn js_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push(' '),
            // Fine in JSON, but older JavaScript ends a line there.
            '\u{2028}' | '\u{2029}' => out.push(' '),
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
            wide!(crate::brand::NAME, " Settings"),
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
                set_icons(hwnd);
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
            ICON_MSG => {
                // ~24 px at 100% scale; the page draws them at 22.
                let size = (24 * GetDpiForWindow(hwnd).max(96) / 96) as i32;
                if let Some(js) = icons::next(size) {
                    if !js.is_empty() {
                        run_script(&js);
                    }
                    let _ = PostMessageW(Some(hwnd), ICON_MSG, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            PAGE_MSG => {
                if let Some(page) = REOPEN_PAGES.get(wparam.0) {
                    run_script(&format!(
                        "document.querySelector('nav a[data-page=\"{page}\"]')?.click()"
                    ));
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == WATCH_TIMER => {
                if let Some(model) = sections::changed_outside() {
                    send_sections(Ok(model));
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

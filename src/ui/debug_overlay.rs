//! `--debug-windows`: a panel in the top-left corner listing the windows the tracker sees,
//! plus the same list printed to the console on every change. A development tool for checking
//! the filter rules against the real taskbar; it doesn't exist unless the flag is given.
//!
//! The window is click-through (WS_EX_LAYERED + WS_EX_TRANSPARENT: mouse input goes to
//! whatever is underneath), so it can stay up while you use the apps it lists.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ROUNDED_RECT, ID2D1DeviceContext,
};
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

use crate::apps::tracker::Tracker;
use crate::render::{Renderer, rgba};

/// Panel size and text metrics, logical pixels.
const WIDTH: f32 = 640.0;
const PAD: f32 = 12.0;
const LINE: f32 = 19.0;
const MAX_LINES: usize = 30;
const HEIGHT: f32 = PAD * 2.0 + LINE * (MAX_LINES as f32 + 2.0);

struct Overlay {
    renderer: Renderer,
    text: IDWriteTextFormat,
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
}

pub fn create() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = wide!(crate::brand::ID, "DebugOverlay");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class_name,
            lpfnWndProc: Some(wndproc),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_TOOLWINDOW
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_LAYERED
                | WS_EX_TRANSPARENT,
            class_name,
            wide!(crate::brand::NAME, " debug overlay"),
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
        // A layered window stays invisible until it's given an opacity.
        SetLayeredWindowAttributes(hwnd, Default::default(), 255, LWA_ALPHA)?;

        // Top-left corner of the work area, sized for this monitor's scaling.
        let dpi = GetDpiForWindow(hwnd);
        let scale = |v: f32| (v * dpi as f32 / 96.0).round() as i32;
        let mut work = RECT::default();
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
        let (width, height) = (scale(WIDTH), scale(HEIGHT));
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            work.left + scale(PAD),
            work.top + scale(PAD),
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        )?;

        let renderer = Renderer::new(hwnd, width as u32, height as u32, dpi as f32, None)?;
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let text = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            13.0,
            w!("en-us"),
        )?;
        text.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        OVERLAY.with(|o| *o.borrow_mut() = Some(Overlay { renderer, text }));
    }
    Ok(())
}

/// Redraw the panel and print the list. No-op without `--debug-windows`.
pub fn update(tracker: &Tracker) {
    OVERLAY.with(|o| {
        if let Some(overlay) = o.borrow().as_ref() {
            print_list(tracker);
            let drawn = overlay
                .renderer
                .draw_with(|dc, _size| paint(dc, &overlay.text, tracker));
            if let Err(e) = drawn {
                eprintln!("debug overlay draw failed: {e}");
            }
        }
    });
}

fn paint(dc: &ID2D1DeviceContext, text: &IDWriteTextFormat, tracker: &Tracker) -> Result<()> {
    let shown = tracker.windows.len().min(MAX_LINES);
    let extra = tracker.windows.len() - shown;
    let rows = 1 + shown + usize::from(extra > 0); // header + windows + "...and N more"
    let panel_bottom = PAD * 2.0 + LINE * rows as f32;

    unsafe {
        let panel = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.5,
                top: 0.5,
                right: WIDTH - 0.5,
                bottom: panel_bottom,
            },
            radiusX: 10.0,
            radiusY: 10.0,
        };
        dc.FillRoundedRectangle(
            &panel,
            &dc.CreateSolidColorBrush(&rgba(0x14141C, 0.88), None)?,
        );
        dc.DrawRoundedRectangle(
            &panel,
            &dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 0.18), None)?,
            1.0,
            None,
        );

        let mut y = PAD;
        let header = format!(
            "{} tracker: {} window{}    \u{25B6} = focused",
            crate::brand::NAME,
            tracker.windows.len(),
            if tracker.windows.len() == 1 { "" } else { "s" }
        );
        draw_text(dc, text, &header, PAD, y, WIDTH - PAD, rgba(0xFFFFFF, 0.95))?;

        for win in tracker.windows.iter().take(shown) {
            y += LINE;
            let focused = tracker.foreground == Some(win.hwnd);
            let (marker, color) = if focused {
                ("\u{25B6}", rgba(0x8AB4FF, 1.0))
            } else {
                ("", rgba(0xFFFFFF, 0.85))
            };
            draw_text(dc, text, marker, PAD, y, PAD + 14.0, color)?;
            let exe_color = if focused { color } else { rgba(0xFFFFFF, 0.55) };
            draw_text(
                dc,
                text,
                win.exe_name(),
                PAD + 16.0,
                y,
                PAD + 166.0,
                exe_color,
            )?;
            draw_text(dc, text, &win.title, PAD + 172.0, y, WIDTH - PAD, color)?;
        }
        if extra > 0 {
            y += LINE;
            let more = format!("\u{2026} and {extra} more");
            draw_text(dc, text, &more, PAD, y, WIDTH - PAD, rgba(0xFFFFFF, 0.55))?;
        }
    }
    Ok(())
}

/// One line of text between `left` and `right`, clipped (no wrapping).
fn draw_text(
    dc: &ID2D1DeviceContext,
    format: &IDWriteTextFormat,
    s: &str,
    left: f32,
    top: f32,
    right: f32,
    color: D2D1_COLOR_F,
) -> Result<()> {
    // Windows APIs take UTF-16; Rust strings are UTF-8. HSTRING converts.
    let wide = HSTRING::from(s);
    let rect = D2D_RECT_F {
        left,
        top,
        right,
        bottom: top + LINE,
    };
    unsafe {
        let brush = dc.CreateSolidColorBrush(&color, None)?;
        dc.DrawText(
            &wide,
            format,
            &rect,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
    Ok(())
}

fn print_list(tracker: &Tracker) {
    println!("--- {} tracked windows ---", tracker.windows.len());
    for win in &tracker.windows {
        let mark = if tracker.foreground == Some(win.hwnd) {
            ">"
        } else {
            " "
        };
        println!(
            "{mark} {:<24} {:<44} {}",
            win.exe_name(),
            win.app_id,
            win.title
        );
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

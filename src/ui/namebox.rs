//! A small box for typing a name (4.4c: naming a new section, renaming one), until the
//! settings window (Phase 7) exists.
//!
//! A plain Win32 popup with Windows' own single-line EDIT control in it: typing, selecting,
//! copy / paste, undo and IME input all come for free, and it costs nothing when it's not
//! open (the window exists only while you type). Dark colours to match the dark menus; on
//! Windows 11, DWM rounds its corners.
//!
//! `ask` is *modal*, like a menu: it runs its own message loop until you're done — Enter
//! keeps the name, Esc cancels, clicking anywhere else keeps it too (like renaming a file in
//! Explorer). Our window procedures still get their messages meanwhile.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

// Sizes in logical px.
const WIDTH: f32 = 240.0;
const HEIGHT: f32 = 66.0;
const PAD: f32 = 10.0;
/// The label line ("New section") at the top, then the text field under it.
const LABEL_H: f32 = 18.0;
const FIELD_H: f32 = 28.0;
/// Text inside the field starts this far in.
const FIELD_INSET: f32 = 8.0;
const LABEL_FONT: f32 = 12.0;
const TEXT_FONT: f32 = 14.0;
/// Gap between the box and the icon it's for.
const GAP: f32 = 6.0;

// Colours, as GDI wants them: 0x00BBGGRR.
const fn rgb(c: u32) -> COLORREF {
    COLORREF(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF))
}
const BACKGROUND: COLORREF = rgb(0x2B2B2B);
const BORDER: COLORREF = rgb(0x454545);
const FIELD: COLORREF = rgb(0x1E1E1E);
const TEXT: COLORREF = rgb(0xFFFFFF);
const LABEL: COLORREF = rgb(0xA8A8A8);
/// The underline of the focused field, like Windows 11's text boxes (the dock's focus blue).
const ACCENT: COLORREF = rgb(0x8AB4FF);

// EDIT control messages (winuser.h). The `windows` crate keeps them behind its
// Win32_UI_Controls feature, a big API area we'd compile in for two numbers.
const EM_SETSEL: u32 = 0x00B1;
const EM_LIMITTEXT: u32 = 0x00C5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Open,
    Keep,
    Cancel,
}

/// What the box's window procedure needs to paint. Only one box is ever open.
struct Paint {
    label: String,
    scale: f32,
    label_font: HFONT,
    background: HBRUSH,
    field: HBRUSH,
    accent: HBRUSH,
}

thread_local! {
    static OUTCOME: Cell<Outcome> = const { Cell::new(Outcome::Open) };
    static PAINT: RefCell<Option<Paint>> = const { RefCell::new(None) };
}

/// Ask for a name: a box titled `label`, holding `initial` (selected, so typing replaces it),
/// at most `max` characters. Its bottom edge goes `GAP` above `at` (screen px), centred on
/// it. Returns the trimmed name, or `None` if cancelled or left empty.
pub fn ask(owner: HWND, label: &str, initial: &str, max: usize, at: POINT) -> Option<String> {
    match unsafe { run(owner, label, initial, max, at) } {
        Ok(name) => name,
        Err(e) => {
            eprintln!("name box failed: {e}");
            None
        }
    }
}

unsafe fn run(
    owner: HWND,
    label: &str,
    initial: &str,
    max: usize,
    at: POINT,
) -> Result<Option<String>> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("KiradockNameBox");
        let wc = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: class,
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc); // fails harmlessly the second time (already registered)

        let scale = GetDpiForWindow(owner) as f32 / 96.0;
        let px = |v: f32| (v * scale).round() as i32;
        let (w, h) = (px(WIDTH), px(HEIGHT));
        // Centred above `at`, kept on its monitor.
        let mut x = at.x - w / 2;
        let y = at.y - px(GAP) - h;
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let m = info.rcMonitor;
            x = x.clamp(m.left + px(GAP), (m.right - px(GAP) - w).max(m.left));
        }
        // No taskbar button (tool window), above the dock (topmost).
        let popup = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class,
            w!("Kiradock name"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )?;
        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            popup,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corners as *const _ as _,
            size_of_val(&corners) as u32,
        );
        let _ = DwmSetWindowAttribute(
            popup,
            DWMWA_BORDER_COLOR,
            &BORDER as *const _ as _,
            size_of::<COLORREF>() as u32,
        );

        let label_font = font(px(LABEL_FONT));
        let text_font = font(px(TEXT_FONT));
        PAINT.set(Some(Paint {
            label: label.to_owned(),
            scale,
            label_font,
            background: CreateSolidBrush(BACKGROUND),
            field: CreateSolidBrush(FIELD),
            accent: CreateSolidBrush(ACCENT),
        }));

        // The text field: Windows' EDIT control, as tall as one line of its font, centred in
        // the field we paint around it.
        let line = px(TEXT_FONT * 1.4);
        let field_top = PAD + LABEL_H;
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            &HSTRING::from(initial),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            px(PAD + FIELD_INSET),
            px(field_top) + (px(FIELD_H) - line) / 2,
            px(WIDTH - 2.0 * (PAD + FIELD_INSET)),
            line,
            Some(popup),
            None,
            Some(instance.into()),
            None,
        )?;
        SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(text_font.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(edit, EM_LIMITTEXT, Some(WPARAM(max)), None);
        SendMessageW(edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));

        OUTCOME.set(Outcome::Open);
        let _ = ShowWindow(popup, SW_SHOW);
        // We just had a menu open, so we're the foreground app and may take the focus.
        let _ = SetForegroundWindow(popup);
        let _ = SetFocus(Some(edit));

        let mut msg = MSG::default();
        while OUTCOME.get() == Outcome::Open {
            let got = GetMessageW(&mut msg, None, 0, 0);
            if got.0 <= 0 {
                // WM_QUIT (or an error): put it back for the main loop, and give up.
                if got.0 == 0 {
                    PostQuitMessage(msg.wParam.0 as i32);
                }
                OUTCOME.set(Outcome::Cancel);
                break;
            }
            if msg.message == WM_KEYDOWN && msg.hwnd == edit {
                // Caught before `TranslateMessage`, so the EDIT never sees them (no beep).
                match msg.wParam.0 as u16 {
                    k if k == VK_RETURN.0 => {
                        OUTCOME.set(Outcome::Keep);
                        continue;
                    }
                    k if k == VK_ESCAPE.0 => {
                        OUTCOME.set(Outcome::Cancel);
                        continue;
                    }
                    _ => {}
                }
            }
            // A click anywhere outside the box ends it, keeping the name. (Windows also
            // tells us when another app is activated: see WM_ACTIVATE.) The click still goes
            // where it was meant to.
            let press = matches!(
                msg.message,
                WM_LBUTTONDOWN
                    | WM_RBUTTONDOWN
                    | WM_MBUTTONDOWN
                    | WM_NCLBUTTONDOWN
                    | WM_NCRBUTTONDOWN
            );
            if press && msg.hwnd != popup && msg.hwnd != edit {
                OUTCOME.set(Outcome::Keep);
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let mut text = vec![0u16; GetWindowTextLengthW(edit) as usize + 1];
        let n = GetWindowTextW(edit, &mut text) as usize;
        let name = String::from_utf16_lossy(&text[..n]).trim().to_owned();
        let _ = DestroyWindow(popup); // and the EDIT with it (child windows go too)
        if let Some(p) = PAINT.take() {
            let _ = DeleteObject(p.label_font.into());
            let _ = DeleteObject(p.background.into());
            let _ = DeleteObject(p.field.into());
            let _ = DeleteObject(p.accent.into());
        }
        let _ = DeleteObject(text_font.into());
        Ok((OUTCOME.get() == Outcome::Keep && !name.is_empty()).then_some(name))
    }
}

/// Segoe UI (Windows' UI font) at `height` px.
unsafe fn font(height: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -height, // negative = the letters' height, not the cell's
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                PAINT.with_borrow(|p| {
                    if let Some(p) = p {
                        paint(dc, hwnd, p);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1), // WM_PAINT fills everything
            // The EDIT asks how to colour itself: light text on the field's colour.
            WM_CTLCOLOREDIT => {
                let dc = HDC(wparam.0 as *mut _);
                SetTextColor(dc, TEXT);
                SetBkColor(dc, FIELD);
                let brush = PAINT.with_borrow(|p| p.as_ref().map(|p| p.field));
                LRESULT(brush.map_or(0, |b| b.0 as isize))
            }
            // Another window took over (Alt+Tab, a click in another app): done, keep the name.
            WM_ACTIVATE => {
                if wparam.0 & 0xFFFF == WA_INACTIVE as usize && OUTCOME.get() == Outcome::Open {
                    OUTCOME.set(Outcome::Keep);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                OUTCOME.set(Outcome::Cancel);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Background, the label, the text field with its accent underline.
unsafe fn paint(dc: HDC, hwnd: HWND, p: &Paint) {
    unsafe {
        let px = |v: f32| (v * p.scale).round() as i32;
        let mut all = RECT::default();
        let _ = GetClientRect(hwnd, &mut all);
        FillRect(dc, &all, p.background);
        let field_top = px(PAD + LABEL_H);
        let field = RECT {
            left: px(PAD),
            top: field_top,
            right: all.right - px(PAD),
            bottom: field_top + px(FIELD_H),
        };
        FillRect(dc, &field, p.field);
        let line = RECT {
            top: field.bottom - px(2.0),
            ..field
        };
        FillRect(dc, &line, p.accent);
        let old = SelectObject(dc, p.label_font.into());
        SetTextColor(dc, LABEL);
        SetBkMode(dc, TRANSPARENT);
        let mut label: Vec<u16> = p.label.encode_utf16().collect();
        let mut rect = RECT {
            left: px(PAD),
            top: px(PAD) - px(2.0),
            right: all.right - px(PAD),
            bottom: field_top,
        };
        DrawTextW(
            dc,
            &mut label,
            &mut rect,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
    }
}

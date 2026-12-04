//! the app's own tray icon (3.4 part 2): the logo in Windows' notification area —
//! with the taskbar hidden, that's the hidden-icons flyout our `^` opens. Clicking it (left or
//! right) opens the app menu, like TranslucentTB's tray icon: a way to reach the dock's
//! settings that doesn't depend on hitting the bar.
//!
//! The icon is drawn in code, not loaded from a file: the same logo as the Start button
//! (ui/logo.rs), rasterized into a 32-bit image with a few lines of maths. No image file, no
//! resource compiler, no extra dependency — and it's redrawn crisp for each DPI / theme.
//!
//! Windows remembers tray icons by (window, id). Explorer forgets them all when it restarts,
//! so the app calls `add` again on "TaskbarCreated".

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXSMICON, WM_APP, WM_CONTEXTMENU,
};

/// The message Windows sends our window when something happens on the icon.
pub const CALLBACK_MSG: u32 = WM_APP + 8;
/// Our icon's number (we only have one).
const ID: u32 = 1;
/// Enter / Space on the icon (keyboard "click"). `NIN_SELECT | 1`, not in the windows crate.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// The logo's colour: the app icon's on the dark flyout, its deep blue on the light one (the
/// light one would fade into it). The tray icon is the app's logo, so it doesn't follow the
/// theme (6.1).
const ACCENT: u32 = crate::ui::logo::MARK;
const ACCENT_LIGHT: u32 = crate::ui::logo::MARK_LIGHT;
/// How much of the icon's width the logo fills (it's wider than tall: use the width).
const FILL: f32 = 0.98;

/// The icon's pixels for the Windows mode.
fn logo_pixels(size: usize, dark: bool) -> Vec<u32> {
    crate::ui::logo::pixels(size, if dark { ACCENT } else { ACCENT_LIGHT }, FILL)
}

thread_local! {
    /// The icon handed to Windows and what it was drawn for (size px, dark theme). We own the
    /// handle (Windows copies it), so the old one is freed when it's replaced.
    static ICON: Cell<Option<(HICON, i32, bool)>> = const { Cell::new(None) };
}

/// The record that names our icon to Windows; callers fill in what they're changing.
fn record(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    }
}

/// Put the icon in the tray (at startup, and again after Explorer restarts).
pub fn add(hwnd: HWND) {
    let (size, dark) = wanted(hwnd);
    let Some(icon) = make_icon(size, dark) else {
        eprintln!("tray icon: couldn't draw the icon");
        return;
    };
    let mut d = record(hwnd);
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    d.uCallbackMessage = CALLBACK_MSG;
    d.hIcon = icon;
    let tip: Vec<u16> = crate::brand::NAME.encode_utf16().collect();
    d.szTip[..tip.len()].copy_from_slice(&tip);
    unsafe {
        // Already there (our window survived an Explorer hiccup)? Then just update it.
        if !Shell_NotifyIconW(NIM_ADD, &d).as_bool() && !Shell_NotifyIconW(NIM_MODIFY, &d).as_bool()
        {
            eprintln!("tray icon: Windows refused it");
        }
        // Version 4 = the modern way of reporting clicks: one tidy message per action (select,
        // context menu) with the icon's screen position, instead of raw mouse messages.
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
    }
    replace_icon(icon, size, dark);
}

/// Redraw the icon if the DPI or the Windows light/dark mode changed. Cheap no-op otherwise
/// (WM_SETTINGCHANGE arrives for all sorts of settings).
pub fn refresh(hwnd: HWND) {
    let (size, dark) = wanted(hwnd);
    let current = ICON.get();
    if current.is_none() || current.is_some_and(|(_, s, d)| (s, d) == (size, dark)) {
        return; // not added (yet), or nothing to change
    }
    let Some(icon) = make_icon(size, dark) else {
        return;
    };
    let mut d = record(hwnd);
    d.uFlags = NIF_ICON;
    d.hIcon = icon;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
    replace_icon(icon, size, dark);
}

/// Pop up a warning notification from our tray icon (Windows 11 shows it as a toast). Used
/// when the config can't be read: a release build has no console to print that to. Call
/// after `add` — the notification hangs off the icon.
pub fn notify(hwnd: HWND, title: &str, text: &str) {
    let mut d = record(hwnd);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_WARNING;
    copy_text(&mut d.szInfoTitle, title);
    copy_text(&mut d.szInfo, text);
    unsafe {
        if !Shell_NotifyIconW(NIM_MODIFY, &d).as_bool() {
            eprintln!("tray icon: notification refused");
        }
    }
}

/// Copy `text` into a fixed-size UTF-16 field, cut to fit (the last slot stays 0 = the end).
fn copy_text(field: &mut [u16], text: &str) {
    let wide: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    field[..wide.len()].copy_from_slice(&wide);
}

/// Take the icon out of the tray (on exit; also from the panic hook, so it touches nothing but
/// Windows). Without this a dead icon would linger until the mouse passes over it.
pub fn remove(hwnd: HWND) {
    let d = record(hwnd);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &d);
    }
}

/// A CALLBACK_MSG arrived: if it asks for the menu, where to show it (screen px).
pub fn menu_at(wparam: WPARAM, lparam: LPARAM) -> Option<POINT> {
    // Version 4: the event is in lparam's low 16 bits; wparam holds the icon's (or for mouse
    // events the cursor's) x and y as two signed 16-bit numbers (negative on a left monitor).
    let event = (lparam.0 & 0xFFFF) as u32;
    matches!(event, NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU).then(|| POINT {
        x: (wparam.0 & 0xFFFF) as u16 as i16 as i32,
        y: ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
    })
}

/// The size Windows uses for small icons at our DPI (16 px at 100 %, 20 at 125 %...), and the
/// Windows light/dark mode.
fn wanted(hwnd: HWND) -> (i32, bool) {
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, crate::app::screen_dpi(hwnd)) };
    (size.clamp(16, 64), crate::ui::menu::system_uses_dark_mode())
}

fn replace_icon(icon: HICON, size: i32, dark: bool) {
    if let Some((old, ..)) = ICON.replace(Some((icon, size, dark))) {
        unsafe {
            let _ = DestroyIcon(old);
        }
    }
}

/// Turn our pixels into a Windows icon: a 32-bit colour image (with transparency) plus the
/// 1-bit mask every icon must have (all zeros = "use the colour image's alpha").
fn make_icon(size: i32, dark: bool) -> Option<HICON> {
    let pixels = logo_pixels(size as usize, dark);
    unsafe {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size, // negative = rows top to bottom, like our array
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        // Copy our pixels into the memory Windows gave us for the image.
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
        // 1-bit rows are padded to 16 bits (2 bytes).
        let side = size as usize;
        let mask_bits = vec![0u8; side.div_ceil(16) * 2 * side];
        let mask = CreateBitmap(size, size, 1, 1, Some(mask_bits.as_ptr() as *const _));
        let info = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&info);
        // The icon has its own copies of both images.
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_follows_the_windows_mode() {
        // The bubble's centre (logo point 0, −0.23) in a 32 px icon.
        let pixel = |dark: bool| {
            let px = logo_pixels(32, dark);
            let (x, y) = (16.0, 16.0 - 0.23 * 16.0 * FILL);
            px[y as usize * 32 + x as usize]
        };
        assert_eq!(pixel(true), 0xFF00_0000 | ACCENT);
        assert_eq!(pixel(false), 0xFF00_0000 | ACCENT_LIGHT);
    }

    #[test]
    fn menu_opens_on_select_and_context_menu_only() {
        // x = −5 (a monitor left of the main one), y = 1000.
        let wparam = WPARAM(((1000usize) << 16) | (-5i16 as u16 as usize));
        let p = menu_at(
            wparam,
            LPARAM(WM_CONTEXTMENU as isize | (ID as isize) << 16),
        );
        assert_eq!(p.map(|p| (p.x, p.y)), Some((-5, 1000)));
        assert!(menu_at(wparam, LPARAM(NIN_SELECT as isize)).is_some());
        assert!(menu_at(wparam, LPARAM(0x0200)).is_none()); // WM_MOUSEMOVE
    }
}

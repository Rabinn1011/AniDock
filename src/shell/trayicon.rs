//! Kiradock's own tray icon (3.4 part 2): a small sparkle in Windows' notification area —
//! with the taskbar hidden, that's the hidden-icons flyout our `^` opens. Clicking it (left or
//! right) opens the Kiradock menu, like TranslucentTB's tray icon: a way to reach the dock's
//! settings that doesn't depend on hitting the bar.
//!
//! The icon is drawn here in code, not loaded from a file: the same sparkle as the Start button
//! (ui/dock/paint.rs), rasterized into a 32-bit image with a few lines of maths. No image file, no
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
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_WARNING, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, SM_CXSMICON, WM_APP, WM_CONTEXTMENU,
};

use crate::ui::dock::SPARKLE_PINCH;

/// The message Windows sends our window when something happens on the icon.
pub const CALLBACK_MSG: u32 = WM_APP + 8;
/// Our icon's number (we only have one).
const ID: u32 = 1;
/// Enter / Space on the icon (keyboard "click"). `NIN_SELECT | 1`, not in the windows crate.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

/// The small twinkle: white on the dark flyout, deep blue on the light one (white would vanish).
/// The big sparkle: the default theme's accent. The tray icon is Kiradock's logo, so it
/// doesn't follow the theme (6.1).
const ACCENT: u32 = 0x8AB4FF;
const TWINKLE_DARK: u32 = 0xFFFFFF;
const TWINKLE_LIGHT: u32 = 0x2F55B8;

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
    let tip: Vec<u16> = "Kiradock".encode_utf16().collect();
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
    let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd)) };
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
    let pixels = sparkle_pixels(size as usize, dark);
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

/// The sparkle's outline in its unit box (−1..1): the four pinched curves of the dock's
/// `sparkle_geometry`, sampled into a polygon (plenty smooth at icon sizes).
fn sparkle_outline() -> Vec<(f32, f32)> {
    const STEPS: usize = 12; // points per curve
    let p = SPARKLE_PINCH;
    let tips = [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)];
    let controls = [(p, -p), (p, p), (-p, p), (-p, -p)];
    let mut points = Vec::with_capacity(4 * STEPS);
    for i in 0..4 {
        let (a, c, b) = (tips[i], controls[i], tips[(i + 1) % 4]);
        for s in 0..STEPS {
            // A quadratic Bézier curve: (1−t)²·a + 2(1−t)t·c + t²·b.
            let t = s as f32 / STEPS as f32;
            let (u, v, w) = ((1.0 - t) * (1.0 - t), 2.0 * (1.0 - t) * t, t * t);
            points.push((u * a.0 + v * c.0 + w * b.0, u * a.1 + v * c.1 + w * b.1));
        }
    }
    points
}

/// Is (x, y) inside the polygon? Count how many edges a ray going right from it crosses: odd =
/// inside (the standard "even-odd" test).
fn inside(polygon: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut odd = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let ((xi, yi), (xj, yj)) = (polygon[i], polygon[j]);
        if (yi > y) != (yj > y) && x < xi + (y - yi) / (yj - yi) * (xj - xi) {
            odd = !odd;
        }
        j = i;
    }
    odd
}

/// The icon's pixels, `size`×`size`, top row first, each 0xAARRGGBB (how Windows stores 32-bit
/// images in memory). Laid out like the Start button: a big accent sparkle a little low-left
/// and a small twinkle at its top right. Edges are smoothed by testing 4×4 points per pixel.
fn sparkle_pixels(size: usize, dark: bool) -> Vec<u32> {
    const N: usize = 4;
    let outline = sparkle_outline();
    let r = size as f32 / 2.0;
    let twinkle = if dark { TWINKLE_DARK } else { TWINKLE_LIGHT };
    // (scale, centre x, centre y, colour) — the same placement as the dock's `draw_sparkle` (ui/dock/paint.rs).
    let shapes = [
        (r * 0.86, r - r * 0.12, r + r * 0.12, ACCENT),
        (r * 0.34, r + r * 0.6, r - r * 0.6, twinkle),
    ];
    let channel = |rgb: u32, shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    (0..size * size)
        .map(|i| {
            let (px, py) = ((i % size) as f32, (i / size) as f32);
            // Colour so far, "premultiplied" (each channel already times its opacity), which
            // makes painting one shape over another a simple blend.
            let (mut cr, mut cg, mut cb, mut ca) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for (k, x0, y0, rgb) in shapes {
                let hits = (0..N * N)
                    .filter(|s| {
                        let sx = px + (s % N) as f32 / N as f32 + 0.5 / N as f32;
                        let sy = py + (s / N) as f32 / N as f32 + 0.5 / N as f32;
                        inside(&outline, (sx - x0) / k, (sy - y0) / k)
                    })
                    .count();
                let cover = hits as f32 / (N * N) as f32;
                // This shape over what's there ("source over").
                cr = channel(rgb, 16) * cover + cr * (1.0 - cover);
                cg = channel(rgb, 8) * cover + cg * (1.0 - cover);
                cb = channel(rgb, 0) * cover + cb * (1.0 - cover);
                ca = cover + ca * (1.0 - cover);
            }
            if ca <= 0.0 {
                return 0;
            }
            // Icons want plain (not premultiplied) colour: divide the opacity back out.
            let byte = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u32;
            byte(ca) << 24 | byte(cr / ca) << 16 | byte(cg / ca) << 8 | byte(cb / ca)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u32], size: usize, x: usize, y: usize) -> u32 {
        pixels[y * size + x]
    }

    #[test]
    fn sparkle_centre_is_solid_accent_and_corners_are_clear() {
        let size = 20;
        let px = sparkle_pixels(size, true);
        assert_eq!(px.len(), size * size);
        // Big sparkle's centre: (10 − 1.2, 10 + 1.2) → pixel (8, 11).
        assert_eq!(at(&px, size, 8, 11), 0xFF00_0000 | ACCENT);
        for (x, y) in [(0, 0), (19, 19), (0, 19)] {
            assert_eq!(at(&px, size, x, y) >> 24, 0, "corner ({x}, {y}) not clear");
        }
    }

    #[test]
    fn twinkle_follows_the_windows_mode() {
        let size = 32;
        // Small sparkle's centre: (16 + 9.6, 16 − 9.6) → pixel (25, 6).
        let dark = sparkle_pixels(size, true);
        let light = sparkle_pixels(size, false);
        assert_eq!(at(&dark, size, 25, 6), 0xFF00_0000 | TWINKLE_DARK);
        assert_eq!(at(&light, size, 25, 6), 0xFF00_0000 | TWINKLE_LIGHT);
    }

    #[test]
    fn edges_are_smoothed() {
        // Some pixels are partly covered (soft edge), not just on/off.
        let px = sparkle_pixels(20, true);
        assert!(px.iter().any(|p| (1..255).contains(&(p >> 24))));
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

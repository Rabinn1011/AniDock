//! App icons as premultiplied BGRA pixels, ready to upload to Direct2D.
//!
//! Sources, best first:
//!  0. A pinned app's shortcut (.lnk), which carries the icon the user picked in Windows.
//!  1. The app's entry in the shell's Apps folder, looked up by AppUserModelID. That's where
//!     Store apps keep their logos, and where Start-menu shortcuts live for desktop apps.
//!  2. The exe file's own icon. The shell picks the largest one inside (often 256 px).
//!  3. The window's icon. Always there but usually small (32 px), so it's the last resort.
//!
//! The shell hands back a GDI bitmap (`HBITMAP`); we copy its pixels out and make sure the
//! alpha is "premultiplied" (colour already multiplied by opacity), which Direct2D expects.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::HSTRING;

use crate::apps::tracker::is_path_id;

#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA, top row first, `width * 4` bytes per row.
    pub bgra: Vec<u8>,
}

/// Where an app's icon can come from. Any of these may be empty.
pub struct Source<'a> {
    /// A shortcut (.lnk) — pinned apps keep one, and it carries the icon the user sees in
    /// Windows (including custom icons).
    pub shortcut: &'a str,
    pub app_id: &'a str,
    pub exe_path: &'a str,
    /// One of the app's windows, if it's running.
    pub window: Option<HWND>,
}

/// Best available icon, roughly `size` × `size` physical pixels.
pub fn load(src: &Source, size: i32) -> Option<Pixels> {
    // An app ID that is just the exe path (no real AUMID) isn't in the Apps folder.
    let has_aumid = !src.app_id.is_empty() && !is_path_id(src.app_id);
    from_file(src.shortcut, size)
        .or_else(|| {
            has_aumid
                .then(|| from_apps_folder(src.app_id, size))
                .flatten()
        })
        .or_else(|| from_file(src.exe_path, size))
        .or_else(|| src.window.and_then(from_window))
}

fn from_apps_folder(app_id: &str, size: i32) -> Option<Pixels> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemInKnownFolder(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            &HSTRING::from(app_id),
        )
        .ok()?;
        shell_image(&item, size)
    }
}

fn from_file(path: &str, size: i32) -> Option<Pixels> {
    if path.is_empty() {
        return None;
    }
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        shell_image(&item, size)
    }
}

/// A shell item's icon (jump lists use this too).
pub fn shell_image(item: &IShellItemImageFactory, size: i32) -> Option<Pixels> {
    unsafe {
        // ICONONLY: the app's icon, never a thumbnail of the file's contents.
        let bitmap = item
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
            .ok()?;
        let pixels = bitmap_pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// Icon number `index` inside `path` (an .exe, .dll or .ico), `size` px — how shortcuts name
/// their icon. `%VARIABLES%` in the path are expanded.
pub fn from_icon_file(path: &str, index: i32, size: i32) -> Option<Pixels> {
    unsafe {
        let path = if path.contains('%') {
            let src = HSTRING::from(path);
            let mut buf = [0u16; 1024];
            let n = ExpandEnvironmentStringsW(&src, Some(&mut buf)) as usize;
            String::from_utf16_lossy(&buf[..n.saturating_sub(1).min(buf.len())])
        } else {
            path.to_owned()
        };
        let mut icon = HICON::default();
        // Low word of the size = the large icon's size; we only ask for that one.
        SHDefExtractIconW(
            &HSTRING::from(path),
            index,
            0,
            Some(&mut icon),
            None,
            size as u32,
        )
        .ok()
        .ok()?;
        if icon.is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let pixels = GetIconInfo(icon, &mut info).ok().and_then(|_| {
            let pixels = bitmap_pixels(info.hbmColor);
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
            pixels
        });
        let _ = DestroyIcon(icon); // this one is ours (extracted), unlike a window's
        pixels
    }
}

fn from_window(hwnd: HWND) -> Option<Pixels> {
    unsafe {
        // WM_GETICON goes to the app's message loop; SMTO_ABORTIFHUNG + a short timeout mean
        // a frozen app can't freeze us.
        let mut result = 0usize;
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            100,
            Some(&mut result),
        );
        if result == 0 {
            result = GetClassLongPtrW(hwnd, GCLP_HICON);
        }
        if result == 0 {
            return None;
        }
        // The icon belongs to the app: read it, don't destroy it.
        let mut info = ICONINFO::default();
        GetIconInfo(HICON(result as *mut c_void), &mut info).ok()?;
        let pixels = bitmap_pixels(info.hbmColor);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        pixels
    }
}

/// Copy a GDI bitmap's pixels out as 32-bit BGRA, top row first.
fn bitmap_pixels(bitmap: HBITMAP) -> Option<Pixels> {
    unsafe {
        let mut bm = BITMAP::default();
        let got = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut BITMAP as *mut c_void),
        );
        if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
            return None;
        }
        let (width, height) = (bm.bmWidth, bm.bmHeight);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // negative = top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr() as *mut c_void),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        if rows == 0 {
            return None;
        }
        fix_alpha(&mut bgra).then_some(Pixels {
            width: width as u32,
            height: height as u32,
            bgra,
        })
    }
}

/// Make the alpha premultiplied, whatever the source gave us. Returns false for an empty image.
///  - all alpha 0: an old icon without an alpha channel → treat as opaque
///  - some colour brighter than its alpha: "straight" alpha → multiply it in
///  - otherwise it's already premultiplied
fn fix_alpha(bgra: &mut [u8]) -> bool {
    if bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        if bgra.iter().all(|&b| b == 0) {
            return false;
        }
        bgra.as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[3] = 255);
        return true;
    }
    let straight = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
    if straight {
        for p in bgra.as_chunks_mut::<4>().0.iter_mut() {
            let a = p[3] as u16;
            for c in &mut p[..3] {
                *c = ((*c as u16 * a + 127) / 255) as u8;
            }
        }
    }
    true
}

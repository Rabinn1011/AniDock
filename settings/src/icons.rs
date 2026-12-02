//! App icons for the Sections page (7.3), from the same places the dock takes them (the dock's
//! `apps/icons.rs`): the pin's shortcut, else the app's entry in the shell's Apps folder, else
//! its exe.
//!
//! The page gets plain RGBA pixels as base64 text and paints them itself (a canvas turns them
//! into an image), so we need no PNG encoder. One icon per window message (`next`), so the page
//! stays responsive while a dozen of them load.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::core::HSTRING;

/// An app whose icon the page wants. `key` is how the page names it.
pub struct Wanted {
    pub key: String,
    /// An entry of the shell's Apps folder (the Pin apps page's list), tried first.
    pub folder_id: String,
    pub shortcut: String,
    pub app_id: String,
    pub exe: String,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Wanted>> = const { RefCell::new(VecDeque::new()) };
    /// Keys already sent (or tried): the page keeps them, even across refreshes.
    static SENT: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// Queue the icons the page doesn't have yet (the Pin apps page asks for the rows it shows:
/// those go first).
pub fn want(list: Vec<Wanted>) {
    QUEUE.with(|q| {
        let mut q = q.borrow_mut();
        for w in list {
            let known = SENT.with(|s| s.borrow().contains(&w.key));
            if !known && !q.iter().any(|x| x.key == w.key) {
                q.push_back(w);
            }
        }
    });
}

/// Load the next queued icon, `size` px: the script that hands it to the page (empty if it
/// couldn't be loaded). `None` = nothing left to do.
pub fn next(size: i32) -> Option<String> {
    let w = QUEUE.with(|q| q.borrow_mut().pop_front())?;
    SENT.with(|s| s.borrow_mut().insert(w.key.clone()));
    let has_aumid = !w.app_id.is_empty() && !w.app_id.contains('\\');
    let pixels = (!w.folder_id.is_empty())
        .then(|| from_apps_folder(&w.folder_id, size))
        .flatten()
        .or_else(|| from_file(&w.shortcut, size))
        .or_else(|| {
            has_aumid
                .then(|| from_apps_folder(&w.app_id, size))
                .flatten()
        })
        .or_else(|| from_file(&w.exe, size));
    Some(match pixels {
        Some((width, height, rgba)) => format!(
            "kdIcon({}, {width}, {height}, \"{}\")",
            crate::js_string(&w.key),
            base64(&rgba)
        ),
        None => String::new(),
    })
}

fn from_apps_folder(app_id: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemInKnownFolder(
            &FOLDERID_AppsFolder,
            KF_FLAG_DEFAULT,
            &HSTRING::from(app_id),
        )
        .ok()?;
        image(&item, size)
    }
}

fn from_file(path: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    if path.is_empty() {
        return None;
    }
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        image(&item, size)
    }
}

/// The shell's icon for an item, as straight (not premultiplied) RGBA — what a canvas takes.
fn image(item: &IShellItemImageFactory, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let bitmap = item
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
            .ok()?;
        let pixels = rgba(bitmap);
        let _ = DeleteObject(bitmap.into());
        pixels
    }
}

/// A GDI bitmap's pixels (BGRA, premultiplied or not, maybe without alpha) as straight RGBA.
fn rgba(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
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
        let mut px = vec![0u8; (width * height * 4) as usize];
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(px.as_mut_ptr() as *mut c_void),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        if rows == 0 || px.iter().all(|&b| b == 0) {
            return None;
        }
        let no_alpha = px.as_chunks::<4>().0.iter().all(|p| p[3] == 0);
        // Some colour brighter than its alpha = already straight; else premultiplied.
        let straight = px
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
        for p in px.as_chunks_mut::<4>().0.iter_mut() {
            if no_alpha {
                p[3] = 255;
            } else if !straight && p[3] > 0 && p[3] < 255 {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                }
            }
            p.swap(0, 2); // BGRA → RGBA
        }
        Some((width as u32, height as u32, px))
    }
}

/// Standard base64 (what the page's `atob` reads).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}

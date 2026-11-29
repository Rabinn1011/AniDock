//! What's behind the bar, as one average colour (6.2b: the content colour follows it).
//!
//! Read straight off the screen with GDI: one `BitBlt` of a few thin strips into a small
//! bitmap, then an average. The strips are the reserved strip's 1 px gaps just above and just
//! below the bar (app/frame.rs `GAP`), full monitor width: our window draws nothing there (the
//! window region clips us to the bar, app/frame.rs `update_region`), so the screen shows
//! exactly what the bar's blur is made of — a maximized window stops above the strip, so it's
//! the wallpaper then; a window dragged down or a slideshow covers it.
//!
//! Cost: Windows copies the pixels back from the GPU — measured on each call in debug builds
//! ("behind:" log line). Called only when the scene changes, never per frame.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject,
};

/// The average colour (sRGB channels 0..1) of these screen rectangles (physical pixels), or
/// None if the screen can't be read (e.g. the secure desktop: UAC prompt, lock screen).
pub fn average(strips: &[RECT]) -> Option<[f32; 3]> {
    let width = strips.iter().map(|r| r.right - r.left).max()?;
    let height: i32 = strips.iter().map(|r| r.bottom - r.top).sum();
    if width <= 0 || height <= 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // negative = rows top to bottom
                biPlanes: 1,
                biBitCount: 32, // B, G, R, unused: one u32 per pixel
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let mut sum = None;
        // The bitmap's memory is ours to read directly (`bits`); freed with the bitmap.
        if let Ok(bitmap) = CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(mem, HGDIOBJ(bitmap.0));
            let mut y = 0;
            let mut ok = true;
            for r in strips {
                let h = r.bottom - r.top;
                ok &= BitBlt(
                    mem,
                    0,
                    y,
                    r.right - r.left,
                    h,
                    Some(screen),
                    r.left,
                    r.top,
                    SRCCOPY,
                )
                .is_ok();
                y += h;
            }
            let _ = GdiFlush(); // make sure the copy has landed before reading the memory
            if ok && !bits.is_null() {
                let pixels =
                    std::slice::from_raw_parts(bits as *const u32, (width * height) as usize);
                let mut rows = pixels.chunks(width as usize);
                let mut total = [0u64; 3];
                let mut count = 0u64;
                for r in strips {
                    // A strip narrower than the widest fills only the left of its rows.
                    let w = (r.right - r.left) as usize;
                    for row in rows.by_ref().take((r.bottom - r.top) as usize) {
                        for &p in &row[..w] {
                            total[0] += ((p >> 16) & 0xFF) as u64;
                            total[1] += ((p >> 8) & 0xFF) as u64;
                            total[2] += (p & 0xFF) as u64;
                        }
                        count += w as u64;
                    }
                }
                if count > 0 {
                    sum = Some(total.map(|t| t as f32 / (count as f32 * 255.0)));
                }
            }
            SelectObject(mem, old);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
        }
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        sum
    }
}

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
//!
//! Mica is the exception: it shows the blurred *wallpaper*, not what's behind the bar, so for
//! it the wallpaper itself is measured (`wallpaper_bottom`).

use std::sync::Mutex;

use windows::Win32::Foundation::{RECT, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, COLOR_BACKGROUND, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, GetDIBits,
    GetSysColor, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_RESIZETOFIT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::HSTRING;

/// The wallpaper's bands, as last read: (its file, its colours). Read again when the file
/// changes or `forget_wallpaper` says it may have.
static WALLPAPER: Mutex<Option<(String, Bands)>> = Mutex::new(None);

/// A wallpaper's average colour (sRGB 0..1) along its top and its bottom.
#[derive(Clone, Copy)]
struct Bands {
    top: [f32; 3],
    bottom: [f32; 3],
}

/// The top band of the wallpaper: all there is behind the top bar's reserved strip (8.0b, user:
/// a white wallpaper made its light text unreadable with the Clear look). As `wallpaper_bottom`.
pub fn wallpaper_top() -> Option<[f32; 3]> {
    wallpaper_bands().map(|b| b.top)
}

/// The bottom band of the wallpaper as one average colour (sRGB 0..1): what Mica — the blurred
/// wallpaper — shows under the dock, whatever windows are in front of it (fix after 8.0b: with
/// a maximized window reaching under the dock in Dodge windows, the screen next to the bar
/// showed a white page, the ink went dark, but Mica showed the dark wallpaper).
///
/// Read from a 64 px thumbnail the shell makes of the wallpaper file (no image decoder of our
/// own), its bottom 15 % — about where the dock sits on a filled wallpaper. A solid-colour
/// background: that colour. Kept until the wallpaper changes. Runs on the measuring thread.
pub fn wallpaper_bottom() -> Option<[f32; 3]> {
    wallpaper_bands().map(|b| b.bottom)
}

/// Both bands of the current wallpaper, from the cache when it's still the same file.
fn wallpaper_bands() -> Option<Bands> {
    let path = wallpaper_path();
    if path.is_empty() {
        // No picture: a solid background colour (0x00BBGGRR).
        let c = unsafe { GetSysColor(COLOR_BACKGROUND) };
        let channel = |shift: u32| ((c >> shift) & 0xFF) as f32 / 255.0;
        let solid = [channel(0), channel(8), channel(16)];
        return Some(Bands {
            top: solid,
            bottom: solid,
        });
    }
    if let Ok(cache) = WALLPAPER.lock()
        && let Some((known, bands)) = cache.as_ref()
        && *known == path
    {
        return Some(*bands);
    }
    let bands = thumbnail_bands(&path)?;
    if let Ok(mut cache) = WALLPAPER.lock() {
        *cache = Some((path, bands));
    }
    Some(bands)
}

/// The wallpaper may have changed (a setting changed): read it afresh next time.
pub fn forget_wallpaper() {
    if let Ok(mut cache) = WALLPAPER.lock() {
        *cache = None;
    }
}

/// The current wallpaper file ("" for a solid colour).
fn wallpaper_path() -> String {
    let mut buf = [0u16; 260];
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// Average colours of the top 10 % and the bottom 15 % of a small thumbnail of the picture at
/// `path` (about where the top bar and the dock sit on a filled wallpaper).
fn thumbnail_bands(path: &str) -> Option<Bands> {
    unsafe {
        // The shell's image factory is COM: this (short-lived) thread sets it up for itself.
        let com = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> Option<Bands> {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
            let bitmap = factory
                .GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_RESIZETOFIT)
                .ok()?;
            let bands = bands_of(bitmap);
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            bands
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        result
    }
}

/// The averages of a bitmap's top 10 % and bottom 15 % of rows.
unsafe fn bands_of(bitmap: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Bands> {
    unsafe {
        let screen = GetDC(None);
        // First call: just the size.
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        GetDIBits(screen, bitmap, 0, 0, None, &mut info, DIB_RGB_COLORS);
        let (w, h) = (info.bmiHeader.biWidth, info.bmiHeader.biHeight.abs());
        if w <= 0 || h <= 0 {
            ReleaseDC(None, screen);
            return None;
        }
        // Then the pixels, 32 bits each, rows top to bottom.
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;
        info.bmiHeader.biHeight = -h;
        let mut pixels = vec![0u32; (w * h) as usize];
        let rows = GetDIBits(
            screen,
            bitmap,
            0,
            h as u32,
            Some(pixels.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        if rows == 0 {
            return None;
        }
        let row = |share: f32| ((h as f32) * share) as usize * w as usize;
        let top = &pixels[..row(0.10).max(w as usize)];
        let bottom = &pixels[row(0.85)..];
        Some(Bands {
            top: average_of(top),
            bottom: average_of(bottom),
        })
    }
}

/// The average colour (sRGB 0..1) of 0x00RRGGBB pixels.
fn average_of(pixels: &[u32]) -> [f32; 3] {
    let mut total = [0u64; 3];
    for &p in pixels {
        total[0] += ((p >> 16) & 0xFF) as u64;
        total[1] += ((p >> 8) & 0xFF) as u64;
        total[2] += (p & 0xFF) as u64;
    }
    let n = pixels.len().max(1) as f32 * 255.0;
    total.map(|t| t as f32 / n)
}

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

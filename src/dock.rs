//! The dock's contents: one icon per app, apps in first-seen order.
//!
//! Windows are grouped by app ID (see `tracker::app_id`), so three Explorer windows are one
//! icon. Icons are loaded the first time an app is drawn and kept on the GPU for as long as
//! the app has windows open.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::icons;
use crate::render::rgba;
use crate::tracker::Tracker;

/// Sizes in logical pixels. The bar is `BAR_HEIGHT` (main.rs) = 56 tall.
pub const ICON: f32 = 40.0;
const ICON_TOP: f32 = 6.0; // leaves room under the icons for the 1.7 indicator pill
const SPACING: f32 = 8.0; // between icons
const SIDE_PAD: f32 = 8.0; // bar edge to first/last icon
/// Load icons this much larger than drawn, so hover magnification (2.2) stays sharp.
const ICON_FETCH_SCALE: f32 = 2.0;

struct AppGroup {
    app_id: String,
    exe_path: String,
    /// The app's windows, in first-seen order. (Used for clicks in 1.7.)
    windows: Vec<HWND>,
    icon: Option<ID2D1Bitmap1>,
    /// We tried loading the icon (so a missing icon isn't retried on every frame).
    icon_tried: bool,
}

#[derive(Default)]
pub struct Dock {
    groups: Vec<AppGroup>,
}

impl Dock {
    /// Regroup the tracker's windows. Returns true if the icons shown changed (apps added,
    /// removed or reordered), i.e. the bar needs a resize/redraw.
    pub fn update(&mut self, tracker: &Tracker) -> bool {
        let before: Vec<String> = self.groups.iter().map(|g| g.app_id.clone()).collect();
        // `mem::take` moves the groups out (leaving an empty Vec) so we can rebuild the list
        // while still reusing the old entries.
        let mut old = std::mem::take(&mut self.groups);
        for win in &tracker.windows {
            if let Some(group) = self.groups.iter_mut().find(|g| g.app_id == win.app_id) {
                group.windows.push(win.hwnd);
                continue;
            }
            // Reuse the old group (and its loaded icon) if this app was already shown.
            let group = match old.iter().position(|g| g.app_id == win.app_id) {
                Some(i) => {
                    let mut g = old.swap_remove(i);
                    g.windows.clear();
                    g
                }
                None => AppGroup {
                    app_id: win.app_id.clone(),
                    exe_path: win.exe_path.clone(),
                    windows: Vec::new(),
                    icon: None,
                    icon_tried: false,
                },
            };
            self.groups.push(group);
            self.groups.last_mut().unwrap().windows.push(win.hwnd);
        }
        // Whatever is left in `old` belongs to apps that closed; their GPU icons are freed
        // when `old` goes out of scope here. (Rust frees things automatically when their
        // owner ends — no manual cleanup.)
        self.groups.iter().map(|g| &g.app_id).ne(before.iter())
    }

    /// Bar width in logical pixels for the current icons.
    pub fn width(&self) -> f32 {
        let n = self.groups.len().max(1) as f32; // empty dock: one icon's worth of bar
        SIDE_PAD * 2.0 + n * ICON + (n - 1.0) * SPACING
    }

    /// Draw the bar and its icons (`size` = surface size in logical pixels).
    pub fn paint(&mut self, dc: &ID2D1DeviceContext, size: D2D_SIZE_F) -> Result<()> {
        unsafe {
            let inset = 0.5; // keeps the 1px outline inside the surface, crisp
            let bar = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: inset,
                    top: inset,
                    right: size.width - inset,
                    bottom: size.height - inset,
                },
                radiusX: 18.0,
                radiusY: 18.0,
            };
            let fill = dc.CreateSolidColorBrush(&rgba(0x1E1E2A, 0.80), None)?;
            let outline = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 0.16), None)?;
            dc.FillRoundedRectangle(&bar, &fill);
            dc.DrawRoundedRectangle(&bar, &outline, 1.0, None);

            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _dpi_y);
            let fetch_px = (ICON * ICON_FETCH_SCALE * dpi / 96.0).round() as i32;

            let mut x = SIDE_PAD;
            for group in &mut self.groups {
                if !group.icon_tried {
                    group.icon_tried = true;
                    let first = group.windows.first().copied().unwrap_or_default();
                    group.icon = icons::load(&group.app_id, &group.exe_path, first, fetch_px)
                        .and_then(|px| upload(dc, &px).ok());
                }
                let dest = D2D_RECT_F {
                    left: x,
                    top: ICON_TOP,
                    right: x + ICON,
                    bottom: ICON_TOP + ICON,
                };
                match &group.icon {
                    Some(bitmap) => dc.DrawBitmap(
                        bitmap,
                        Some(&dest),
                        1.0,
                        D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
                        None,
                        None,
                    ),
                    // No icon found: a plain rounded tile so the app still has a spot.
                    None => {
                        let tile = D2D1_ROUNDED_RECT {
                            rect: dest,
                            radiusX: 8.0,
                            radiusY: 8.0,
                        };
                        let brush = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 0.25), None)?;
                        dc.FillRoundedRectangle(&tile, &brush);
                    }
                }
                x += ICON + SPACING;
            }
        }
        Ok(())
    }
}

/// Copy icon pixels into a GPU bitmap.
fn upload(dc: &ID2D1DeviceContext, px: &icons::Pixels) -> Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        // 96 = "1 bitmap pixel per logical pixel"; we always draw into an explicit rect, so
        // this only matters for code that would draw it at its natural size.
        dpiX: 96.0,
        dpiY: 96.0,
        ..Default::default()
    };
    unsafe {
        dc.CreateBitmap(
            D2D_SIZE_U {
                width: px.width,
                height: px.height,
            },
            Some(px.bgra.as_ptr() as *const _),
            px.width * 4,
            &props,
        )
    }
}

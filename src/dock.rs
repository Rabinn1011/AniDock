//! The dock's contents: one icon per app, apps in first-seen order.
//!
//! Windows are grouped by app ID (see `tracker::app_id`), so three Explorer windows are one
//! icon. Icons are loaded the first time an app is drawn and kept on the GPU for as long as
//! the app has windows open.
//!
//! Under each icon, a Windows-style indicator pill: short and dim = running, longer and
//! accent-coloured = focused.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::render::rgba;
use crate::tracker::Tracker;
use crate::{icons, winops};

// Sizes in logical pixels. The bar is `BAR_HEIGHT` (main.rs) = 56 tall.
const ICON: f32 = 32.0; // Windows 11's taskbar uses 24 in a 48 bar
const SPACING: f32 = 14.0; // between icons
const SIDE_PAD: f32 = 12.0; // bar edge to first/last icon
const ICON_TOP: f32 = 9.0; // icon occupies 9..41; the pill sits below it
const PILL_CENTER_Y: f32 = 48.0;
const PILL_HEIGHT: f32 = 3.0;
const PILL_RUNNING_WIDTH: f32 = 6.0;
const PILL_FOCUSED_WIDTH: f32 = 16.0;
/// Hover highlight extends this far around the icon.
const HOVER_PAD: f32 = 6.0;
/// Load icons this much larger than drawn, so hover magnification (2.2) stays sharp.
const ICON_FETCH_SCALE: f32 = 2.0;

// Colours (theme engine comes in 6.1).
const PILL_RUNNING: (u32, f32) = (0xFFFFFF, 0.45);
const PILL_FOCUSED: (u32, f32) = (0x8AB4FF, 1.0);
const HOVER: (u32, f32) = (0xFFFFFF, 0.10);

struct AppGroup {
    app_id: String,
    exe_path: String,
    /// The app's windows, in first-seen order (the click-cycle order).
    windows: Vec<HWND>,
    /// The app's window that was focused most recently: a click brings this one back.
    last_active: Option<HWND>,
    icon: Option<ID2D1Bitmap1>,
    /// We tried loading the icon (so a missing icon isn't retried on every frame).
    icon_tried: bool,
}

/// What `Dock::update` found changed.
#[derive(PartialEq, Eq, Debug)]
pub enum Change {
    None,
    /// Same apps, but something drawn differs (e.g. which one is focused).
    Repaint,
    /// Apps added, removed or reordered: the bar's width may change.
    Relayout,
}

#[derive(Default)]
pub struct Dock {
    groups: Vec<AppGroup>,
    /// Index of the group that has the focused window, if any.
    focused: Option<usize>,
    /// Index of the icon under the mouse, if any.
    hovered: Option<usize>,
}

impl Dock {
    /// Regroup the tracker's windows and note which app has focus.
    pub fn update(&mut self, tracker: &Tracker) -> Change {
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
                    last_active: None,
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

        let focused_before = self.focused;
        self.focused = tracker.foreground.and_then(|fg| {
            let i = self.groups.iter().position(|g| g.windows.contains(&fg))?;
            self.groups[i].last_active = Some(fg);
            Some(i)
        });

        if self.groups.iter().map(|g| &g.app_id).ne(before.iter()) {
            self.hovered = None; // icons moved under the mouse; the next mouse move fixes it
            Change::Relayout
        } else if self.focused != focused_before {
            Change::Repaint
        } else {
            Change::None
        }
    }

    /// Bar width in logical pixels for the current icons.
    pub fn width(&self) -> f32 {
        let n = self.groups.len().max(1) as f32; // empty dock: one icon's worth of bar
        SIDE_PAD * 2.0 + n * ICON + (n - 1.0) * SPACING
    }

    /// Which icon is at `x` (logical pixels from the bar's left edge)? Each icon owns the
    /// space halfway to its neighbours, so there are no dead gaps between icons.
    pub fn hit_test(&self, x: f32) -> Option<usize> {
        let slot = ICON + SPACING;
        let i = ((x - SIDE_PAD + SPACING / 2.0) / slot).floor();
        (i >= 0.0 && (i as usize) < self.groups.len()).then_some(i as usize)
    }

    /// Set the hovered icon. Returns true if that changed (so the bar needs a repaint).
    pub fn set_hovered(&mut self, hovered: Option<usize>) -> bool {
        std::mem::replace(&mut self.hovered, hovered) != hovered
    }

    /// The icon at `index` was clicked. Behaves like the Windows taskbar:
    ///  - app not focused         → bring back its most recently used window
    ///  - focused, one window     → minimize it
    ///  - focused, several windows → focus the next one (cycle)
    pub fn click(&self, index: usize) {
        let Some(group) = self.groups.get(index) else {
            return;
        };
        let Some(&first) = group.windows.first() else {
            return;
        };
        if self.focused != Some(index) {
            winops::activate(group.last_active.unwrap_or(first));
            return;
        }
        let current = group.last_active.unwrap_or(first);
        if group.windows.len() == 1 {
            winops::minimize(current);
        } else {
            let at = group
                .windows
                .iter()
                .position(|&w| w == current)
                .unwrap_or(0);
            winops::activate(group.windows[(at + 1) % group.windows.len()]);
        }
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

            // One brush per colour, reused for every icon (recolouring a brush is cheap).
            let brush = dc.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;
            let mut x = SIDE_PAD;
            for (i, group) in self.groups.iter_mut().enumerate() {
                if self.hovered == Some(i) {
                    brush.SetColor(&rgba(HOVER.0, HOVER.1));
                    let hover = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: x - HOVER_PAD,
                            top: ICON_TOP - HOVER_PAD + 2.0,
                            right: x + ICON + HOVER_PAD,
                            bottom: size.height - 3.0,
                        },
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    dc.FillRoundedRectangle(&hover, &brush);
                }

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
                        brush.SetColor(&rgba(0xFFFFFF, 0.25));
                        let tile = D2D1_ROUNDED_RECT {
                            rect: dest,
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        dc.FillRoundedRectangle(&tile, &brush);
                    }
                }

                // Indicator pill. Every icon is a running app for now; pinned-but-closed
                // apps (1.8) will have no pill.
                let focused = self.focused == Some(i);
                let (width, (color, alpha)) = if focused {
                    (PILL_FOCUSED_WIDTH, PILL_FOCUSED)
                } else {
                    (PILL_RUNNING_WIDTH, PILL_RUNNING)
                };
                brush.SetColor(&rgba(color, alpha));
                let center_x = x + ICON / 2.0;
                let pill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: center_x - width / 2.0,
                        top: PILL_CENTER_Y - PILL_HEIGHT / 2.0,
                        right: center_x + width / 2.0,
                        bottom: PILL_CENTER_Y + PILL_HEIGHT / 2.0,
                    },
                    radiusX: PILL_HEIGHT / 2.0,
                    radiusY: PILL_HEIGHT / 2.0,
                };
                dc.FillRoundedRectangle(&pill, &brush);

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

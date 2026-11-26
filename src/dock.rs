//! The dock's contents: pinned apps first (config order), then other running apps in
//! first-seen order — one icon per app.
//!
//! Windows are grouped by app ID (see `tracker::app_id`), so three Explorer windows are one
//! icon. A window belongs to a pin if their app IDs match or — for windows without a real
//! AppUserModelID — if the pin's exe is the window's exe. Icons are loaded the first time an app is drawn and kept on the GPU for as long as
//! the app is in the dock.
//!
//! Under each icon, a Windows-style indicator pill: short and dim = running, longer and
//! accent-coloured = focused.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::Result;

use crate::config::Pin;
use crate::icons;
use crate::render::rgba;
use crate::tracker::{AppWindow, Tracker, is_path_id};
use crate::winops::Action;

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
    /// Identity: the pin's app ID (or exe) for pins, the windows' app ID otherwise.
    app_id: String,
    exe_path: String,
    /// Set for pinned apps; they stay in the dock with no windows open.
    pin: Option<Pin>,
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

impl AppGroup {
    fn new(app_id: String, exe_path: String, pin: Option<Pin>) -> Self {
        Self {
            app_id,
            exe_path,
            pin,
            windows: Vec::new(),
            last_active: None,
            icon: None,
            icon_tried: false,
        }
    }

    /// Does this window belong to this icon?
    fn owns(&self, win: &AppWindow) -> bool {
        if self.app_id == win.app_id {
            return true;
        }
        // Windows without a real AppUserModelID (app ID = exe path) still match a pin for
        // the same program — e.g. VS Code and File Explorer windows don't advertise one.
        // Windows *with* one only match by ID, so a web app running on a browser's exe
        // doesn't get folded into the browser's pin.
        self.pin.is_some()
            && is_path_id(&win.app_id)
            && !self.exe_path.is_empty()
            && self.exe_path.to_lowercase() == win.app_id
    }

    /// What to run for a launch click: the pin's shortcut, else its exe, else (running,
    /// unpinned apps) the Store app ID or the exe of its windows.
    fn launch_target(&self) -> Option<(String, String)> {
        if let Some(pin) = &self.pin {
            if let Some(shortcut) = pin.shortcut_path().filter(|p| p.exists()) {
                return Some((shortcut.to_string_lossy().into_owned(), String::new()));
            }
            if !pin.exe.is_empty() {
                return Some((pin.exe.clone(), pin.args.clone()));
            }
        }
        if !self.app_id.is_empty() && !is_path_id(&self.app_id) {
            // Starts an app by its AppUserModelID, Store apps included.
            return Some((format!(r"shell:AppsFolder\{}", self.app_id), String::new()));
        }
        (!self.exe_path.is_empty()).then(|| (self.exe_path.clone(), String::new()))
    }
}

#[derive(Default)]
pub struct Dock {
    pins: Vec<Pin>,
    groups: Vec<AppGroup>,
    /// Index of the group that has the focused window, if any.
    focused: Option<usize>,
    /// Index of the icon under the mouse, if any.
    hovered: Option<usize>,
}

impl Dock {
    pub fn set_pins(&mut self, pins: Vec<Pin>) {
        self.pins = pins;
    }

    /// Rebuild the icon list (pins, then running apps) and note which app has focus.
    pub fn update(&mut self, tracker: &Tracker) -> Change {
        // (app, running?) per icon, to tell what kind of change happened.
        let snapshot = |groups: &[AppGroup]| -> Vec<(String, bool)> {
            groups
                .iter()
                .map(|g| (g.app_id.clone(), !g.windows.is_empty()))
                .collect()
        };
        let before = snapshot(&self.groups);
        // `mem::take` moves the groups out (leaving an empty Vec) so we can rebuild the list
        // while still reusing the old entries (and their loaded icons).
        let mut old = std::mem::take(&mut self.groups);
        let mut reuse = |app_id: &str| -> Option<AppGroup> {
            let i = old.iter().position(|g| g.app_id == app_id)?;
            let mut g = old.swap_remove(i);
            g.windows.clear();
            Some(g)
        };

        for pin in &self.pins {
            let app_id = if pin.app_id.is_empty() {
                pin.exe.to_lowercase()
            } else {
                pin.app_id.clone()
            };
            let mut group =
                reuse(&app_id).unwrap_or_else(|| AppGroup::new(app_id, pin.exe.clone(), None));
            group.pin = Some(pin.clone());
            self.groups.push(group);
        }
        for win in &tracker.windows {
            if let Some(group) = self.groups.iter_mut().find(|g| g.owns(win)) {
                group.windows.push(win.hwnd);
                continue;
            }
            let mut group = reuse(&win.app_id)
                .unwrap_or_else(|| AppGroup::new(win.app_id.clone(), win.exe_path.clone(), None));
            group.pin = None;
            group.windows.push(win.hwnd);
            self.groups.push(group);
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

        let after = snapshot(&self.groups);
        let same_icons = after
            .iter()
            .map(|(id, _)| id)
            .eq(before.iter().map(|(id, _)| id));
        if !same_icons {
            self.hovered = None; // icons moved under the mouse; the next mouse move fixes it
            Change::Relayout
        } else if after != before || self.focused != focused_before {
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
    ///  - not running, or `new_instance` (Shift+click) → launch it
    ///  - app not focused          → bring back its most recently used window
    ///  - focused, one window      → minimize it
    ///  - focused, several windows → focus the next one (cycle)
    ///
    /// Only decides; the caller performs the returned action (see `winops::Action`).
    pub fn click(&self, index: usize, new_instance: bool) -> Option<Action> {
        let group = self.groups.get(index)?;
        let first = match group.windows.first() {
            Some(&first) if !new_instance => first,
            _ => {
                let (target, args) = group.launch_target()?;
                return Some(Action::Launch { target, args });
            }
        };
        if self.focused != Some(index) {
            return Some(Action::Activate(group.last_active.unwrap_or(first)));
        }
        let current = group.last_active.unwrap_or(first);
        if group.windows.len() == 1 {
            Some(Action::Minimize(current))
        } else {
            let at = group
                .windows
                .iter()
                .position(|&w| w == current)
                .unwrap_or(0);
            Some(Action::Activate(
                group.windows[(at + 1) % group.windows.len()],
            ))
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
                    let shortcut = group.pin.as_ref().and_then(Pin::shortcut_path);
                    let shortcut = shortcut.as_deref().and_then(|p| p.to_str()).unwrap_or("");
                    let source = icons::Source {
                        shortcut,
                        app_id: &group.app_id,
                        exe_path: &group.exe_path,
                        window: group.windows.first().copied(),
                    };
                    group.icon = icons::load(&source, fetch_px).and_then(|px| upload(dc, &px).ok());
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

                // Indicator pill, only for running apps (a pinned app that's closed has none).
                if group.windows.is_empty() {
                    x += ICON + SPACING;
                    continue;
                }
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

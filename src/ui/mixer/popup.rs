//! The mixer's window: making it, showing it next to the widget, re-reading the sound, and the
//! mouse (press / drag a slider, click a button, the wheel over a row) and Esc.

use super::*;
use crate::ui::status::quick;

impl Popup {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class_name = wide!(crate::brand::ID, "Mixer");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(wndproc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Layered (we hand it finished pixels), on top, no taskbar button; it takes the
            // focus while open, for the wheel and Esc.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                wide!(crate::brand::NAME, " volume mixer"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            let fonts = match make_fonts() {
                Ok(f) => f,
                Err(e) => {
                    let _ = DestroyWindow(hwnd);
                    return Err(e);
                }
            };
            Ok(Self {
                hwnd,
                open: false,
                surface: None,
                fonts,
                tone: None,
                snap: audio::Snapshot::default(),
                master: None,
                pixels: HashMap::new(),
                icons: HashMap::new(),
                list_open: false,
                caption_w: 0.0,
                layout: Layout::default(),
                drag: None,
                hot: None,
                tracking: false,
                request: Request {
                    x: 0,
                    edge: 0,
                    below: false,
                    dpi: 96,
                },
                scale: 1.0,
                at: (0, 0),
            })
        }
    }

    /// Read the sound, lay out, draw, put on screen. Returns the window (to give it the focus).
    pub(super) fn show(&mut self, request: Request) -> Result<HWND> {
        if request.dpi != self.request.dpi {
            self.surface = None;
        }
        self.request = request;
        self.scale = self.request.dpi as f32 / 96.0;
        self.list_open = false;
        self.drag = None;
        self.hot = None;
        self.read_sound();
        self.open = true;
        self.relayout()?;
        unsafe {
            SetTimer(Some(self.hwnd), REFRESH_TIMER, REFRESH.as_millis() as u32, None);
        }
        Ok(self.hwnd)
    }

    /// Hide it and let go of everything but the window — the audio handles too, so a closed
    /// panel holds nothing of Windows' sound system. Returns whether it was open.
    pub(super) fn hide(&mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), REFRESH_TIMER);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
        self.tone = None;
        self.icons.clear();
        self.pixels.clear();
        self.snap = audio::Snapshot::default();
        self.drag = None;
        true
    }

    /// The devices, the apps and the master volume, fresh. Icons for apps new to the panel.
    fn read_sound(&mut self) {
        self.snap = audio::read();
        self.master = quick::volume();
        let size = (ICON * self.scale).round() as i32;
        for app in &self.snap.apps {
            self.pixels.entry(app.key.clone()).or_insert_with(|| {
                crate::apps::icons::load(
                    &crate::apps::icons::Source {
                        shortcut: "",
                        app_id: &app.key,
                        exe_path: &app.exe,
                        window: None,
                    },
                    size,
                )
            });
        }
    }

    /// Once a second while open: anything new to show? (Not mid-drag: the slider would fight
    /// the hand.)
    pub(super) fn refresh(&mut self) {
        if !self.open || self.drag.is_some() {
            return;
        }
        let before = (self.snap.summary(), self.master_shown());
        self.read_sound();
        if (self.snap.summary(), self.master_shown()) != before {
            self.redraw_all();
        }
    }

    fn master_shown(&self) -> Option<(u32, bool)> {
        self.master.map(|(l, m)| (percent(l), m))
    }

    /// The caption's text: the default device's name.
    pub(super) fn device_name(&self) -> String {
        self.snap
            .default
            .and_then(|i| self.snap.devices.get(i))
            .map_or_else(|| "No output device".into(), |d| d.name.clone())
    }

    /// Lay out for what's shown now (rows as fit on the screen), size and place the window,
    /// and draw.
    fn relayout(&mut self) -> Result<()> {
        let k = self.scale;
        let name = wide(&self.device_name());
        let text_w = paint::text_width(&self.fonts, &name, &self.fonts.caption).unwrap_or(150.0);
        // Icon, gap, name, gap, chevron, each side's inset.
        self.caption_w = INSET + 16.0 + 8.0 + text_w + 8.0 + 12.0 + INSET;

        let (mon_left, mon_top, mon_right, mon_bottom) =
            monitor_rect(self.request.x, self.request.edge);
        let gap = (GAP_FROM_WIDGET * k) as i32;
        let margin = (SCREEN_MARGIN * k) as i32;
        let room_px = if self.request.below {
            mon_bottom - margin - (self.request.edge + gap)
        } else {
            (self.request.edge - gap) - (mon_top + margin)
        };
        let room = room_px as f32 / k - SHADOW;
        let devices = self.snap.devices.len();
        let mut n = self.snap.apps.len();
        let mut l = layout(self.caption_w, devices, self.list_open, n);
        while l.h > room && n > 1 {
            n -= 1;
            l = layout(self.caption_w, devices, self.list_open, n);
        }
        self.layout = l;

        let (w, h) = (
            ((W + SHADOW) * k).ceil() as i32,
            ((self.layout.h + SHADOW) * k).ceil() as i32,
        );
        let panel_w = (W * k) as i32;
        let left = (self.request.x - panel_w / 2)
            .clamp(mon_left + margin, (mon_right - margin - w).max(mon_left));
        let panel_h = (self.layout.h * k).round() as i32;
        let top = if self.request.below {
            self.request.edge + gap
        } else {
            (self.request.edge - gap - panel_h).max(mon_top + margin)
        };
        self.at = (left, top);
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h)
        {
            self.surface = Some(Surface::new(w, h, self.request.dpi)?);
            self.tone = None;
            self.icons.clear();
        }
        self.paint()
    }

    /// Lay out again and draw (rows may have come or gone), logging a failure.
    fn redraw_all(&mut self) {
        if let Err(e) = self.relayout() {
            eprintln!("mixer layout failed: {e}");
        }
    }

    /// Draw again with the same layout (a level, a mute, the highlight changed).
    fn redraw(&mut self) {
        if let Err(e) = self.paint() {
            eprintln!("mixer paint failed: {e}");
        }
    }

    /// The apps shown (as many as fit).
    pub(super) fn shown_apps(&self) -> &[audio::App] {
        let n = self.layout.rows.len().min(self.snap.apps.len());
        &self.snap.apps[..n]
    }

    /// A press at (`x`, `y`): act on what's there.
    fn press(&mut self, x: f32, y: f32) {
        let hit = self.layout.hit(x, y);
        match hit {
            Some(Hit::Caption) => {
                self.list_open = !self.list_open;
                self.redraw_all();
            }
            Some(Hit::Device(i)) => {
                if let Some(d) = self.snap.devices.get(i)
                    && self.snap.default != Some(i)
                {
                    audio::set_default(&d.id.clone());
                }
                self.list_open = false;
                // The new device's volume and apps (the dock's widgets follow by themselves).
                self.read_sound();
                self.redraw_all();
            }
            Some(Hit::MasterMute) => {
                quick::toggle_mute();
                self.master = quick::volume();
                self.redraw();
            }
            Some(slider @ (Hit::MasterSlider | Hit::AppSlider(_))) => {
                self.drag = Some(slider);
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.drag_to(x);
            }
            Some(Hit::AppMute(i)) => {
                if let Some(app) = self.snap.apps.get_mut(i) {
                    app.muted = !app.muted;
                    audio::set_mute(app, app.muted);
                }
                self.redraw();
            }
            _ => {
                if self.list_open {
                    self.list_open = false;
                    self.redraw_all();
                }
            }
        }
    }

    /// The dragged slider follows the mouse at `x`.
    fn drag_to(&mut self, x: f32) {
        let Some(slider) = self.drag else {
            return;
        };
        let Some(track) = self.layout.track(slider) else {
            return;
        };
        let level = level_at(&track, x);
        match slider {
            Hit::MasterSlider => {
                if self.master_shown() == Some((percent(level), false)) {
                    return;
                }
                quick::set_volume(level);
                self.master = Some((level, false));
            }
            Hit::AppSlider(i) => {
                let Some(app) = self.snap.apps.get_mut(i) else {
                    return;
                };
                if percent(app.level) == percent(level) && !app.muted {
                    return;
                }
                audio::set_level(app, level);
                app.level = level;
                app.muted = false;
            }
            _ => return,
        }
        self.redraw();
    }

    /// The wheel turned `notches` over (`x`, `y`): the row's app, or else the master volume.
    fn wheel(&mut self, x: f32, y: f32, notches: i32) {
        let row = match self.layout.hit(x, y) {
            Some(Hit::AppRow(i) | Hit::AppSlider(i) | Hit::AppMute(i)) => Some(i),
            _ => None,
        };
        match row.and_then(|i| self.snap.apps.get_mut(i)) {
            Some(app) => {
                let level = stepped(app.level, notches, WHEEL_STEP);
                audio::set_level(app, level);
                app.level = level;
                app.muted = false;
            }
            None => {
                quick::step_volume(notches);
                self.master = quick::volume();
            }
        }
        self.redraw();
    }

    /// The mouse moved to (`x`, `y`) (no button down): light what's under it.
    fn hover(&mut self, x: f32, y: f32) {
        let hot = self.layout.hit(x, y).filter(|h| {
            matches!(
                h,
                Hit::Caption | Hit::Device(_) | Hit::MasterMute | Hit::AppMute(_)
            )
        });
        if hot != self.hot {
            self.hot = hot;
            self.redraw();
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// UTF-16 text for DirectWrite (no terminating zero: it takes a length).
pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// The monitor around a point (physical px): left, top, right, bottom.
fn monitor_rect(x: i32, y: i32) -> (i32, i32, i32, i32) {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            let r = info.rcMonitor;
            (r.left, r.top, r.right, r.bottom)
        } else {
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            )
        }
    }
}

fn make_fonts() -> Result<Fonts> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // Windows 11's icon font; Windows 10 has the same icons under another name.
        let icons = if crate::widgets::has_font(&dwrite, w!("Segoe Fluent Icons")) {
            w!("Segoe Fluent Icons")
        } else {
            w!("Segoe MDL2 Assets")
        };
        let font = |family, size: f32, weight: DWRITE_FONT_WEIGHT, italic: bool| {
            let f = dwrite.CreateTextFormat(
                family,
                None,
                weight,
                if italic {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            // Long names end in "…" instead of being cut mid-letter.
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = dwrite.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&trimming, &sign)?;
            Result::Ok(f)
        };
        let ui = w!("Segoe UI");
        let centred = |f: IDWriteTextFormat| -> Result<IDWriteTextFormat> {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            Ok(f)
        };
        let right = |f: IDWriteTextFormat| -> Result<IDWriteTextFormat> {
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_TRAILING)?;
            Ok(f)
        };
        Ok(Fonts {
            dwrite: dwrite.clone(),
            caption: font(ui, 13.0, DWRITE_FONT_WEIGHT_BOLD, false)?,
            label: font(ui, 12.0, DWRITE_FONT_WEIGHT_BOLD, false)?,
            name: font(ui, 13.0, DWRITE_FONT_WEIGHT_BOLD, false)?,
            small: font(ui, 11.0, DWRITE_FONT_WEIGHT_NORMAL, false)?,
            number: right(font(ui, 13.0, DWRITE_FONT_WEIGHT_EXTRA_BOLD, true)?)?,
            big_number: right(font(ui, 20.0, DWRITE_FONT_WEIGHT_EXTRA_BOLD, true)?)?,
            icon: centred(font(icons, 16.0, DWRITE_FONT_WEIGHT_NORMAL, false)?)?,
            big_icon: centred(font(icons, 20.0, DWRITE_FONT_WEIGHT_NORMAL, false)?)?,
            note: centred(font(ui, 11.0, DWRITE_FONT_WEIGHT_EXTRA_BOLD, false)?)?,
        })
    }
}

/// Mouse position in the panel, logical px.
fn mouse(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

thread_local! {
    /// Wheel turns smaller than a notch (touchpads), carried over to the next turn.
    static WHEEL_REST: Cell<i32> = const { Cell::new(0) };
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Lost the focus (a click elsewhere, Alt+Tab, the Win key): close — posted, since
            // this arrives in the middle of whatever took the focus.
            WM_ACTIVATE => {
                if wparam.0 & 0xFFFF == WA_INACTIVE as usize {
                    let _ = PostMessageW(Some(hwnd), CLOSE_MSG, WPARAM(0), LPARAM(0));
                }
                LRESULT(0)
            }
            CLOSE_MSG => {
                close();
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == REFRESH_TIMER => {
                with_state(|s| s.as_mut().map(Popup::refresh));
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                with_state(|s| {
                    let p = s.as_mut().filter(|p| p.open)?;
                    let (x, y) = mouse(lparam, p.scale);
                    p.press(x, y);
                    Some(())
                });
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                with_state(|s| {
                    let p = s.as_mut().filter(|p| p.open)?;
                    if !p.tracking {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        p.tracking = TrackMouseEvent(&mut tme).is_ok();
                    }
                    let (x, y) = mouse(lparam, p.scale);
                    if p.drag.is_some() {
                        p.drag_to(x);
                    } else {
                        p.hover(x, y);
                    }
                    Some(())
                });
                LRESULT(0)
            }
            0x02A3 /* WM_MOUSELEAVE */ => {
                with_state(|s| {
                    let p = s.as_mut()?;
                    p.tracking = false;
                    if p.open && p.hot.take().is_some() {
                        p.redraw();
                    }
                    Some(())
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let dragging = with_state(|s| s.as_mut().and_then(|p| p.drag.take())).flatten();
                if dragging.is_some() {
                    let _ = ReleaseCapture();
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                with_state(|s| s.as_mut().map(|p| p.drag = None));
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32 + WHEEL_REST.get();
                let notches = delta / WHEEL_DELTA as i32;
                WHEEL_REST.set(delta % WHEEL_DELTA as i32);
                if notches != 0 {
                    // The wheel's point is on the screen, not in the window.
                    let sx = (lparam.0 & 0xFFFF) as i16 as i32;
                    let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    with_state(|s| {
                        let p = s.as_mut().filter(|p| p.open)?;
                        let x = (sx - p.at.0) as f32 / p.scale;
                        let y = (sy - p.at.1) as f32 / p.scale;
                        p.wheel(x, y, notches);
                        Some(())
                    });
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                if VIRTUAL_KEY(wparam.0 as u16) == VK_ESCAPE {
                    close();
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

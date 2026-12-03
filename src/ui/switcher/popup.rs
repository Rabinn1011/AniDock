//! The switcher's window: making it, showing it for a list of apps, the live picture, the
//! mouse and the keys.

use super::*;

impl Popup {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class_name = wide!(crate::brand::ID, "Switcher");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(wndproc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Layered (we hand it finished pixels), on top, no taskbar button. Unlike the
            // previews it may be activated: it takes the keys while open.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                class_name,
                wide!(crate::brand::NAME, " switcher"),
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
                entries: Vec::new(),
                icons: Vec::new(),
                rows: Vec::new(),
                listed: true,
                current: None,
                hl: 0,
                thumb: 0,
                thumb_of: None,
                picture: D2D_RECT_F::default(),
                size: (0.0, 0.0),
                scale: 1.0,
                dpi: 96,
                at: (0, 0),
                tracking: false,
            })
        }
    }

    /// Lay out `request`, draw, put on screen. Returns the window (to give it the focus).
    pub(super) fn show(&mut self, request: Request) -> Result<HWND> {
        let scale = request.dpi as f32 / 96.0;
        // As tall as the screen allows under the bar; past that, fewer rows (layout::fit).
        let (_, bottom) = work_span(request.left, request.top);
        let room = (bottom - request.top) as f32 / scale - SCREEN_MARGIN - 2.0 * PAD;
        let counts: Vec<usize> = request.entries.iter().map(|e| e.windows.len()).collect();
        let (rows, listed) = fit(&counts, room);
        let size = popup_size(height(&rows));
        let (w, h) = (
            (size.0 * scale).ceil() as i32,
            (size.1 * scale).ceil() as i32,
        );
        let (left_edge, right_edge) = crate::ui::preview::monitor_span(request.left, request.top);
        let margin = (SCREEN_MARGIN * scale) as i32;
        let left = request
            .left
            .clamp(left_edge + margin, (right_edge - margin - w).max(left_edge));
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h)
            || self.dpi != request.dpi
        {
            self.surface = Some(Surface::new(w, h, request.dpi)?);
        }
        let Some(surface) = &self.surface else {
            return Err(windows::core::Error::empty());
        };
        self.icons = request
            .entries
            .iter()
            .map(|e| {
                let px = e.pixels.as_ref()?;
                crate::ui::ghost::upload(&surface.target, px).ok()
            })
            .collect();
        self.entries = request.entries;
        self.rows = rows;
        self.listed = listed;
        self.current = request.current;
        self.hl = 0;
        self.size = size;
        self.scale = scale;
        self.dpi = request.dpi;
        self.at = (left, request.top);
        self.open = true;
        self.update_picture();
        self.paint()?;
        Ok(self.hwnd)
    }

    /// Hide it and let go of everything but the window. Returns whether it was open.
    pub(super) fn hide(&mut self) -> bool {
        if !self.open {
            return false;
        }
        self.open = false;
        self.drop_thumb();
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.surface = None;
        self.icons.clear();
        self.entries.clear();
        self.rows.clear();
        true
    }

    /// The window row `i` switches to: an app's most recent one, or that window.
    pub(super) fn target(&self, i: usize) -> Option<&Window> {
        match self.rows.get(i)?.kind {
            Kind::App(e) => self.entries.get(e)?.windows.first(),
            Kind::Window(e, k) => self.entries.get(e)?.windows.get(k),
        }
    }

    /// Is row `i` the window in front? (An app with its windows listed: the window's row.)
    pub(super) fn is_current(&self, i: usize) -> bool {
        let Some(current) = self.current else {
            return false;
        };
        match self.rows.get(i).map(|r| r.kind) {
            Some(Kind::App(e)) => self.entries.get(e).is_some_and(|en| {
                let listed_here = self.listed && en.windows.len() > 1;
                !listed_here && en.windows.iter().any(|w| w.hwnd == current)
            }),
            Some(Kind::Window(e, k)) => self
                .entries
                .get(e)
                .and_then(|en| en.windows.get(k))
                .is_some_and(|w| w.hwnd == current),
            None => false,
        }
    }

    /// Move the highlight to row `i`: redraw, and the picture follows.
    pub(super) fn set_hl(&mut self, i: usize) {
        if i == self.hl || i >= self.rows.len() {
            return;
        }
        self.hl = i;
        self.update_picture();
        if let Err(e) = self.paint() {
            eprintln!("switcher paint failed: {e}");
        }
    }

    /// The live picture of the highlighted row's window (none for a minimized one: Windows has
    /// no live picture of it, so its icon stands in).
    fn update_picture(&mut self) {
        let Some(win) = self.target(self.hl) else {
            self.drop_thumb();
            return;
        };
        let (hwnd, minimized) = (win.hwnd, win.minimized);
        let bx = picture_box();
        if minimized {
            self.drop_thumb();
            self.thumb_of = Some(hwnd);
            self.picture = bx;
            return;
        }
        if self.thumb_of == Some(hwnd) && self.thumb != 0 {
            return;
        }
        self.drop_thumb();
        self.thumb = unsafe { DwmRegisterThumbnail(self.hwnd, hwnd).unwrap_or(0) };
        self.thumb_of = Some(hwnd);
        // The window minus its invisible resize borders, as in the previews.
        let source = crate::ui::preview::visible_part(hwnd, self.thumb);
        let dims = match source {
            Some(r) => Some(((r.right - r.left) as f32, (r.bottom - r.top) as f32)),
            None => crate::ui::preview::source_size(self.thumb),
        };
        self.picture = dims.map_or(bx, |(w, h)| fit_picture(bx, w, h));
        if self.thumb == 0 {
            return;
        }
        let k = self.scale;
        let r = self.picture;
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: if source.is_some() {
                DWM_TNP_RECTSOURCE
            } else {
                0
            } | DWM_TNP_RECTDESTINATION
                | DWM_TNP_VISIBLE
                | DWM_TNP_OPACITY
                | DWM_TNP_SOURCECLIENTAREAONLY,
            rcDestination: RECT {
                left: (r.left * k).round() as i32,
                top: (r.top * k).round() as i32,
                right: (r.right * k).round() as i32,
                bottom: (r.bottom * k).round() as i32,
            },
            rcSource: source.unwrap_or_default(),
            opacity: 255,
            fVisible: BOOL(1),
            fSourceClientAreaOnly: BOOL(0),
        };
        unsafe {
            let _ = DwmUpdateThumbnailProperties(self.thumb, &props);
        }
    }

    fn drop_thumb(&mut self) {
        if self.thumb != 0 {
            unsafe {
                let _ = DwmUnregisterThumbnail(self.thumb);
            }
        }
        self.thumb = 0;
        self.thumb_of = None;
    }

    /// The row under the mouse (logical px in the popup): only over the list column.
    fn row_under(&self, x: f32, y: f32) -> Option<usize> {
        if !(PAD..PAD + LIST_W).contains(&x) {
            return None;
        }
        row_at(&self.rows, y - PAD)
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        self.drop_thumb();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn make_fonts() -> Result<Fonts> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let font = |size: f32, weight: DWRITE_FONT_WEIGHT| -> Result<IDWriteTextFormat> {
            let f = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            // Long names and titles end in "…" instead of being cut mid-letter.
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = dwrite.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&trimming, &sign)?;
            Ok(f)
        };
        Ok(Fonts {
            dwrite: dwrite.clone(),
            app: font(13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?,
            window: font(12.0, DWRITE_FONT_WEIGHT_NORMAL)?,
            small: font(11.0, DWRITE_FONT_WEIGHT_NORMAL)?,
        })
    }
}

/// Switch to row `i`'s window (restored if minimized), and close.
fn choose(i: usize) {
    let target = with_state(|s| s.as_ref()?.target(i).map(|w| w.hwnd)).flatten();
    if let Some(hwnd) = target {
        // First the switch (we still have the focus, so Windows lets us hand it on), then
        // close: closing first would let Windows pick some window to activate meanwhile.
        crate::apps::winops::activate(hwnd);
    }
    close();
}

/// Esc: back to the window that was in front, and close.
fn dismiss() {
    let back = with_state(|s| s.as_ref()?.current).flatten();
    if let Some(hwnd) = back {
        crate::apps::winops::activate(hwnd);
    }
    close();
}

/// Mouse position in the popup, logical px.
fn mouse(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // Lost the focus (a click elsewhere, Alt+Tab, Win key): close — posted, since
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
            WM_MOUSEMOVE => {
                with_state(|s| {
                    let Some(p) = s.as_mut().filter(|p| p.open) else {
                        return;
                    };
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
                    if let Some(i) = p.row_under(x, y) {
                        p.set_hl(i);
                    }
                });
                LRESULT(0)
            }
            // (The highlight stays where the mouse left it: the keys carry on from there.)
            0x02A3 /* WM_MOUSELEAVE */ => {
                with_state(|s| s.as_mut().map(|p| p.tracking = false));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let row = with_state(|s| {
                    let p = s.as_ref().filter(|p| p.open)?;
                    let (x, y) = mouse(lparam, p.scale);
                    p.row_under(x, y)
                })
                .flatten();
                if let Some(i) = row {
                    choose(i);
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key = VIRTUAL_KEY(wparam.0 as u16);
                let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                let picked = with_state(|s| {
                    let p = s.as_mut().filter(|p| p.open)?;
                    let last = p.rows.len().saturating_sub(1);
                    let to = match key {
                        VK_DOWN => (p.hl + 1).min(last),
                        VK_TAB if !shift => (p.hl + 1).min(last),
                        VK_UP => p.hl.saturating_sub(1),
                        VK_TAB => p.hl.saturating_sub(1),
                        VK_HOME => 0,
                        VK_END => last,
                        VK_RETURN | VK_SPACE => return Some(Some(p.hl)),
                        _ => return None,
                    };
                    p.set_hl(to);
                    Some(None)
                })
                .flatten();
                match (key, picked) {
                    (VK_ESCAPE, _) => dismiss(),
                    (_, Some(Some(i))) => choose(i),
                    _ => {}
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

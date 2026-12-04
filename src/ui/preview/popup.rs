//! The popup window: creating it, showing / hiding it for an app, placing the live
//! thumbnails, the mouse over its cards, and its window procedure.

use super::*;

impl Popup {
    pub(super) fn new() -> Result<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?;
            let class_name = wide!(crate::brand::ID, "Preview");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(wndproc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Layered (we hand it finished pixels), never activated (clicking it must not take
            // the focus from the app you're about to switch to), on top, no taskbar button.
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                class_name,
                wide!(crate::brand::NAME, " preview"),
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
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let title_font = font(&dwrite, 12.0)?;
            // Long titles end in "…" instead of being cut mid-letter.
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = dwrite.CreateEllipsisTrimmingSign(&title_font)?;
            title_font.SetTrimming(&trimming, &sign)?;
            let label_font = font(&dwrite, 12.5)?;
            label_font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            Ok(Self {
                hwnd,
                surface: None,
                dwrite,
                title_font,
                label_font,
                shown: None,
                content: Content::Cards(Vec::new()),
                pixels: None,
                size: (0.0, 0.0),
                scale: 1.0,
                at: (0, 0),
                hot: None,
                tracking: false,
            })
        }
    }

    pub(super) fn is_label(&self) -> bool {
        self.shown.is_some() && matches!(self.content, Content::Label(_))
    }

    /// Lay out `facts`, register the pictures, draw, put on screen.
    pub(super) fn show(&mut self, facts: Facts) -> Result<()> {
        let scale = facts.dpi as f32 / 96.0;
        let same_app = self.shown.as_deref() == Some(&facts.app_id);
        if !same_app {
            self.hot = None;
        }
        // Old thumbnails: keep the ones of windows still there (no flicker), drop the rest.
        let mut old = match std::mem::replace(&mut self.content, Content::Cards(Vec::new())) {
            Content::Cards(cards) => cards,
            Content::Label(_) => Vec::new(),
        };
        if !same_app {
            unregister(&mut old);
        }
        let monitor = monitor_width(facts.x, facts.bottom) as f32 / scale;
        let (content, size) = if facts.windows.is_empty() {
            unregister(&mut old);
            let text: Vec<u16> = facts.name.encode_utf16().collect();
            let width = self.text_width(&text, &self.label_font)? + 2.0 * LABEL_PAD;
            (Content::Label(text), (width.ceil(), LABEL_H))
        } else {
            let mut cards: Vec<Card> = facts
                .windows
                .iter()
                .map(|(hwnd, title)| {
                    let reuse = old.iter().position(|c| c.hwnd == *hwnd);
                    let thumb = match reuse {
                        Some(i) => std::mem::replace(&mut old[i].thumb, 0),
                        None => unsafe { DwmRegisterThumbnail(self.hwnd, *hwnd).unwrap_or(0) },
                    };
                    Card {
                        hwnd: *hwnd,
                        title: title.encode_utf16().collect(),
                        thumb,
                        source: visible_part(*hwnd, thumb),
                        rect: D2D_RECT_F::default(),
                        picture: D2D_RECT_F::default(),
                    }
                })
                .collect();
            unregister(&mut old);
            let sources: Vec<Option<(f32, f32)>> = cards
                .iter()
                .map(|c| match c.source {
                    Some(r) => Some(((r.right - r.left) as f32, (r.bottom - r.top) as f32)),
                    None => source_size(c.thumb),
                })
                .collect();
            let (size, rects) = layout(&sources, monitor - 2.0 * SCREEN_MARGIN);
            for (card, (rect, picture)) in cards.iter_mut().zip(rects) {
                card.rect = rect;
                card.picture = picture;
            }
            (Content::Cards(cards), size)
        };
        self.content = content;
        if self.hot.is_some_and(|(i, _)| match &self.content {
            Content::Cards(c) => i >= c.len(),
            Content::Label(_) => true,
        }) {
            self.hot = None;
        }
        // Labels let the mouse through (nothing to click); cards take it.
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            let want = if matches!(self.content, Content::Label(_)) {
                ex | transparent
            } else {
                ex & !transparent
            };
            if want != ex {
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, want);
            }
        }

        // Centred over the icon, kept on the screen.
        let (w, h) = (
            (size.0 * scale).ceil() as i32,
            (size.1 * scale).ceil() as i32,
        );
        let (left_edge, right_edge) = monitor_span(facts.x, facts.bottom);
        let margin = (SCREEN_MARGIN * scale) as i32;
        let left =
            (facts.x - w / 2).clamp(left_edge + margin, (right_edge - margin - w).max(left_edge));
        self.at = (
            left,
            if facts.below {
                facts.bottom
            } else {
                facts.bottom - h
            },
        );
        self.size = size;
        let rescale = scale != self.scale;
        self.scale = scale;
        let new_icon = !same_app || rescale;
        self.pixels = facts.pixels;
        self.shown = Some(facts.app_id);
        if self
            .surface
            .as_ref()
            .is_none_or(|s| s.width != w || s.height != h)
            || rescale
        {
            self.surface = Some(Surface::new(w, h, facts.dpi)?);
        }
        if new_icon && let Some(s) = &mut self.surface {
            s.icon = None;
        }
        self.place_thumbnails();
        self.paint()
    }

    pub(super) fn hide(&mut self) {
        if self.shown.take().is_none() {
            return;
        }
        if let Content::Cards(cards) = &mut self.content {
            unregister(cards);
        }
        self.content = Content::Cards(Vec::new());
        self.hot = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        // The bitmap goes too: nothing kept while idle.
        self.surface = None;
    }

    /// Tell DWM where each picture goes (physical px in our window).
    pub(super) fn place_thumbnails(&self) {
        let Content::Cards(cards) = &self.content else {
            return;
        };
        let k = self.scale;
        for card in cards.iter().filter(|c| c.thumb != 0) {
            let r = card.picture;
            let crop = if card.source.is_some() {
                DWM_TNP_RECTSOURCE
            } else {
                0
            };
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: crop
                    | DWM_TNP_RECTDESTINATION
                    | DWM_TNP_VISIBLE
                    | DWM_TNP_OPACITY
                    | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: RECT {
                    left: (r.left * k).round() as i32,
                    top: (r.top * k).round() as i32,
                    right: (r.right * k).round() as i32,
                    bottom: (r.bottom * k).round() as i32,
                },
                rcSource: card.source.unwrap_or_default(),
                opacity: 255,
                fVisible: BOOL(1),
                // The whole window, title bar included (it's how you recognise it).
                fSourceClientAreaOnly: BOOL(0),
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(card.thumb, &props);
            }
        }
    }

    /// What's under the mouse (logical px in the popup).
    pub(super) fn hit(&self, x: f32, y: f32) -> Option<(usize, bool)> {
        let Content::Cards(cards) = &self.content else {
            return None;
        };
        let inside = |r: &D2D_RECT_F| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        let i = cards.iter().position(|c| inside(&c.rect))?;
        Some((i, inside(&close_rect(&cards[i].rect))))
    }

    pub(super) fn set_hot(&mut self, hot: Option<(usize, bool)>) {
        if self.hot != hot {
            self.hot = hot;
            if let Err(e) = self.paint() {
                eprintln!("preview paint failed: {e}");
            }
        }
    }

    pub(super) fn card_window(&self, i: usize) -> Option<HWND> {
        match &self.content {
            Content::Cards(cards) => cards.get(i).map(|c| c.hwnd),
            Content::Label(_) => None,
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        if let Content::Cards(cards) = &mut self.content {
            unregister(cards);
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Mouse position in the popup, logical px.
pub(super) fn mouse(lparam: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / scale, y / scale)
}

pub(super) extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            // Clicking it must not activate it (see `Popup::new`).
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_TIMER if wparam.0 == SHOW_TIMER => {
                let _ = KillTimer(Some(hwnd), SHOW_TIMER);
                let pending = with_state(|s| (s.source, s.hovered.clone()));
                if let Some((Some(source), Some(app))) = pending {
                    show(source, &app);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == HIDE_TIMER => {
                let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                // Back on the popup or an icon in the meantime: stay.
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                let mut r = RECT::default();
                let over = GetWindowRect(hwnd, &mut r).is_ok()
                    && cursor.x >= r.left
                    && cursor.x < r.right
                    && cursor.y >= r.top
                    && cursor.y < r.bottom;
                let on_icon = with_state(|s| s.hovered.is_some()) == Some(true);
                if !over && !on_icon {
                    hide();
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                with_state(|s| {
                    let Some(p) = &mut s.popup else {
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
                    let _ = KillTimer(Some(hwnd), HIDE_TIMER);
                    let (x, y) = mouse(lparam, p.scale);
                    let hot = p.hit(x, y);
                    p.set_hot(hot);
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                with_state(|s| {
                    if let Some(p) = &mut s.popup {
                        p.tracking = false;
                        p.set_hot(None);
                    }
                });
                SetTimer(Some(hwnd), HIDE_TIMER, HIDE_DELAY_MS, None);
                LRESULT(0)
            }
            // Click a card: switch to that window. Its ×: close the window (the card goes
            // once it has closed; the app may ask "save changes?" first).
            WM_LBUTTONUP => {
                let target = with_state(|s| {
                    let p = s.popup.as_ref()?;
                    let (x, y) = mouse(lparam, p.scale);
                    let (i, on_close) = p.hit(x, y)?;
                    Some((p.card_window(i)?, on_close))
                })
                .flatten();
                match target {
                    Some((window, true)) => crate::apps::winops::close(window),
                    Some((window, false)) => {
                        hide();
                        crate::apps::winops::activate(window);
                    }
                    None => {}
                }
                LRESULT(0)
            }
            // Middle-click a card: close that window (as on the Windows taskbar).
            WM_MBUTTONUP => {
                let window = with_state(|s| {
                    let p = s.popup.as_ref()?;
                    let (x, y) = mouse(lparam, p.scale);
                    p.card_window(p.hit(x, y)?.0)
                })
                .flatten();
                if let Some(window) = window {
                    crate::apps::winops::close(window);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

//! Drawing the switcher: the panel, the rows, the picture box and its caption; then handing the
//! pixels to Windows.

use super::*;

impl Popup {
    pub(super) fn paint(&mut self) -> Result<()> {
        let Some(s) = &self.surface else {
            return Ok(());
        };
        let (t, brush) = (&s.target, &s.brush);
        let (w, h) = self.size;
        unsafe {
            t.BeginDraw();
            t.Clear(Some(&rgba(0x000000, 0.0)));
            let half = 0.5; // keep the 1 px outline on whole pixels
            let panel = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: half,
                    top: half,
                    right: w - half,
                    bottom: h - half,
                },
                radiusX: PANEL_RADIUS,
                radiusY: PANEL_RADIUS,
            };
            brush.SetColor(&rgba(PANEL.0, PANEL.1));
            t.FillRoundedRectangle(&panel, brush);
            brush.SetColor(&rgba(OUTLINE.0, OUTLINE.1));
            t.DrawRoundedRectangle(&panel, brush, 1.0, None);
            for i in 0..self.rows.len() {
                self.paint_row(t, brush, i)?;
            }
            self.paint_preview(t, brush);
            t.EndDraw(None, None)?;

            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT {
                    x: self.at.0,
                    y: self.at.1,
                }),
                Some(&SIZE {
                    cx: s.width,
                    cy: s.height,
                }),
                Some(s.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !IsWindowVisible(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_SHOW);
            }
            // Above the top bar and the dock (all topmost; the last one raised wins).
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        Ok(())
    }

    fn paint_row(
        &self,
        t: &ID2D1DCRenderTarget,
        brush: &ID2D1SolidColorBrush,
        i: usize,
    ) -> Result<()> {
        let row = self.rows[i];
        let r = D2D_RECT_F {
            left: PAD,
            top: PAD + row.top,
            right: PAD + LIST_W,
            bottom: PAD + row.top + row.height,
        };
        let mid = (r.top + r.bottom) / 2.0;
        unsafe {
            if row.line_above {
                brush.SetColor(&rgba(SEPARATOR.0, SEPARATOR.1));
                let y = (r.top - SEP_GAP / 2.0).floor() + 0.5;
                t.DrawLine(
                    Vector2 {
                        X: r.left + 6.0,
                        Y: y,
                    },
                    Vector2 {
                        X: r.right - 6.0,
                        Y: y,
                    },
                    brush,
                    1.0,
                    None,
                );
            }
            if i == self.hl {
                brush.SetColor(&rgba(HIGHLIGHT.0, HIGHLIGHT.1));
                let bg = D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: 6.0,
                    radiusY: 6.0,
                };
                t.FillRoundedRectangle(&bg, brush);
            }
            // The window in front: a short bar in the theme's accent at the row's left edge.
            if self.is_current(i) {
                let inset = if row.height > WIN_ROW { 9.0 } else { 6.0 };
                brush.SetColor(&rgba(crate::theme::rgb(crate::theme::Role::Accent), 1.0));
                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: r.left + 2.0,
                        top: r.top + inset,
                        right: r.left + 5.0,
                        bottom: r.bottom - inset,
                    },
                    radiusX: 1.5,
                    radiusY: 1.5,
                };
                t.FillRoundedRectangle(&bar, brush);
            }
            let (text, font, colour, tag) = match row.kind {
                Kind::App(e) => {
                    let en = &self.entries[e];
                    if let Some(icon) = &self.icons[e] {
                        let at = D2D_RECT_F {
                            left: r.left + ROW_PAD,
                            top: mid - ICON / 2.0,
                            right: r.left + ROW_PAD + ICON,
                            bottom: mid + ICON / 2.0,
                        };
                        t.DrawBitmap(
                            icon,
                            Some(&at),
                            1.0,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                    let n = en.windows.len();
                    let tag = if n > 1 && !self.listed {
                        Some((format!("{n} windows"), false))
                    } else if n == 1 && en.windows[0].minimized {
                        Some(("minimized".to_owned(), true))
                    } else {
                        None
                    };
                    (en.name.as_str(), &self.fonts.app, TEXT, tag)
                }
                Kind::Window(e, k) => {
                    let win = &self.entries[e].windows[k];
                    let tag = win.minimized.then(|| ("minimized".to_owned(), true));
                    (win.title.as_str(), &self.fonts.window, (TEXT.0, 0.78), tag)
                }
            };
            // A tag at the right end ("minimized" on a little plate, or "3 windows").
            let mut right = r.right - ROW_PAD;
            if let Some((label, plate)) = tag {
                let label: Vec<u16> = label.encode_utf16().collect();
                let tw = self.text_width(&label, &self.fonts.small)?;
                let pad = if plate { 6.0 } else { 0.0 };
                let box_ = D2D_RECT_F {
                    left: right - tw - 2.0 * pad,
                    top: mid - 8.0,
                    right,
                    bottom: mid + 8.0,
                };
                if plate {
                    brush.SetColor(&rgba(TAG.0, TAG.1));
                    let bg = D2D1_ROUNDED_RECT {
                        rect: box_,
                        radiusX: 8.0,
                        radiusY: 8.0,
                    };
                    t.FillRoundedRectangle(&bg, brush);
                }
                brush.SetColor(&rgba(DIM.0, DIM.1));
                let at = D2D_RECT_F {
                    left: box_.left + pad,
                    ..box_
                };
                t.DrawText(
                    &label,
                    &self.fonts.small,
                    &at,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                right = box_.left - 8.0;
            }
            let text: Vec<u16> = text.encode_utf16().collect();
            brush.SetColor(&rgba(colour.0, colour.1));
            let at = D2D_RECT_F {
                left: r.left + TEXT_X,
                top: r.top,
                right,
                bottom: r.bottom,
            };
            t.DrawText(
                &text,
                font,
                &at,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    /// The picture box (DWM draws the live picture over it) and the caption under it. No live
    /// picture (minimized, or Windows refused): the app's icon, big, instead.
    fn paint_preview(&self, t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush) {
        let bx = picture_box();
        let entry = match self.rows.get(self.hl).map(|r| r.kind) {
            Some(Kind::App(e) | Kind::Window(e, _)) => e,
            None => return,
        };
        let Some(win) = self.target(self.hl) else {
            return;
        };
        let icon = self.icons.get(entry).and_then(Option::as_ref);
        unsafe {
            brush.SetColor(&rgba(BOX.0, BOX.1));
            let bg = D2D1_ROUNDED_RECT {
                rect: bx,
                radiusX: 6.0,
                radiusY: 6.0,
            };
            t.FillRoundedRectangle(&bg, brush);
            if self.thumb == 0 {
                let (cx, cy) = ((bx.left + bx.right) / 2.0, (bx.top + bx.bottom) / 2.0);
                if let Some(icon) = icon {
                    let side = 48.0;
                    let at = D2D_RECT_F {
                        left: cx - side / 2.0,
                        top: cy - side / 2.0 - 10.0,
                        right: cx + side / 2.0,
                        bottom: cy + side / 2.0 - 10.0,
                    };
                    t.DrawBitmap(
                        icon,
                        Some(&at),
                        0.85,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    );
                }
                let note: Vec<u16> = if win.minimized {
                    "Minimized"
                } else {
                    "No preview"
                }
                .encode_utf16()
                .collect();
                brush.SetColor(&rgba(DIM.0, DIM.1));
                let at = D2D_RECT_F {
                    left: bx.left,
                    top: cy + 22.0,
                    right: bx.right,
                    bottom: cy + 40.0,
                };
                self.fonts
                    .small
                    .SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)
                    .ok();
                t.DrawText(
                    &note,
                    &self.fonts.small,
                    &at,
                    brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                self.fonts
                    .small
                    .SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)
                    .ok();
            }
            // Caption: small icon + the window's title.
            let mid = bx.bottom + 4.0 + CAPTION_H / 2.0;
            let mut left = bx.left + 2.0;
            if let Some(icon) = icon {
                let at = D2D_RECT_F {
                    left,
                    top: mid - SMALL_ICON / 2.0,
                    right: left + SMALL_ICON,
                    bottom: mid + SMALL_ICON / 2.0,
                };
                t.DrawBitmap(
                    icon,
                    Some(&at),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                left += SMALL_ICON + 7.0;
            }
            let title: Vec<u16> = win.title.encode_utf16().collect();
            brush.SetColor(&rgba(TEXT.0, 0.78));
            let at = D2D_RECT_F {
                left,
                top: mid - CAPTION_H / 2.0,
                right: bx.right - 2.0,
                bottom: mid + CAPTION_H / 2.0,
            };
            t.DrawText(
                &title,
                &self.fonts.window,
                &at,
                brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    fn text_width(&self, text: &[u16], font: &IDWriteTextFormat) -> Result<f32> {
        unsafe {
            let layout = self
                .fonts
                .dwrite
                .CreateTextLayout(text, font, 1000.0, 100.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(m.widthIncludingTrailingWhitespace)
        }
    }
}

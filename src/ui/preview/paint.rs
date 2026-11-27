//! Drawing the popup: panel, cards (title, icon, close button), the name label.

use super::*;

impl Popup {
    pub(super) fn text_width(&self, text: &[u16], font: &IDWriteTextFormat) -> Result<f32> {
        unsafe {
            let layout = self.dwrite.CreateTextLayout(text, font, 1000.0, 100.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            Ok(m.widthIncludingTrailingWhitespace)
        }
    }

    /// Draw the popup and hand it to Windows.
    pub(super) fn paint(&mut self) -> Result<()> {
        let radius = if self.is_label() {
            self.size.1 / 2.0 // a pill
        } else {
            PANEL_RADIUS
        };
        let Some(s) = &mut self.surface else {
            return Ok(());
        };
        if s.icon.is_none() {
            s.icon = self
                .pixels
                .as_ref()
                .and_then(|px| crate::ui::ghost::upload(&s.target, px).ok());
        }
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
                radiusX: radius,
                radiusY: radius,
            };
            brush.SetColor(&rgba(PANEL.0, PANEL.1));
            t.FillRoundedRectangle(&panel, brush);
            brush.SetColor(&rgba(OUTLINE.0, OUTLINE.1));
            t.DrawRoundedRectangle(&panel, brush, 1.0, None);
            brush.SetColor(&rgba(TEXT.0, TEXT.1));
            match &self.content {
                Content::Label(text) => {
                    let rect = D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: w,
                        bottom: h,
                    };
                    t.DrawText(
                        text,
                        &self.label_font,
                        &rect,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                Content::Cards(cards) => {
                    for (i, card) in cards.iter().enumerate() {
                        let hot = self.hot.filter(|&(h, _)| h == i);
                        paint_card(t, brush, s.icon.as_ref(), &self.title_font, card, hot);
                    }
                }
            }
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
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
            // Above the dock (both are topmost; the last one raised wins).
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        Ok(())
    }
}

pub(super) fn paint_card(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    icon: Option<&ID2D1Bitmap>,
    font: &IDWriteTextFormat,
    card: &Card,
    hot: Option<(usize, bool)>,
) {
    let r = card.rect;
    unsafe {
        if hot.is_some() {
            brush.SetColor(&rgba(CARD_HOVER.0, CARD_HOVER.1));
            let bg = D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 6.0,
                radiusY: 6.0,
            };
            t.FillRoundedRectangle(&bg, brush);
        }
        // Title row: icon, title, (×).
        let row_top = r.top + CARD_PAD;
        let mid = row_top + TITLE_H / 2.0;
        let icon_rect = D2D_RECT_F {
            left: r.left + CARD_PAD,
            top: mid - SMALL_ICON / 2.0,
            right: r.left + CARD_PAD + SMALL_ICON,
            bottom: mid + SMALL_ICON / 2.0,
        };
        if let Some(icon) = icon {
            t.DrawBitmap(
                icon,
                Some(&icon_rect),
                1.0,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
        let close = close_rect(&r);
        let text = D2D_RECT_F {
            left: icon_rect.right + 6.0,
            top: row_top,
            right: close.left - 2.0,
            bottom: row_top + TITLE_H,
        };
        brush.SetColor(&rgba(TEXT.0, TEXT.1));
        t.DrawText(
            &card.title,
            font,
            &text,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
        if let Some((_, on_close)) = hot {
            if on_close {
                brush.SetColor(&rgba(CLOSE_HOT.0, CLOSE_HOT.1));
                let bg = D2D1_ROUNDED_RECT {
                    rect: close,
                    radiusX: 4.0,
                    radiusY: 4.0,
                };
                t.FillRoundedRectangle(&bg, brush);
            }
            brush.SetColor(&rgba(TEXT.0, TEXT.1));
            let (cx, cy, a) = (
                (close.left + close.right) / 2.0,
                (close.top + close.bottom) / 2.0,
                4.5,
            );
            let line = |x0: f32, y0: f32, x1: f32, y1: f32| {
                t.DrawLine(
                    Vector2 { X: x0, Y: y0 },
                    Vector2 { X: x1, Y: y1 },
                    brush,
                    1.2,
                    None,
                );
            };
            line(cx - a, cy - a, cx + a, cy + a);
            line(cx - a, cy + a, cx + a, cy - a);
        }
        // No picture (Windows wouldn't give one): the app's icon, big, instead.
        if card.thumb == 0
            && let Some(icon) = icon
        {
            let p = card.picture;
            let side = 48.0_f32.min(p.bottom - p.top);
            let (cx, cy) = ((p.left + p.right) / 2.0, (p.top + p.bottom) / 2.0);
            let rect = D2D_RECT_F {
                left: cx - side / 2.0,
                top: cy - side / 2.0,
                right: cx + side / 2.0,
                bottom: cy + side / 2.0,
            };
            t.DrawBitmap(
                icon,
                Some(&rect),
                0.8,
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                None,
            );
        }
    }
}

/// The × button's spot in a card's title row.
pub(super) fn close_rect(card: &D2D_RECT_F) -> D2D_RECT_F {
    let top = card.top + CARD_PAD + (TITLE_H - CLOSE_SIDE) / 2.0;
    D2D_RECT_F {
        left: card.right - CARD_PAD - CLOSE_SIDE + 3.0,
        top,
        right: card.right - CARD_PAD + 3.0,
        bottom: top + CLOSE_SIDE,
    }
}

pub(super) fn font(dwrite: &IDWriteFactory, size: f32) -> Result<IDWriteTextFormat> {
    unsafe {
        let font = dwrite.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!(""),
        )?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        Ok(font)
    }
}

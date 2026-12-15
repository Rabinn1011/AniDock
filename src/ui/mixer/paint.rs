//! Drawing the mixer in the manga-panel look (A.1, "B" of the canvas): the panel on screentone
//! with an ink edge and a hard shadow; the device in a paper narration box; the master and each
//! app in its own inked box; sliders filled with speed-line stripes; a ♪ burst on the apps
//! playing now. Then handing the pixels to Windows.

use super::*;
use crate::theme::Role;
use popup::wide;
use windows_numerics::Vector2;

// Icons from Windows' icon font.
const SPEAKERS: &str = "\u{E7F5}";
const SPEAKER: &str = "\u{E767}";
const MUTED: &str = "\u{E74F}";
const LEVELS: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];

/// The colours of one paint (the theme's, read once).
struct Ink {
    accent: u32,
    /// The stripes in a slider's fill.
    stripe: u32,
    bad: u32,
    /// The accent on the paper box.
    paper_accent: u32,
}

impl Popup {
    pub(super) fn paint(&mut self) -> Result<()> {
        // Made once per surface: the screentone brush, the shown apps' icons.
        if let Some(s) = &self.surface {
            if self.tone.is_none() {
                self.tone = make_tone(&s.target).ok();
            }
            for app in &self.snap.apps {
                if !self.icons.contains_key(&app.key)
                    && let Some(Some(px)) = self.pixels.get(&app.key)
                    && let Ok(bitmap) = crate::ui::ghost::upload(&s.target, px)
                {
                    self.icons.insert(app.key.clone(), bitmap);
                }
            }
        }
        let Some(s) = &self.surface else {
            return Ok(());
        };
        let (t, brush) = (&s.target, &s.brush);
        let accent = crate::theme::rgb_over(Role::Accent, true);
        let ink = Ink {
            accent,
            stripe: shade(accent, 0.82),
            bad: crate::theme::rgb_over(Role::Bad, true),
            paper_accent: crate::theme::rgb_over(Role::Accent, false),
        };
        let l = &self.layout;
        unsafe {
            t.BeginDraw();
            t.Clear(Some(&rgba(0x000000, 0.0)));

            // The panel: hard shadow, fill, screentone, a faint inner line, the ink edge.
            let panel = rect(0.0, 0.0, l.w, l.h);
            let shadow = rect(SHADOW, SHADOW, l.w + SHADOW, l.h + SHADOW);
            fill(t, brush, &shadow, 6.0, INK, 0.85);
            fill(t, brush, &panel, 6.0, PANEL, 1.0);
            if let Some(tone) = &self.tone {
                t.FillRoundedRectangle(&rounded(&inset(&panel, EDGE), 4.0), tone);
            }
            stroke(t, brush, &inset(&panel, EDGE + 0.75), 4.0, TEXT, 0.22, 1.5);
            stroke(t, brush, &inset(&panel, EDGE / 2.0), 6.0, INK, 1.0, EDGE);

            self.paint_caption(t, brush, &ink);
            self.paint_master(t, brush, &ink);
            for (i, app) in self.shown_apps().iter().enumerate() {
                if let Some(row) = l.rows.get(i) {
                    self.paint_app(t, brush, &ink, row, app, i)?;
                }
            }
            if let Some(r) = &l.empty {
                text(
                    t,
                    brush,
                    "No apps are playing sound",
                    &self.fonts.small,
                    &inset(r, INSET),
                    DIM,
                    1.0,
                );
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
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
            }
        }
        Ok(())
    }

    /// The narration box with the device's name, and the device list when it's down.
    fn paint_caption(&self, t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, ink: &Ink) {
        let l = &self.layout;
        let r = l.caption;
        let hot = self.hot == Some(Hit::Caption) || self.list_open;
        fill(t, brush, &r, 3.0, if hot { PAPER_HOT } else { PAPER }, 1.0);
        stroke(t, brush, &inset(&r, BOX_EDGE / 2.0), 3.0, INK, 1.0, BOX_EDGE);
        let icon = rect(r.left + INSET, r.top, r.left + INSET + 16.0, r.bottom);
        text(t, brush, SPEAKERS, &self.fonts.icon, &icon, PAPER_TEXT, 1.0);
        let name = rect(icon.right + 8.0, r.top, r.right - INSET - 12.0 - 8.0, r.bottom);
        text(t, brush, &self.device_name(), &self.fonts.caption, &name, PAPER_TEXT, 1.0);
        chevron(t, brush, r.right - INSET - 6.0, (r.top + r.bottom) / 2.0, self.list_open);

        let Some(bx) = l.list else {
            return;
        };
        fill(t, brush, &bx, 3.0, PAPER, 1.0);
        for (i, row) in l.devices.iter().enumerate() {
            let Some(device) = self.snap.devices.get(i) else {
                continue;
            };
            if self.hot == Some(Hit::Device(i)) {
                fill(t, brush, row, 0.0, ink.paper_accent, 0.16);
            }
            let chosen = self.snap.default == Some(i);
            if chosen {
                diamond(t, brush, row.left + INSET + 4.0, (row.top + row.bottom) / 2.0, ink.paper_accent);
            }
            let at = rect(row.left + INSET + 16.0, row.top, row.right - INSET, row.bottom);
            let font = if chosen {
                &self.fonts.caption
            } else {
                &self.fonts.small
            };
            text(t, brush, &device.name, font, &at, PAPER_TEXT, 1.0);
        }
        stroke(t, brush, &inset(&bx, BOX_EDGE / 2.0), 3.0, INK, 1.0, BOX_EDGE);
    }

    /// The master box: mute button, "VOLUME", the slider, the big percentage.
    fn paint_master(&self, t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, ink: &Ink) {
        let l = &self.layout;
        let r = l.master;
        fill(t, brush, &r, 4.0, ROW, 1.0);
        stroke(t, brush, &inset(&r, BOX_EDGE / 2.0), 4.0, INK, 1.0, BOX_EDGE);
        let (level, muted) = self.master.unwrap_or((0.0, true));
        let glyph = if muted {
            MUTED
        } else {
            match percent(level) {
                0 => LEVELS[0],
                1..=33 => LEVELS[1],
                34..=66 => LEVELS[2],
                _ => LEVELS[3],
            }
        };
        let hot = self.hot == Some(Hit::MasterMute);
        button(t, brush, &l.master_mute, hot);
        let colour = if muted { ink.bad } else { TEXT };
        text(t, brush, glyph, &self.fonts.big_icon, &l.master_mute, colour, 1.0);
        text(t, brush, "VOLUME", &self.fonts.label, &l.master_label, TEXT, 1.0);
        let shown = self.master.map(|(l, _)| l).unwrap_or(0.0);
        slider(t, brush, ink, &l.master_track, shown, muted, 1.0);
        let number = match self.master {
            Some((level, _)) => format!("{}%", percent(level)),
            None => "–".into(),
        };
        let tone = if muted { DIM } else { TEXT };
        text(t, brush, &number, &self.fonts.big_number, &l.master_number, tone, 1.0);
    }

    /// One app's box: icon, name, playing or paused, percentage, slider, mute button, and the
    /// ♪ burst on its corner while it plays.
    fn paint_app(
        &self,
        t: &ID2D1DCRenderTarget,
        brush: &ID2D1SolidColorBrush,
        ink: &Ink,
        row: &Row,
        app: &audio::App,
        i: usize,
    ) -> Result<()> {
        let muted = app.muted || self.master.is_some_and(|(_, m)| m);
        let fade = if muted { FADED } else { 1.0 };
        let r = row.rect;
        fill(t, brush, &r, 4.0, if muted { ROW_MUTED } else { ROW }, 1.0);
        stroke(t, brush, &inset(&r, BOX_EDGE / 2.0), 4.0, INK, 1.0, BOX_EDGE);

        // Icon in an ink frame (or the name's first letter on an accent tile).
        match self.icons.get(&app.key) {
            Some(icon) => unsafe {
                t.DrawBitmap(
                    icon,
                    Some(&row.icon),
                    fade,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                )
            },
            None => {
                fill(t, brush, &row.icon, 5.0, ink.accent, fade);
                let first: String = app.name.chars().take(1).collect();
                text(t, brush, &first.to_uppercase(), &self.fonts.note, &row.icon, PAPER_TEXT, fade);
            }
        }
        stroke(t, brush, &inset(&row.icon, -1.0), 5.0, INK, fade, 2.0);

        // Name, then "playing" / "paused" after it, the percentage at the right end.
        let tr = row.text;
        let number_w = 44.0;
        let name = wide(&app.name);
        let name_w = text_width(&self.fonts, &name, &self.fonts.name).unwrap_or(80.0);
        let name_room = (tr.right - tr.left - number_w - 56.0).max(40.0);
        let name_r = rect(tr.left, tr.top, tr.left + name_w.min(name_room) + 1.0, tr.bottom);
        text(t, brush, &app.name, &self.fonts.name, &name_r, TEXT, fade);
        let state = if app.playing { "playing" } else { "paused" };
        let state_r = rect(name_r.right + 6.0, tr.top, tr.right - number_w, tr.bottom);
        text(t, brush, state, &self.fonts.small, &state_r, DIM, fade);
        let number_r = rect(tr.right - number_w, tr.top, tr.right, tr.bottom);
        let number = format!("{}%", percent(app.level));
        text(t, brush, &number, &self.fonts.number, &number_r, TEXT, fade);

        slider(t, brush, ink, &row.track, app.level, muted, fade);

        let hot = self.hot == Some(Hit::AppMute(i));
        button(t, brush, &row.mute, hot);
        let (glyph, colour) = if app.muted {
            (MUTED, ink.bad)
        } else {
            (SPEAKER, TEXT)
        };
        text(t, brush, glyph, &self.fonts.icon, &row.mute, colour, 1.0);

        if app.playing {
            burst(t, brush, r.left + 3.0, r.top + 2.0, 11.0, ink.accent)?;
            let note = rect(r.left - 8.0, r.top - 9.0, r.left + 14.0, r.top + 13.0);
            text(t, brush, "♪", &self.fonts.note, &note, PAPER_TEXT, 1.0);
        }
        Ok(())
    }
}

/// The width `text` takes in `font` (logical px).
pub(super) fn text_width(fonts: &Fonts, text: &[u16], font: &IDWriteTextFormat) -> Result<f32> {
    unsafe {
        let layout = fonts.dwrite.CreateTextLayout(text, font, 1000.0, 100.0)?;
        let mut m = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut m)?;
        Ok(m.widthIncludingTrailingWhitespace)
    }
}

fn rounded(r: &D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: *r,
        radiusX: radius,
        radiusY: radius,
    }
}

fn inset(r: &D2D_RECT_F, by: f32) -> D2D_RECT_F {
    rect(r.left + by, r.top + by, r.right - by, r.bottom - by)
}

/// `rgb` darkened (`k` < 1) towards black.
fn shade(rgb: u32, k: f32) -> u32 {
    let ch = |shift: u32| ((((rgb >> shift) & 0xFF) as f32 * k).round() as u32).min(255) << shift;
    ch(16) | ch(8) | ch(0)
}

fn fill(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: &D2D_RECT_F,
    radius: f32,
    colour: u32,
    alpha: f32,
) {
    unsafe {
        brush.SetColor(&rgba(colour, alpha));
        if radius > 0.0 {
            t.FillRoundedRectangle(&rounded(r, radius), brush);
        } else {
            t.FillRectangle(r, brush);
        }
    }
}

fn stroke(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    r: &D2D_RECT_F,
    radius: f32,
    colour: u32,
    alpha: f32,
    width: f32,
) {
    unsafe {
        brush.SetColor(&rgba(colour, alpha));
        t.DrawRoundedRectangle(&rounded(r, radius), brush, width, None);
    }
}

fn text(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    s: &str,
    font: &IDWriteTextFormat,
    r: &D2D_RECT_F,
    colour: u32,
    alpha: f32,
) {
    unsafe {
        brush.SetColor(&rgba(colour, alpha));
        t.DrawText(
            &wide(s),
            font,
            r,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

/// A square inked button (mute), lighter under the mouse.
fn button(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, r: &D2D_RECT_F, hot: bool) {
    fill(t, brush, r, 4.0, if hot { BUTTON_HOT } else { BUTTON }, 1.0);
    stroke(t, brush, &inset(r, BOX_EDGE / 2.0), 4.0, INK, 1.0, BOX_EDGE);
}

/// A slider: a dark inked track, filled up to `level` with accent speed-line stripes (grey
/// when muted), and a paper thumb with an ink edge.
fn slider(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    ink: &Ink,
    track: &D2D_RECT_F,
    level: f32,
    muted: bool,
    fade: f32,
) {
    unsafe {
        fill(t, brush, track, 3.0, TRACK, fade);
        let x = track.left + (track.right - track.left) * level.clamp(0.0, 1.0);
        let (base, lines) = if muted {
            (0x5A5670, 0x4A4660)
        } else {
            (ink.accent, ink.stripe)
        };
        if x > track.left + 0.5 {
            let part = rect(track.left, track.top, x, track.bottom);
            t.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            fill(t, brush, track, 3.0, base, fade);
            // Speed lines: diagonal stripes, 10 px apart, each 5 px wide.
            brush.SetColor(&rgba(lines, fade));
            let h = track.bottom - track.top;
            let mut sx = track.left - h;
            while sx < x + h {
                t.DrawLine(
                    Vector2 {
                        X: sx,
                        Y: track.bottom,
                    },
                    Vector2 {
                        X: sx + h,
                        Y: track.top,
                    },
                    brush,
                    3.5,
                    None,
                );
                sx += 10.0;
            }
            t.PopAxisAlignedClip();
        }
        stroke(t, brush, &inset(track, 1.0), 3.0, INK, 1.0, 2.0);
        let mid = (track.top + track.bottom) / 2.0;
        let thumb = rect(x - 6.0, mid - 11.0, x + 6.0, mid + 11.0);
        fill(t, brush, &thumb, 3.0, TEXT, 1.0);
        stroke(t, brush, &inset(&thumb, BOX_EDGE / 2.0), 3.0, INK, 1.0, BOX_EDGE);
    }
}

/// The ˅ (or ˄ while the list is down) at the narration box's right end.
fn chevron(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, cx: f32, cy: f32, up: bool) {
    unsafe {
        brush.SetColor(&rgba(PAPER_TEXT, 1.0));
        let d = if up { -2.5 } else { 2.5 };
        let tip = Vector2 { X: cx, Y: cy + d };
        for side in [-4.5, 4.5] {
            t.DrawLine(Vector2 { X: cx + side, Y: cy - d }, tip, brush, 2.4, None);
        }
    }
}

/// The diamond that marks the device in use.
fn diamond(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, cx: f32, cy: f32, colour: u32) {
    unsafe {
        brush.SetColor(&rgba(colour, 1.0));
        let r = 4.0;
        let _ = star(t, brush, &[(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)]);
    }
}

/// The ♪ burst: a spiky 12-point star around (`cx`, `cy`).
fn burst(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    cx: f32,
    cy: f32,
    radius: f32,
    colour: u32,
) -> Result<()> {
    // Uneven spikes look hand-drawn; inner points at 45 % of the radius.
    let mut points = Vec::with_capacity(12);
    let lengths = [1.0, 0.9, 1.05, 0.85, 1.0, 0.95];
    for k in 0..12 {
        let angle = k as f32 * std::f32::consts::PI / 6.0 - std::f32::consts::FRAC_PI_2;
        let len = if k % 2 == 0 {
            radius * lengths[k / 2]
        } else {
            radius * 0.45
        };
        points.push((cx + len * angle.cos(), cy + len * angle.sin()));
    }
    unsafe {
        brush.SetColor(&rgba(colour, 1.0));
        star(t, brush, &points)?;
        brush.SetColor(&rgba(INK, 1.0));
        Ok(())
    }
}

/// Fill a closed polygon.
fn star(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, points: &[(f32, f32)]) -> Result<()> {
    unsafe {
        let factory = t.GetFactory()?;
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        let v: Vec<Vector2> = points.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
        sink.BeginFigure(v[0], D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLines(&v[1..]);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        t.FillGeometry(&geometry, brush, None);
        Ok(())
    }
}

/// The screentone: one faint dot in a 7 px cell, repeated as a brush.
fn make_tone(t: &ID2D1DCRenderTarget) -> Result<ID2D1BitmapBrush> {
    const CELL: f32 = 7.0;
    unsafe {
        let cell = t.CreateCompatibleRenderTarget(
            Some(&D2D_SIZE_F {
                width: CELL,
                height: CELL,
            }),
            None,
            None,
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        cell.BeginDraw();
        cell.Clear(Some(&rgba(0x000000, 0.0)));
        let dot = cell.CreateSolidColorBrush(&rgba(TEXT, 0.10), None)?;
        cell.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 {
                    X: CELL / 2.0,
                    Y: CELL / 2.0,
                },
                radiusX: 1.1,
                radiusY: 1.1,
            },
            &dot,
        );
        cell.EndDraw(None, None)?;
        let bitmap = cell.GetBitmap()?;
        let props = D2D1_BITMAP_BRUSH_PROPERTIES {
            extendModeX: D2D1_EXTEND_MODE_WRAP,
            extendModeY: D2D1_EXTEND_MODE_WRAP,
            interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
        };
        t.CreateBitmapBrush(&bitmap, Some(&props), None)
    }
}

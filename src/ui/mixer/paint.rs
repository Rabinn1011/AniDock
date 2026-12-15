//! Drawing the mixer: "A · Mixer list" with B's speed-line sliders (user, 2026-12-15). A dark
//! panel with the theme's ink edge and a faint accent rim; the device in a soft row; the master
//! row; a line; then one row per app (icon, name, a green dot while playing, the percentage, a
//! striped slider, a mute button). Then handing the pixels to Windows.

use super::*;
use crate::theme::Role;
use popup::wide;
use windows_numerics::Vector2;

// Icons from Windows' icon font.
const SPEAKERS: &str = "\u{E7F5}";
const SPEAKER: &str = "\u{E767}";
const MUTED: &str = "\u{E74F}";
const LEVELS: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];

/// The panel's corner radius, its ink edge, and the inner rows' and buttons' corners.
const RADIUS: f32 = 10.0;
const EDGE: f32 = 2.5;
const SOFT_RADIUS: f32 = 8.0;
const BUTTON_RADIUS: f32 = 6.0;
/// The slider's thumb: a round knob with an ink edge.
const THUMB_R: f32 = 8.0;

/// The colours of one paint (the theme's, read once).
struct Ink {
    accent: u32,
    /// The speed-line stripes in a slider's fill.
    stripe: u32,
    good: u32,
    bad: u32,
}

impl Popup {
    pub(super) fn paint(&mut self) -> Result<()> {
        // Made once per surface: the shown apps' icons.
        if let Some(s) = &self.surface {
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
            stripe: shade(accent, 0.8),
            good: crate::theme::rgb_over(Role::Good, true),
            bad: crate::theme::rgb_over(Role::Bad, true),
        };
        let l = &self.layout;
        unsafe {
            t.BeginDraw();
            t.Clear(Some(&rgba(0x000000, 0.0)));

            // The panel: a faint accent rim, the fill, the ink edge inside it.
            let panel = rect(0.0, 0.0, l.w, l.h);
            fill(t, brush, &panel, RADIUS, PANEL, 1.0);
            stroke(t, brush, &inset(&panel, 0.5), RADIUS, ink.accent, 0.28, 1.0);
            stroke(t, brush, &inset(&panel, 1.0 + EDGE / 2.0), RADIUS - 1.0, INK, 1.0, EDGE);

            self.paint_devices(t, brush, &ink);
            self.paint_master(t, brush, &ink);
            fill(
                t,
                brush,
                &rect(PAD, l.divider, l.w - PAD, l.divider + 1.0),
                0.0,
                LINE,
                1.0,
            );
            text(t, brush, "APPS", &self.fonts.small, &l.heading, DIM, 1.0);
            for (i, app) in self.shown_apps().iter().enumerate() {
                if let Some(row) = l.rows.get(i) {
                    self.paint_app(t, brush, &ink, row, app, i);
                }
            }
            if let Some(r) = &l.empty {
                text(
                    t,
                    brush,
                    "No apps are playing sound",
                    &self.fonts.label,
                    r,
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

    /// The device row (the default output's name), and the device list when it's down.
    fn paint_devices(&self, t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, ink: &Ink) {
        let l = &self.layout;
        let r = l.caption;
        let hot = self.hot == Some(Hit::Caption) || self.list_open;
        fill(t, brush, &r, SOFT_RADIUS, if hot { SURFACE_HOT } else { SURFACE }, 1.0);
        let icon = rect(r.left + INSET, r.top, r.left + INSET + 18.0, r.bottom);
        text(t, brush, SPEAKERS, &self.fonts.icon, &icon, ink.accent, 1.0);
        let name = rect(icon.right + 8.0, r.top, r.right - INSET - 20.0, r.bottom);
        text(t, brush, &self.device_name(), &self.fonts.caption, &name, TEXT, 1.0);
        let mid = (r.top + r.bottom) / 2.0;
        chevron(t, brush, r.right - INSET - 6.0, mid, self.list_open);

        for (i, row) in l.devices.iter().enumerate() {
            let Some(device) = self.snap.devices.get(i) else {
                continue;
            };
            if self.hot == Some(Hit::Device(i)) {
                fill(t, brush, row, BUTTON_RADIUS, SURFACE_HOT, 1.0);
            }
            let chosen = self.snap.default == Some(i);
            let mid = (row.top + row.bottom) / 2.0;
            if chosen {
                dot(t, brush, row.left + INSET + 4.0, mid, 4.0, ink.accent);
            }
            let at = rect(row.left + INSET + 18.0, row.top, row.right - INSET, row.bottom);
            let (font, colour) = if chosen {
                (&self.fonts.caption, TEXT)
            } else {
                (&self.fonts.label, SOFT)
            };
            text(t, brush, &device.name, font, &at, colour, 1.0);
        }
    }

    /// The master row: mute button, "Volume", the slider, the percentage.
    fn paint_master(&self, t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, ink: &Ink) {
        let l = &self.layout;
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
        button(t, brush, &l.master_mute, self.hot == Some(Hit::MasterMute));
        let colour = if muted { ink.bad } else { TEXT };
        text(t, brush, glyph, &self.fonts.big_icon, &l.master_mute, colour, 1.0);
        text(t, brush, "Volume", &self.fonts.label, &l.master_label, SOFT, 1.0);
        let shown = self.master.map(|(l, _)| l).unwrap_or(0.0);
        slider(t, brush, ink, &l.master_track, shown, muted, 1.0);
        let number = match self.master {
            Some((level, _)) => format!("{}%", percent(level)),
            None => "–".into(),
        };
        let tone = if muted { DIM } else { TEXT };
        text(t, brush, &number, &self.fonts.big_number, &l.master_number, tone, 1.0);
    }

    /// One app's row: icon, name, a green dot while playing (else "paused"), the percentage,
    /// the slider, the mute button. Muted: drawn faded, the button's speaker crossed out in red.
    fn paint_app(
        &self,
        t: &ID2D1DCRenderTarget,
        brush: &ID2D1SolidColorBrush,
        ink: &Ink,
        row: &Row,
        app: &audio::App,
        i: usize,
    ) {
        let muted = app.muted || self.master.is_some_and(|(_, m)| m);
        let fade = if muted { FADED } else { 1.0 };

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
                // No icon: the name's first letter on an accent tile.
                fill(t, brush, &row.icon, BUTTON_RADIUS, ink.accent, fade);
                let first: String = app.name.chars().take(1).collect();
                text(t, brush, &first.to_uppercase(), &self.fonts.letter, &row.icon, PANEL, fade);
            }
        }

        // Name, then the dot or "paused", and the percentage at the right end.
        let tr = row.text;
        let number_w = 36.0;
        let name_w = text_width(&self.fonts, &wide(&app.name), &self.fonts.name).unwrap_or(80.0);
        let room = (tr.right - tr.left - number_w - 46.0).max(30.0);
        let name_r = rect(tr.left, tr.top, tr.left + name_w.min(room) + 1.0, tr.bottom);
        text(t, brush, &app.name, &self.fonts.name, &name_r, TEXT, fade);
        if app.playing {
            let mid = (tr.top + tr.bottom) / 2.0 + 1.0;
            dot(t, brush, name_r.right + 7.0, mid, 3.0, ink.good);
        } else {
            let state_r = rect(name_r.right + 6.0, tr.top, tr.right - number_w, tr.bottom);
            text(t, brush, "paused", &self.fonts.small, &state_r, DIM, fade);
        }
        let number_r = rect(tr.right - number_w, tr.top, tr.right, tr.bottom);
        let number = format!("{}%", percent(app.level));
        text(t, brush, &number, &self.fonts.number, &number_r, SOFT, fade);

        slider(t, brush, ink, &row.track, app.level, muted, fade);

        button(t, brush, &row.mute, self.hot == Some(Hit::AppMute(i)));
        let (glyph, colour) = if app.muted {
            (MUTED, ink.bad)
        } else {
            (SPEAKER, SOFT)
        };
        text(t, brush, glyph, &self.fonts.icon, &row.mute, colour, 1.0);
    }
}

/// The width `text` takes in `font` (logical px).
fn text_width(fonts: &Fonts, text: &[u16], font: &IDWriteTextFormat) -> Result<f32> {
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

fn dot(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, cx: f32, cy: f32, r: f32, colour: u32) {
    unsafe {
        brush.SetColor(&rgba(colour, 1.0));
        t.FillEllipse(
            &D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: r,
                radiusY: r,
            },
            brush,
        );
    }
}

/// A mute button: just its icon, on a soft square while the mouse is over it.
fn button(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, r: &D2D_RECT_F, hot: bool) {
    if hot {
        fill(t, brush, r, BUTTON_RADIUS, BUTTON_HOT, 1.0);
    }
}

/// A slider: a dark track filled up to `level` with accent speed-line stripes (grey when
/// muted), and a round paper knob with an ink edge.
fn slider(
    t: &ID2D1DCRenderTarget,
    brush: &ID2D1SolidColorBrush,
    ink: &Ink,
    track: &D2D_RECT_F,
    level: f32,
    muted: bool,
    fade: f32,
) {
    let radius = (track.bottom - track.top) / 2.0;
    fill(t, brush, track, radius, TRACK, 1.0);
    let x = track.left + (track.right - track.left) * level.clamp(0.0, 1.0);
    let (base, lines) = if muted {
        (0x5A5670, 0x4A4660)
    } else {
        (ink.accent, ink.stripe)
    };
    if x > track.left + 0.5 {
        unsafe {
            t.PushAxisAlignedClip(
                &rect(track.left, track.top, x, track.bottom),
                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
        }
        fill(t, brush, track, radius, base, fade);
        // Speed lines: diagonal stripes, 8 px apart.
        let h = track.bottom - track.top;
        let mut sx = track.left - h;
        unsafe {
            brush.SetColor(&rgba(lines, fade));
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
                    3.0,
                    None,
                );
                sx += 8.0;
            }
            t.PopAxisAlignedClip();
        }
    }
    let mid = (track.top + track.bottom) / 2.0;
    dot(t, brush, x, mid, THUMB_R, INK);
    dot(t, brush, x, mid, THUMB_R - 2.5, TEXT);
}

/// The ˅ (or ˄ while the list is down) at the device row's right end.
fn chevron(t: &ID2D1DCRenderTarget, brush: &ID2D1SolidColorBrush, cx: f32, cy: f32, up: bool) {
    unsafe {
        brush.SetColor(&rgba(SOFT, 1.0));
        let d = if up { -2.5 } else { 2.5 };
        let tip = Vector2 { X: cx, Y: cy + d };
        for side in [-4.5, 4.5] {
            t.DrawLine(
                Vector2 {
                    X: cx + side,
                    Y: cy - d,
                },
                tip,
                brush,
                2.0,
                None,
            );
        }
    }
}

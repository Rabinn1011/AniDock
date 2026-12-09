//! Drawing the status island: clock, Wi-Fi / Ethernet, speaker, battery, tray chevron.

use super::battery::Power;
use super::*;

impl Status {
    pub fn paint(&self, dc: &ID2D1DeviceContext) -> Result<()> {
        if self.lines.is_empty() {
            return Ok(());
        }
        let r = self.rect();
        let on_top = self.on_top();
        unsafe {
            let brush = dc.CreateSolidColorBrush(&ink(Role::Ink, 1.0), None)?;
            // Same surface as the dock's bar (render/surface.rs). In the top bar, the bar's
            // strip is already behind it.
            if !on_top {
                crate::render::surface::paint(dc, &brush, r);
            }

            // Hover-trail dust: on the island, behind the highlights and icons (as on the dock).
            self.puffs.paint_gpu(dc, &brush);

            // Hover highlights, one per part, inset from the island's edge (in the top bar:
            // from its top and its bottom line).
            let (tray_end, split) = (self.tray_end(), self.split());
            let clock = match self.clock_rect() {
                Some(c) => (c.left, c.right), // centred in the top bar (8.0b)
                None => (split, r.right - 5.0),
            };
            let parts = [(r.left + 5.0, tray_end), (tray_end, split), clock];
            let (inset_top, inset_bottom) = if on_top { (3.0, 4.0) } else { (6.0, 6.0) };
            let radius = if on_top {
                ((r.bottom - r.top - 7.0) / 2.0)
                    .min(theme::bar_radius())
                    .min(8.0)
            } else {
                theme::bar_radius() - 5.0
            }
            .max(0.0);
            for ((left, right), tween) in parts.into_iter().zip(&self.hover) {
                let hover = tween.value();
                if hover > 0.0 {
                    brush.SetColor(&ink(Role::Ink, 0.09 * hover));
                    let highlight = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left,
                            top: r.top + inset_top,
                            right,
                            bottom: r.bottom - inset_bottom,
                        },
                        radiusX: radius,
                        radiusY: radius,
                    };
                    dc.FillRoundedRectangle(&highlight, &brush);
                }
            }

            // Everything else — `^`, Wi-Fi, speaker, battery, clock — from the cache (6.0a):
            // redrawn only when the time, the quick state or the size changed, not on every
            // hover frame.
            let key = (
                self.time.clone(),
                self.date.clone(),
                self.quick,
                (r.right - r.left),
                self.height(),
            );
            // The centred clock (8.0b) isn't in that picture: drawn on its own, at its place.
            self.paint_centred_clock(dc, &brush)?;
            let mut content = self.content.borrow_mut();
            if self.squash.iter().all(|s| s.amount() == 0.0) {
                content.draw(dc, r, key, |dc, r| self.paint_content(dc, &brush, r))?;
                return Ok(());
            }
            // A part is squashed (6.4): the picture three times, each clipped to its part and
            // squashed (or not) about the middle of that part's icons' bottom edge.
            let floor = r.top + self.height() / 2.0 + ICON / 2.0;
            let spans = [(r.left, tray_end), (tray_end, split), (split, r.right)];
            let middles = [
                r.left + PAD + CHEVRON_W / 2.0,
                (tray_end + split) / 2.0,
                (split + r.right - PAD) / 2.0,
            ];
            for ((left, right), (cx, squash)) in
                spans.into_iter().zip(middles.iter().zip(&self.squash))
            {
                let clip = D2D_RECT_F {
                    left,
                    top: r.top,
                    right,
                    bottom: r.bottom,
                };
                // The clip is set before the squash: it stays the part's own, unsquashed.
                dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED);
                let (sx, sy) = squash.scale();
                dc.SetTransform(&crate::render::scale_about(sx, sy, *cx, floor));
                let drawn = content.draw(dc, r, key.clone(), |dc, r| {
                    self.paint_content(dc, &brush, r)
                });
                dc.SetTransform(&windows_numerics::Matrix3x2::identity());
                dc.PopAxisAlignedClip();
                drawn?;
            }
        }
        Ok(())
    }

    /// The clock alone in the middle of the top bar (8.0b), squashed while pressed like the
    /// other parts. Nothing to do when it's in the group at the right.
    fn paint_centred_clock(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let Some(c) = self.clock_rect() else {
            return Ok(());
        };
        let mid = c.top + self.height() / 2.0;
        let squash = &self.squash[Part::Clock as usize];
        unsafe {
            if squash.amount() != 0.0 {
                let (sx, sy) = squash.scale();
                let cx = (c.left + c.right) / 2.0;
                dc.SetTransform(&crate::render::scale_about(sx, sy, cx, mid + ICON / 2.0));
            }
            self.draw_clock_line(dc, brush, c.left + PAD, mid);
            dc.SetTransform(&windows_numerics::Matrix3x2::identity());
        }
        Ok(())
    }

    /// The top bar's one-line clock from `x` (its left edge), centred on `mid`: the date a little
    /// dimmer, then the time.
    fn draw_clock_line(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        mut x: f32,
        mid: f32,
    ) {
        for (i, (layout, width)) in self.lines.iter().enumerate() {
            let dimmer = i == 0 && self.lines.len() > 1;
            unsafe {
                brush.SetColor(&ink(INK.0, if dimmer { 0.62 } else { INK.1 }));
                let origin = Vector2 {
                    X: x,
                    Y: mid - LINE / 2.0,
                };
                dc.DrawTextLayout(origin, layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
            x += width + DATE_GAP;
        }
    }

    /// The island's chevron, quick icons and clock, laid out in `r` (the island's rect, or
    /// the same size moved into the cache's bitmap).
    fn paint_content(
        &self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        r: D2D_RECT_F,
    ) -> Result<()> {
        let mid = r.top + self.height() / 2.0;
        unsafe {
            // The tray's `^`.
            brush.SetColor(&ink(INK.0, INK.1));
            let cx = r.left + PAD + CHEVRON_W / 2.0;
            dc.DrawLine(
                point(cx - 4.5, mid + 2.5),
                point(cx, mid - 2.5),
                brush,
                1.5,
                None,
            );
            dc.DrawLine(
                point(cx, mid - 2.5),
                point(cx + 4.5, mid + 2.5),
                brush,
                1.5,
                None,
            );

            // Quick group, left to right: the privacy icons in use first (green, like Windows'),
            // then the network.
            let factory = dc.GetFactory()?;
            let mut x = r.left + PAD + CHEVRON_W + ICON_GAP;
            let in_use = privacy::Sensor::ALL.into_iter().zip(self.quick.privacy);
            for (sensor, _) in in_use.filter(|&(_, on)| on) {
                draw_privacy(dc, &factory, brush, sensor, x + ICON / 2.0, mid)?;
                x += ICON + ICON_GAP;
            }
            draw_net(dc, &factory, brush, self.quick.net, x + ICON / 2.0, mid)?;
            x += ICON;
            if let Some((level, muted)) = self.quick.volume {
                x += ICON_GAP;
                draw_speaker(dc, &factory, brush, level, muted, x + ICON / 2.0, mid)?;
                x += ICON;
            }
            if let Some(battery) = self.quick.battery {
                x += ICON_GAP;
                draw_battery(dc, &factory, brush, battery, x, mid)?;
                x += BATTERY_W;
                if let Some((layout, _)) = &self.battery_text {
                    // The percentage turns amber / red with the battery when it's low.
                    let (c, a) = match battery_colour(battery) {
                        RED => RED,
                        AMBER => AMBER,
                        _ => INK,
                    };
                    brush.SetColor(&ink(c, a));
                    let origin = Vector2 {
                        X: x + TEXT_GAP,
                        Y: mid - LINE / 2.0,
                    };
                    dc.DrawTextLayout(origin, layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                }
            }

            if let Form::Bar { centre, .. } = self.form {
                // Top bar (8.0a): one line at the right end (unless it's centred, 8.0b: then
                // `paint_centred_clock` draws it).
                if !centre {
                    self.draw_clock_line(dc, brush, r.right - PAD - self.clock_w, mid);
                }
                return Ok(());
            }
            // Clock: two lines, right-aligned like Windows 11's, centred vertically.
            brush.SetColor(&ink(INK.0, INK.1));
            let top = r.top + (BAR_HEIGHT - LINE * self.lines.len() as f32) / 2.0;
            for (i, (layout, width)) in self.lines.iter().enumerate() {
                let origin = Vector2 {
                    X: r.right - PAD - width,
                    Y: top + i as f32 * LINE,
                };
                dc.DrawTextLayout(origin, layout, brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            }
        }
        Ok(())
    }
}

pub(super) fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// An open arc around `center`, between two angles (degrees; 0 = right, −90 = up): the
/// speaker's sound waves, the Wi-Fi arcs. Stroked.
pub(super) fn arc(
    factory: &ID2D1Factory,
    center: Vector2,
    r: f32,
    from: f32,
    to: f32,
) -> Result<ID2D1PathGeometry> {
    let at = |deg: f32| {
        let (sin, cos) = deg.to_radians().sin_cos();
        point(center.X + r * cos, center.Y + r * sin)
    };
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(at(from), D2D1_FIGURE_BEGIN_HOLLOW);
        sink.AddArc(&D2D1_ARC_SEGMENT {
            point: at(to),
            size: D2D_SIZE_F {
                width: r,
                height: r,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        });
        sink.EndFigure(D2D1_FIGURE_END_OPEN);
        sink.Close()?;
        Ok(geometry)
    }
}

/// A privacy indicator (sensor in use), in green: a microphone or a video camera.
/// Our own simple shapes, about 16 px.
pub(super) fn draw_privacy(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    sensor: privacy::Sensor,
    cx: f32,
    cy: f32,
) -> Result<()> {
    const STROKE: f32 = 1.5;
    unsafe {
        brush.SetColor(&ink(GREEN.0, GREEN.1));
        match sensor {
            privacy::Sensor::Mic => {
                // A capsule, a cradle under it, a stem and a foot.
                let capsule = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 3.0,
                        top: cy - 7.0,
                        right: cx + 3.0,
                        bottom: cy + 2.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                dc.FillRoundedRectangle(&capsule, brush);
                let cradle = arc(factory, point(cx, cy - 1.0), 5.5, 0.0, 180.0)?;
                dc.DrawGeometry(&cradle, brush, STROKE, None);
                dc.DrawLine(
                    point(cx, cy + 4.5),
                    point(cx, cy + 7.0),
                    brush,
                    STROKE,
                    None,
                );
                dc.DrawLine(
                    point(cx - 3.0, cy + 7.0),
                    point(cx + 3.0, cy + 7.0),
                    brush,
                    STROKE,
                    None,
                );
            }
            privacy::Sensor::Camera => {
                // A video camera: a body and a lens cone to its right.
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 7.5,
                        top: cy - 4.5,
                        right: cx + 3.0,
                        bottom: cy + 4.5,
                    },
                    radiusX: 2.0,
                    radiusY: 2.0,
                };
                dc.FillRoundedRectangle(&body, brush);
                let cone = factory.CreatePathGeometry()?;
                let sink = cone.Open()?;
                sink.BeginFigure(point(cx + 3.0, cy - 1.0), D2D1_FIGURE_BEGIN_FILLED);
                for p in [
                    (cx + 7.5, cy - 4.0),
                    (cx + 7.5, cy + 4.0),
                    (cx + 3.0, cy + 1.0),
                ] {
                    sink.AddLine(point(p.0, p.1));
                }
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                sink.Close()?;
                dc.FillGeometry(&cone, brush, None);
            }
        }
    }
    Ok(())
}

/// A small "×" centred on (x, y), for "not connected" / "muted".
pub(super) fn cross(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    x: f32,
    y: f32,
    size: f32,
) {
    unsafe {
        dc.DrawLine(
            point(x - size, y - size),
            point(x + size, y + size),
            brush,
            1.4,
            None,
        );
        dc.DrawLine(
            point(x - size, y + size),
            point(x + size, y - size),
            brush,
            1.4,
            None,
        );
    }
}

/// Wi-Fi: a dot and two arcs, lit with the signal; Ethernet: a small screen with a cable;
/// nothing: an unlit dot and arcs with a cross.
pub(super) fn draw_net(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    net: Net,
    cx: f32,
    cy: f32,
) -> Result<()> {
    unsafe {
        if net == Net::Ethernet {
            brush.SetColor(&ink(INK.0, INK.1));
            let screen = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: cx - 7.0,
                    top: cy - 6.0,
                    right: cx + 7.0,
                    bottom: cy + 3.0,
                },
                radiusX: 1.5,
                radiusY: 1.5,
            };
            dc.DrawRoundedRectangle(&screen, brush, 1.4, None);
            dc.DrawLine(point(cx, cy + 3.0), point(cx, cy + 6.5), brush, 1.4, None);
            dc.DrawLine(
                point(cx - 3.5, cy + 6.5),
                point(cx + 3.5, cy + 6.5),
                brush,
                1.4,
                None,
            );
            return Ok(());
        }
        // A dot with two arcs over it (user, with the true battery state: lighter than the
        // filled fan it replaced). Lit with Windows' 4 signal bars: 1 = the dot, 2 = the
        // inner arc too, 3–4 = everything. Kept low and wide (user: the first try, arcs of
        // 5 / 9 px over 90°, looked tall): 4.2 / 7.6 px over 120°, thinner lines.
        let apex = point(cx, cy + 3.6);
        let bars = match net {
            Net::Wifi(bars) => bars.clamp(1, 4),
            _ => 0,
        };
        let tone = |lit: bool| if lit { INK } else { DIM };
        let (c, a) = tone(bars >= 1);
        brush.SetColor(&ink(c, a));
        let dot = D2D1_ELLIPSE {
            point: apex,
            radiusX: 1.3,
            radiusY: 1.3,
        };
        dc.FillEllipse(&dot, brush);
        for (r, needs) in [(4.2, 2), (7.6, 3)] {
            let (c, a) = tone(bars >= needs);
            brush.SetColor(&ink(c, a));
            dc.DrawGeometry(&arc(factory, apex, r, -150.0, -30.0)?, brush, 1.25, None);
        }
        if bars == 0 {
            // Not connected: the cross in red, so it stands out from a working network.
            brush.SetColor(&ink(RED.0, RED.1));
            cross(dc, brush, cx + 5.0, cy + 3.5, 2.5);
        }
    }
    Ok(())
}

/// Speaker with 0–3 sound waves by volume, or a cross when muted / at zero.
pub(super) fn draw_speaker(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    level: f32,
    muted: bool,
    cx: f32,
    cy: f32,
) -> Result<()> {
    unsafe {
        brush.SetColor(&ink(INK.0, INK.1));
        let left = cx - 7.0;
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(point(left, cy - 2.5), D2D1_FIGURE_BEGIN_FILLED);
        for p in [
            (left + 3.0, cy - 2.5),
            (left + 7.0, cy - 6.0),
            (left + 7.0, cy + 6.0),
            (left + 3.0, cy + 2.5),
            (left, cy + 2.5),
        ] {
            sink.AddLine(point(p.0, p.1));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        dc.FillGeometry(&geometry, brush, None);

        if muted || level <= 0.0 {
            cross(dc, brush, cx + 4.0, cy, 2.5);
            return Ok(());
        }
        let waves = (level * 3.0).ceil().clamp(1.0, 3.0) as usize;
        let center = point(left + 7.0, cy);
        for (i, r) in [3.0, 5.5, 8.0].into_iter().enumerate() {
            let lit = i < waves;
            let (c, a) = if lit { INK } else { DIM };
            brush.SetColor(&ink(c, a));
            dc.DrawGeometry(&arc(factory, center, r, -50.0, 50.0)?, brush, 1.4, None);
        }
    }
    Ok(())
}

/// The battery's fill colour: red while plugged in but draining (the charger isn't getting
/// through — wins over everything), green while plugged in, red at 10 % or less (on battery),
/// amber while energy saver is on (user, 5.4: as Windows shows it — it wins over "plugged in"
/// too) or at 20 % or less, white otherwise.
pub(super) fn battery_colour(battery: quick::Battery) -> Tone {
    let plugged = battery.power != Power::OnBattery;
    match battery.percent {
        _ if battery.power == Power::Draining => RED,
        _ if plugged && !battery.saver => GREEN,
        0..=10 if !plugged => RED,
        _ if battery.saver => AMBER,
        0..=20 => AMBER,
        _ => INK,
    }
}

/// Battery outline with a fill for the charge (coloured by `battery_colour`) and a sign for
/// where the power comes from: a bolt while charging, a plug while plugged in and holding, a
/// "!" while plugged in but draining, none on battery. `left` = its left edge.
pub(super) fn draw_battery(
    dc: &ID2D1DeviceContext,
    factory: &ID2D1Factory,
    brush: &ID2D1SolidColorBrush,
    battery: quick::Battery,
    left: f32,
    cy: f32,
) -> Result<()> {
    let body_w = BATTERY_W - 2.5;
    unsafe {
        brush.SetColor(&ink(INK.0, INK.1));
        let body = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top: cy - 4.5,
                right: left + body_w,
                bottom: cy + 4.5,
            },
            radiusX: 2.0,
            radiusY: 2.0,
        };
        dc.DrawRoundedRectangle(&body, brush, 1.2, None);
        let nub = D2D_RECT_F {
            left: left + body_w + 0.8,
            top: cy - 2.0,
            right: left + BATTERY_W,
            bottom: cy + 2.0,
        };
        dc.FillRectangle(&nub, brush);

        let (c, a) = battery_colour(battery);
        brush.SetColor(&ink(c, a));
        let inner = body_w - 4.0;
        let fill = D2D_RECT_F {
            left: left + 2.0,
            top: cy - 2.5,
            right: left + 2.0 + inner * (battery.percent as f32 / 100.0).max(0.06),
            bottom: cy + 2.5,
        };
        dc.FillRectangle(&fill, brush);

        // The signs are in the bar's colour with a light edge: readable over fill and empty.
        let bx = left + body_w / 2.0;
        let bar = ink(Role::Bar, 1.0);
        let edge = ink(INK.0, INK.1);
        match battery.power {
            Power::Charging => {
                let bolt = polygon(
                    factory,
                    &[
                        (bx + 1.2, cy - 6.0),
                        (bx - 3.0, cy + 0.8),
                        (bx - 0.3, cy + 0.8),
                        (bx - 1.2, cy + 6.0),
                        (bx + 3.0, cy - 0.8),
                        (bx + 0.3, cy - 0.8),
                    ],
                )?;
                brush.SetColor(&bar);
                dc.FillGeometry(&bolt, brush, None);
                brush.SetColor(&edge);
                dc.DrawGeometry(&bolt, brush, 0.9, None);
            }
            Power::Holding => {
                // A plug: two prongs up, a rounded body, the cord down.
                let lines = [
                    (bx - 1.15, cy - 2.6, bx - 1.15, cy - 5.4),
                    (bx + 1.15, cy - 2.6, bx + 1.15, cy - 5.4),
                    (bx, cy + 2.6, bx, cy + 5.8),
                ];
                for (colour, width) in [(bar, 2.4), (edge, 1.0)] {
                    brush.SetColor(&colour);
                    for (x1, y1, x2, y2) in lines {
                        dc.DrawLine(point(x1, y1), point(x2, y2), brush, width, None);
                    }
                }
                let body = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bx - 2.35,
                        top: cy - 2.6,
                        right: bx + 2.35,
                        bottom: cy + 2.6,
                    },
                    radiusX: 1.6,
                    radiusY: 1.6,
                };
                brush.SetColor(&bar);
                dc.FillRoundedRectangle(&body, brush);
                brush.SetColor(&edge);
                dc.DrawRoundedRectangle(&body, brush, 0.9, None);
            }
            Power::Draining => {
                // "!": a tapered bar and a dot (with the red fill: mockup A, user).
                let stem = polygon(
                    factory,
                    &[
                        (bx - 1.0, cy - 5.6),
                        (bx + 1.0, cy - 5.6),
                        (bx + 0.6, cy + 1.2),
                        (bx - 0.6, cy + 1.2),
                    ],
                )?;
                let dot = D2D1_ELLIPSE {
                    point: point(bx, cy + 3.7),
                    radiusX: 1.3,
                    radiusY: 1.3,
                };
                brush.SetColor(&bar);
                dc.FillGeometry(&stem, brush, None);
                dc.FillEllipse(&dot, brush);
                brush.SetColor(&edge);
                dc.DrawGeometry(&stem, brush, 0.9, None);
                dc.DrawEllipse(&dot, brush, 0.9, None);
            }
            Power::OnBattery => {}
        }
    }
    Ok(())
}

/// A closed, filled shape through `points`.
fn polygon(factory: &ID2D1Factory, points: &[(f32, f32)]) -> Result<ID2D1PathGeometry> {
    unsafe {
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        let (first, rest) = points.split_first().expect("a shape has points");
        sink.BeginFigure(point(first.0, first.1), D2D1_FIGURE_BEGIN_FILLED);
        for p in rest {
            sink.AddLine(point(p.0, p.1));
        }
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        Ok(geometry)
    }
}

//! The "level" look shared by volume (5.7) and brightness (5.13): the icon inside a ring that
//! fills clockwise from the top with the level, and "45%" beside it (user, after 6.5: like a
//! ring gauge; before, an icon and the number over a thin line). Dim when it's off (muted) or
//! unknown.
//!
//! Drawn into the widget's cached picture (6.0a), so the ring's shape is made only when the
//! level changes, not per frame.

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_F, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_CAP_STYLE_ROUND,
    D2D1_DASH_STYLE_SOLID, D2D1_ELLIPSE, D2D1_LINE_JOIN_ROUND, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_SWEEP_DIRECTION_CLOCKWISE,
};
use windows_numerics::Vector2;

use crate::render::ink::ink;
use crate::theme::{Role, Tone};

use super::{Canvas, Text};

/// Width of a level widget: the ring, a gap, and "100%".
pub const WIDTH: f32 = 58.0;
/// The ring: radius (to the middle of its stroke) and stroke width; its left edge's gap from
/// the widget's.
const RING: f32 = 9.5;
const RING_STROKE: f32 = 2.2;
const RING_LEFT: f32 = 3.0;
/// Gap between the ring and the number.
const GAP: f32 = 2.0;
const INK: Tone = (Role::Ink, 0.9);
const DIM: Tone = (Role::Ink, 0.35);
/// The ring's unfilled part, and its filled part (the theme's accent).
const TRACK: Tone = (Role::Ink, 0.18);
const FILL: Tone = (Role::Accent, 1.0);

impl Canvas<'_> {
    /// `icon` inside a ring filled to `percent`, the number ("–" when `None`) beside it, in
    /// `rect`; `dim` greys it all out (muted).
    pub fn level(&self, icon: &str, percent: Option<u32>, dim: bool, rect: D2D_RECT_F) {
        let colour = if dim || percent.is_none() { DIM } else { INK };
        let centre = Vector2 {
            X: rect.left + RING_LEFT + RING + RING_STROKE / 2.0,
            Y: (rect.top + rect.bottom) / 2.0,
        };
        let fill = if dim { DIM } else { FILL };
        self.ring(centre, percent.unwrap_or(0) as f32 / 100.0, fill);
        let icon_at = D2D_RECT_F {
            left: centre.X - RING,
            right: centre.X + RING,
            top: centre.Y - RING,
            bottom: centre.Y + RING,
        };
        self.text_tinted(icon, Text::Icon, colour, icon_at);
        let number = percent.map_or_else(|| "–".to_owned(), |p| format!("{p}%"));
        let number_at = D2D_RECT_F {
            left: centre.X + RING + RING_STROKE / 2.0 + GAP,
            ..rect
        };
        self.text_tinted(&number, Text::Value, colour, number_at);
    }

    /// The ring around `centre`: the whole track, then the filled arc from the top, clockwise,
    /// `fraction` of the way round.
    fn ring(&self, centre: Vector2, fraction: f32, fill: Tone) {
        let fraction = fraction.clamp(0.0, 1.0);
        let circle = D2D1_ELLIPSE {
            point: centre,
            radiusX: RING,
            radiusY: RING,
        };
        unsafe {
            self.brush.SetColor(&ink(TRACK.0, TRACK.1));
            self.dc.DrawEllipse(&circle, self.brush, RING_STROKE, None);
            if fraction <= 0.0 {
                return;
            }
            self.brush.SetColor(&ink(fill.0, fill.1));
            if fraction >= 0.999 {
                self.dc.DrawEllipse(&circle, self.brush, RING_STROKE, None);
                return;
            }
            let Ok(factory) = self.dc.GetFactory() else {
                return;
            };
            // 0° = the top; clockwise (screen y points down).
            let at = |turn: f32| {
                let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
                Vector2 {
                    X: centre.X + RING * sin,
                    Y: centre.Y - RING * cos,
                }
            };
            let Ok(arc) = factory.CreatePathGeometry() else {
                return;
            };
            let Ok(sink) = arc.Open() else { return };
            sink.BeginFigure(at(0.0), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(fraction),
                size: D2D_SIZE_F {
                    width: RING,
                    height: RING,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if fraction > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_err() {
                return;
            }
            // Round ends, like a gauge's needle track.
            let round = factory
                .CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        dashCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        miterLimit: 1.0,
                        dashStyle: D2D1_DASH_STYLE_SOLID,
                        dashOffset: 0.0,
                    },
                    None,
                )
                .ok();
            self.dc
                .DrawGeometry(&arc, self.brush, RING_STROKE, round.as_ref());
        }
    }
}

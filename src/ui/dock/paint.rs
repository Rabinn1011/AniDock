//! Drawing the bar: Start logo, Search pill, dividers, icons, pills, glows, widgets,
//! folders.

use super::*;
use crate::render::scale_about;
use crate::ui::logo;

impl Dock {
    /// Draw the bar and its icons at the bottom centre of the surface (the space above is
    /// transparent headroom for magnified icons). Uses the layout from the last `tick`.
    pub fn paint(&mut self, dc: &ID2D1DeviceContext) -> Result<()> {
        let (ox, oy) = self.bar_origin();
        // Rect in bar coordinates → surface coordinates.
        let at = |left: f32, top: f32, right: f32, bottom: f32| D2D_RECT_F {
            left: ox + left,
            top: oy + top,
            right: ox + right,
            bottom: oy + bottom,
        };
        // The bar widens by the magnified icons' extra width (`spread_left` of it leftwards).
        let (grow_left, grow_right) = (self.spread_left, self.spread - self.spread_left);
        let bar_width = self.rest_width;
        // With magnification on, the growing icon is the hover feedback; the highlight
        // rectangle is only for magnification = off.
        let highlight = self.magnification <= 1.0;
        unsafe {
            // One brush, recoloured as we go (cheap).
            let brush = dc.CreateSolidColorBrush(&ink(Role::Ink, 1.0), None)?;

            // The bar, then the left island's (6.7b; nothing while it's empty): fill, edge and
            // the theme's manga surface (render/surface.rs, 6.8). (Acrylic/Mica: the blur is
            // underneath, put there by the renderer at `bar_rect`.)
            let bar = at(-grow_left, 0.0, bar_width + grow_right, BAR_HEIGHT);
            crate::render::surface::paint(dc, &brush, bar);
            if let Some(r) = self.left_bar_rect() {
                crate::render::surface::paint(dc, &brush, r);
            }

            let (mut dpi, mut _dpi_y) = (96.0, 96.0);
            dc.GetDpi(&mut dpi, &mut _dpi_y);
            let fetch_px = (ICON * ICON_FETCH_SCALE * dpi / 96.0).round() as i32;

            // Icons first (a folder shows icons of tiles drawn after it), then the folders'
            // pictures from them.
            self.load_icons(dc, fetch_px);
            self.fill_folders();

            // Hover-trail puffs: on the bar but behind the icons (and pills), so the icons
            // stay crisp and the dust reads as kicked up behind them.
            self.puffs.paint_gpu(dc, &brush);

            // The Start button (3.1): the app's logo (ui/logo.rs) in the app icon's colour.
            let s = self.start;
            let hover = self.start_hover.value();
            if hover > 0.0 && highlight {
                brush.SetColor(&ink(HOVER.0, HOVER.1 * hover));
                let hover = D2D1_ROUNDED_RECT {
                    rect: at(
                        s.left - HOVER_PAD,
                        ICON_TOP - HOVER_PAD + 2.0,
                        s.left + ICON + HOVER_PAD,
                        BAR_HEIGHT - 3.0,
                    ),
                    radiusX: theme::tile_radius(),
                    radiusY: theme::tile_radius(),
                };
                dc.FillRoundedRectangle(&hover, &brush);
            }
            if self.logo.is_empty() {
                self.logo = logo_parts(dc).unwrap_or_default();
            }
            let (l, t, r, b) = s.squashed();
            draw_logo(dc, &brush, &self.logo, &at(l, t, r, b));
            self.paint_search(dc, &brush, ox, oy);

            // Accent pill while Windows' Start menu is open, like a focused app's.
            let width = self.start_pill.value();
            if width > 0.5 {
                brush.SetColor(&ink(PILL_FOCUSED.0, PILL_FOCUSED.1));
                let center_x = s.left + s.size / 2.0;
                let pill = D2D1_ROUNDED_RECT {
                    rect: at(
                        center_x - width / 2.0,
                        PILL_CENTER_Y - PILL_HEIGHT / 2.0,
                        center_x + width / 2.0,
                        PILL_CENTER_Y + PILL_HEIGHT / 2.0,
                    ),
                    radiusX: PILL_HEIGHT / 2.0,
                    radiusY: PILL_HEIGHT / 2.0,
                };
                dc.FillRoundedRectangle(&pill, &brush);
            }

            // Dividers between sections (4.1): a thin line in the middle of the gap, fading
            // with the room it takes.
            for &(i, weight) in &self.dividers {
                let Some(x) = self.divider_x(i) else {
                    continue;
                };
                let mid = ICON_TOP + ICON / 2.0;
                brush.SetColor(&ink(DIVIDER_LINE.0, DIVIDER_LINE.1 * weight));
                let line = D2D1_ROUNDED_RECT {
                    rect: at(
                        x - 0.5,
                        mid - DIVIDER_HEIGHT / 2.0,
                        x + 0.5,
                        mid + DIVIDER_HEIGHT / 2.0,
                    ),
                    radiusX: 0.5,
                    radiusY: 0.5,
                };
                dc.FillRoundedRectangle(&line, &brush);
            }

            // The icons' plate picture (6.8d), if the theme has plates. (Before `lifted`
            // below borrows the drag state: this needs all of `self`.)
            let plate = self.plate_picture(dc);

            // The lifted icon is drawn by the drag window; its slot stays empty (the gap).
            let lifted = match (&self.drag, &self.drag_icon) {
                (Some(drag), _) => Some(drag.app_id.as_str()),
                (None, Some(icon)) if icon.phase == Phase::Land => Some(icon.app_id.as_str()),
                _ => None,
            };

            if self.widget_fonts.is_none() && self.tiles.iter().any(|t| t.widget.is_some()) {
                self.widget_fonts = widgets::Fonts::new()
                    .inspect_err(|e| eprintln!("widget fonts: {e}"))
                    .ok();
            }

            // `zip` walks both lists side by side. Rust allows borrowing two different fields
            // of `self` (one mutably) at the same time.
            for (group, place) in self.tiles.iter_mut().zip(&self.shown) {
                if lifted == Some(group.app_id.as_str()) {
                    continue;
                }
                let x = place.left;
                let hover = group.hover.value();
                if let Some(w) = &mut group.widget {
                    if let Some(fonts) = &self.widget_fonts {
                        let peak = self.magnification;
                        paint_widget(dc, &brush, fonts, w, hover, place, peak, &at);
                    }
                    continue;
                }
                // Its plate (6.8d): magnified and squashed with the icon. (Not a drop slot's: it
                // has its own dashed box.)
                if let Some(plate) = plate.as_ref().filter(|_| !group.drop_slot) {
                    let (l, t, r, b) = place.squashed();
                    let (px, py) = (PLATE_PAD * (r - l) / ICON, PLATE_PAD * (b - t) / ICON);
                    dc.DrawBitmap(
                        plate,
                        Some(&at(l - px, t - py, r + px, b + py)),
                        1.0,
                        D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR,
                        None,
                        None,
                    );
                }
                if hover > 0.0 && highlight {
                    brush.SetColor(&ink(HOVER.0, HOVER.1 * hover));
                    let hover = D2D1_ROUNDED_RECT {
                        rect: at(
                            x - HOVER_PAD,
                            ICON_TOP - HOVER_PAD + 2.0,
                            x + ICON + HOVER_PAD,
                            BAR_HEIGHT - 3.0,
                        ),
                        radiusX: theme::tile_radius(),
                        radiusY: theme::tile_radius(),
                    };
                    dc.FillRoundedRectangle(&hover, &brush);
                }

                // Attention glow (3.10): a backplate behind the icon, like Windows' flashing
                // button. It stays inside the bar (the slot widens as the icon magnifies; a
                // big icon pokes out of the top), so it never needs a bigger window region.
                let glow = group.glow();
                if glow > 0.0 {
                    brush.SetColor(&ink(ALERT_GLOW, glow));
                    let plate = D2D1_ROUNDED_RECT {
                        rect: at(
                            x - HOVER_PAD,
                            ICON_TOP - HOVER_PAD + 2.0,
                            x + place.size + HOVER_PAD,
                            BAR_HEIGHT - 3.0,
                        ),
                        radiusX: theme::tile_radius(),
                        radiusY: theme::tile_radius(),
                    };
                    dc.FillRoundedRectangle(&plate, &brush);
                }

                // Magnified icons push each other apart, so they never overlap.
                let rect = {
                    let (l, t, r, b) = place.squashed();
                    at(l, t, r, b)
                };
                match &group.folder {
                    Some(folder) => draw_folder(dc, &brush, folder, &rect),
                    None if group.drop_slot => draw_drop_slot(dc, &brush, &rect),
                    None => draw_icon(dc, &brush, group, &rect),
                }

                // Indicator pill (width 0 = app not running). Width and colour animate between
                // "running" and "focused". It stays on the bar, centred under the icon.
                let width = group.pill_width.value();
                if width > 0.5 {
                    let color = mix(PILL_RUNNING, PILL_FOCUSED, group.pill_focus.value());
                    brush.SetColor(&blend(
                        color,
                        ink(ALERT_PILL.0, ALERT_PILL.1),
                        group.alert.value(),
                    ));
                    let center_x = x + place.size / 2.0;
                    let pill = D2D1_ROUNDED_RECT {
                        rect: at(
                            center_x - width / 2.0,
                            PILL_CENTER_Y - PILL_HEIGHT / 2.0,
                            center_x + width / 2.0,
                            PILL_CENTER_Y + PILL_HEIGHT / 2.0,
                        ),
                        radiusX: PILL_HEIGHT / 2.0,
                        radiusY: PILL_HEIGHT / 2.0,
                    };
                    dc.FillRoundedRectangle(&pill, &brush);
                }
            }
        }
        Ok(())
    }
}

impl Dock {
    /// Load the icons of apps that don't have theirs yet (once each: a missing icon isn't
    /// retried every frame).
    ///
    /// With an ink outline in the theme (6.8b), the uploaded picture is the outlined one (made
    /// from `pixels` once, and again only when the theme's outline changes).
    pub(super) fn load_icons(&mut self, dc: &ID2D1DeviceContext, fetch_px: i32) {
        // The theme's icon outline, in the fetched icon's pixels (it's fetched bigger than
        // drawn: the outline scales with it), in the ink colour: light on a dark bar, dark on
        // a light one — so it's re-made when the content colour flips (6.2b).
        let s = theme::surface();
        let edge = (
            s.icon_edge_width * fetch_px as f32 / ICON,
            theme::rgb(Role::Ink),
        );
        let edge = if edge.0 > 0.0 { edge } else { (0.0, 0) };
        let has_icon = |g: &Tile| g.widget.is_none() && g.folder.is_none() && !g.drop_slot;
        if self.icons_px != fetch_px {
            self.icons_px = fetch_px;
            self.tiles.iter_mut().for_each(|g| g.icon_tried = false);
        }
        for group in self.tiles.iter_mut().filter(|g| has_icon(g)) {
            if group.icon_tried {
                if group.icon_edge != edge
                    && let Some(px) = &group.pixels
                {
                    (group.icon, group.icon_pad) = icon_bitmap(dc, px, edge);
                    group.icon_edge = edge;
                }
                continue;
            }
            group.icon_tried = true;
            let shortcut = group.pin.as_ref().and_then(Pin::shortcut_path);
            let shortcut = shortcut.as_deref().and_then(|p| p.to_str()).unwrap_or("");
            let source = icons::Source {
                shortcut,
                app_id: &group.app_id,
                exe_path: &group.exe_path,
                window: group.windows.first().copied(),
            };
            let pixels = icons::load(&source, fetch_px);
            if let Some(px) = &pixels {
                (group.icon, group.icon_pad) = icon_bitmap(dc, px, edge);
            }
            group.icon_edge = edge;
            group.pixels = pixels;
        }
    }

    /// The Search pill: a rounded box with a magnifier and "Search", like Windows' own. While
    /// Start / Search is open it looks like a focused text field (6.2, user): an accent edge,
    /// and what's typed into Windows' Search box instead of "Search", with a caret.
    pub(super) fn paint_search(
        &mut self,
        dc: &ID2D1DeviceContext,
        brush: &ID2D1SolidColorBrush,
        ox: f32,
        oy: f32,
    ) {
        use windows_numerics::Vector2;
        if self.search_font.is_none() {
            self.search_font = search_font().ok();
        }
        let left = ox + self.search_left;
        let top = oy + ICON_TOP + ICON / 2.0 - SEARCH_H / 2.0;
        let hover = self.search_hover.value();
        let box_ = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left,
                top,
                right: left + SEARCH_W,
                bottom: top + SEARCH_H,
            },
            radiusX: SEARCH_H / 2.0,
            radiusY: SEARCH_H / 2.0,
        };
        // Squashed while pressed (6.4), about its bottom middle.
        let (sx, sy) = self.search_squash.scale();
        let squashed = (sx, sy) != (1.0, 1.0);
        unsafe {
            if squashed {
                dc.SetTransform(&scale_about(sx, sy, left + SEARCH_W / 2.0, top + SEARCH_H));
            }
            brush.SetColor(&ink(Role::Ink, 0.07 + 0.07 * hover));
            dc.FillRoundedRectangle(&box_, brush);
            if self.start_open {
                brush.SetColor(&ink(Role::Accent, 0.9));
            } else {
                brush.SetColor(&ink(Role::Ink, 0.12));
            }
            dc.DrawRoundedRectangle(&box_, brush, 1.0, None);
        }
        // The magnifier and the label change only when the typed text does: drawn once per
        // change into a cache (6.0a), keyed by the text's revision (no string copy per frame).
        let font = self.search_font.clone();
        let typed = &self.search_text;
        let drawn = self
            .search_cache
            .draw(dc, box_.rect, self.search_rev, |dc, rect| unsafe {
                let (left, top) = (rect.left, rect.top);
                let mid = top + SEARCH_H / 2.0;
                // Magnifier: a ring and a short handle down-right.
                let (cx, cy, r) = (left + 15.0, mid - 1.0, 4.5);
                brush.SetColor(&ink(Role::Ink, 0.8));
                let ring = D2D1_ELLIPSE {
                    point: Vector2 { X: cx, Y: cy },
                    radiusX: r,
                    radiusY: r,
                };
                dc.DrawEllipse(&ring, brush, 1.5, None);
                let d = r * 0.72;
                dc.DrawLine(
                    Vector2 {
                        X: cx + d,
                        Y: cy + d,
                    },
                    Vector2 {
                        X: cx + d + 3.5,
                        Y: cy + d + 3.5,
                    },
                    brush,
                    1.6,
                    None,
                );
                if let Some(font) = &font
                    && !typed.is_empty()
                {
                    draw_typed(dc, brush, font, typed, rect)?;
                } else if let Some(font) = &font {
                    brush.SetColor(&ink(Role::Ink, 0.7));
                    let text = windows::core::HSTRING::from("Search");
                    let rect = D2D_RECT_F {
                        left: left + 27.0,
                        top,
                        right: left + SEARCH_W - 8.0,
                        bottom: top + SEARCH_H,
                    };
                    dc.DrawText(
                        &text,
                        font,
                        &rect,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                Ok(())
            });
        if let Err(e) = drawn {
            eprintln!("search pill draw failed: {e}");
        }
        if squashed {
            unsafe { dc.SetTransform(&windows_numerics::Matrix3x2::identity()) };
        }
    }
}

/// Typed text in the Search pill (inside its cache bitmap, `rect` = the pill): after the
/// magnifier, the *end* of the text when it's too long for the pill (where the typing is), and
/// a caret after it. The caret doesn't blink: blinking would cost a frame every half second.
fn draw_typed(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    font: &IDWriteTextFormat,
    typed: &str,
    rect: D2D_RECT_F,
) -> Result<()> {
    use windows_numerics::Vector2;
    const TEXT_LEFT: f32 = 27.0;
    const RIGHT_PAD: f32 = 10.0;
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let wide: Vec<u16> = typed.encode_utf16().collect();
        let layout = dwrite.CreateTextLayout(&wide, font, 2000.0, SEARCH_H)?;
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let width = metrics.widthIncludingTrailingWhitespace;
        let room = SEARCH_W - TEXT_LEFT - RIGHT_PAD;
        let left = rect.left + TEXT_LEFT;
        // Too long: slide it left so its end (and the caret) stay in view.
        let x = left - (width - room).max(0.0);
        let clip = D2D_RECT_F {
            left,
            top: rect.top,
            right: left + room + 2.0,
            bottom: rect.bottom,
        };
        dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        brush.SetColor(&ink(Role::Ink, 0.95));
        dc.DrawTextLayout(
            Vector2 { X: x, Y: rect.top },
            &layout,
            brush,
            D2D1_DRAW_TEXT_OPTIONS_NONE,
        );
        let caret = (x + width + 1.5).min(left + room + 1.0);
        let mid = rect.top + SEARCH_H / 2.0;
        brush.SetColor(&ink(Role::Ink, 0.9));
        dc.DrawLine(
            Vector2 {
                X: caret,
                Y: mid - 7.0,
            },
            Vector2 {
                X: caret,
                Y: mid + 7.0,
            },
            brush,
            1.2,
            None,
        );
        dc.PopAxisAlignedClip();
    }
    Ok(())
}

/// The Search pill's label font: the theme's text font (6.1), vertically centred.
pub(super) fn search_font() -> Result<IDWriteTextFormat> {
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let font = dwrite.CreateTextFormat(
            &theme::font(),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            12.5,
            windows::core::w!("en-us"),
        )?;
        font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        Ok(font)
    }
}

/// A widget tile: hover highlight (magnification off), then the widget itself in its rect.
/// While its slot grows in or shrinks out, the widget is scaled to match (and pops a little,
/// like an icon); under the mouse it magnifies like an icon (6.7c), up to `peak`.
#[allow(clippy::too_many_arguments)] // all of them are needed, none belong together
pub(super) fn paint_widget(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    fonts: &widgets::Fonts,
    w: &mut WidgetTile,
    hover: f32,
    place: &Place,
    peak: f32,
    at: &impl Fn(f32, f32, f32, f32) -> D2D_RECT_F,
) {
    use windows_numerics::Matrix3x2;
    let width = w.live.widget.width();
    // The slot is `size` = width × presence × mag: presence (with the pop) scales about the
    // centre, the magnification about the floor.
    let mag = place.mag.max(1.0);
    let scale = place.size / mag / width * place.pop;
    if scale < 0.01 {
        return;
    }
    let left = place.left + (place.size - width) / 2.0;
    let rect = at(left, ICON_TOP - 4.0, left + width, ICON_TOP + ICON + 4.0);
    let (cx, cy) = (
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    let magnified = mag > 1.001;
    unsafe {
        let (sx, sy) = place.squash;
        let scaled = scale < 0.999 || magnified || (sx, sy) != (1.0, 1.0);
        if scaled {
            // Growing in: about the rect's centre. Then magnified, and squashed (6.4), about
            // the icon row's bottom middle: it stands on the bar, like an icon.
            let floor = rect.bottom - 4.0;
            dc.SetTransform(
                &(scale_about(scale, scale, cx, cy)
                    * scale_about(mag, mag, cx, floor)
                    * scale_about(sx, sy, cx, floor)),
            );
        }
        // Without plates (6.8d) the hover highlight goes under the widget; with them, over
        // the plate (a faint veil), since the plate is part of the cached picture below.
        let plated = theme::surface().plate > 0.0;
        let highlight = |dc: &ID2D1DeviceContext| {
            if hover <= 0.0 {
                return;
            }
            brush.SetColor(&ink(HOVER.0, HOVER.1 * hover));
            let plate = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left - HOVER_PAD + 2.0,
                    top: rect.top - 2.0,
                    right: rect.right + HOVER_PAD - 2.0,
                    bottom: rect.bottom + 2.0,
                },
                radiusX: theme::tile_radius(),
                radiusY: theme::tile_radius(),
            };
            dc.FillRoundedRectangle(&plate, brush);
        };
        if !plated {
            highlight(dc);
        }
        // The widget's own drawing comes from its cache (6.0a): redrawn only when the widget
        // was re-read, clicked, scrolled or re-configured, not on every animation frame. At
        // rest, the screen-sharp picture; magnified, the one drawn finer, for the peak size.
        // Its plate (as high as an icon's: the widget's box plus a little) is in it too.
        let (gx, gy) = if plated {
            (PLATE_PAD - 1.0, 1.0)
        } else {
            (0.0, 0.0)
        };
        let outer = D2D_RECT_F {
            left: rect.left - gx,
            top: rect.top - gy,
            right: rect.right + gx,
            bottom: rect.bottom + gy,
        };
        let live = &w.live;
        let paint = |dc: &ID2D1DeviceContext, r: D2D_RECT_F| {
            if plated {
                paint_plate(dc, brush, r);
            }
            let inner = D2D_RECT_F {
                left: r.left + gx,
                top: r.top + gy,
                right: r.right - gx,
                bottom: r.bottom - gy,
            };
            let canvas = widgets::Canvas { dc, brush, fonts };
            live.widget.draw(&canvas, inner);
            Ok(())
        };
        let drawn = if magnified {
            let key = (live.revision(), peak.to_bits());
            w.big.draw_sharp_at(dc, outer, key, peak, paint)
        } else {
            w.cache.draw(dc, outer, live.revision(), paint)
        };
        if let Err(e) = drawn {
            eprintln!("widget draw failed: {e}");
        }
        if plated {
            highlight(dc);
        }
        if scaled {
            dc.SetTransform(&Matrix3x2::identity());
        }
    }
}

/// Blend two (colour, alpha) pairs: `t` = 0 gives `a`, 1 gives `b`.
pub(super) fn mix(a: Tone, b: Tone, t: f32) -> D2D1_COLOR_F {
    blend(ink(a.0, a.1), ink(b.0, b.1), t)
}

/// Blend two colours: `t` = 0 gives `ca`, 1 gives `cb`.
pub(super) fn blend(ca: D2D1_COLOR_F, cb: D2D1_COLOR_F, t: f32) -> D2D1_COLOR_F {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    D2D1_COLOR_F {
        r: lerp(ca.r, cb.r),
        g: lerp(ca.g, cb.g),
        b: lerp(ca.b, cb.b),
        a: lerp(ca.a, cb.a),
    }
}

/// The logo's parts as Direct2D shapes (ui/logo.rs), each with how it's painted: holes are
/// cut out of the parts before them, so they don't appear themselves. Unit size, made once.
pub(super) fn logo_parts(dc: &ID2D1DeviceContext) -> Result<Vec<(ID2D1Geometry, logo::Paint)>> {
    use windows::core::Interface;
    use windows_numerics::Vector2;
    // Curves become short straight lines when cut: this fine (the shapes are in −1..1 units
    // and drawn ~20–80 px big).
    const TOLERANCE: f32 = 0.001;
    unsafe {
        let factory = dc.GetFactory()?;
        let mut parts: Vec<(ID2D1Geometry, logo::Paint)> = Vec::new();
        for (shape, paint) in logo::LAYERS {
            let geometry: ID2D1Geometry = match shape {
                logo::Shape::Pill {
                    left,
                    top,
                    right,
                    bottom,
                } => {
                    let r = (bottom - top) / 2.0;
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left,
                            top,
                            right,
                            bottom,
                        },
                        radiusX: r,
                        radiusY: r,
                    };
                    factory.CreateRoundedRectangleGeometry(&pill)?.cast()?
                }
                logo::Shape::Circle { x, y, r } => {
                    let circle = D2D1_ELLIPSE {
                        point: Vector2 { X: x, Y: y },
                        radiusX: r,
                        radiusY: r,
                    };
                    factory.CreateEllipseGeometry(&circle)?.cast()?
                }
            };
            if paint != logo::Paint::Hole {
                parts.push((geometry, paint));
                continue;
            }
            for (part, _) in &mut parts {
                let cut = factory.CreatePathGeometry()?;
                let sink = cut.Open()?;
                part.CombineWithGeometry(
                    &geometry,
                    D2D1_COMBINE_MODE_EXCLUDE,
                    None,
                    TOLERANCE,
                    &sink,
                )?;
                sink.Close()?;
                *part = cut.cast()?;
            }
        }
        Ok(parts)
    }
}

/// How much of the Start button's width the logo fills (it's wider than tall; user: 92% looked
/// small next to the square app icons).
const LOGO_FILL: f32 = 1.0;

/// Draw the logo centred in `rect` in the app icon's colour (`logo::MARK`, whatever the theme),
/// or its deep blue (`MARK_LIGHT`) while the dock's content is dark — over a light backdrop or
/// in a light theme, where the light blue would fade (user, 8.5). The highlight white. No
/// plate: on the plate the mark came out too small (user: only match the exe icon's colour).
pub(super) fn draw_logo(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    parts: &[(ID2D1Geometry, logo::Paint)],
    rect: &D2D_RECT_F,
) {
    use windows_numerics::Matrix3x2;
    let k = (rect.right - rect.left) / 2.0 * LOGO_FILL;
    let (cx, cy) = (
        (rect.left + rect.right) / 2.0,
        (rect.top + rect.bottom) / 2.0,
    );
    let white = crate::render::rgba(logo::HIGHLIGHT, 0.95);
    let ink = theme::rgb(theme::Role::Ink);
    let channel = |shift: u32| ((ink >> shift) & 0xFF) as f32 / 255.0;
    let light_behind = crate::render::ink::luminance([channel(16), channel(8), channel(0)]) < 0.5;
    let mark = crate::render::rgba(
        if light_behind {
            logo::MARK_LIGHT
        } else {
            logo::MARK
        },
        1.0,
    );
    unsafe {
        dc.SetTransform(&Matrix3x2 {
            M11: k,
            M12: 0.0,
            M21: 0.0,
            M22: k,
            M31: cx,
            M32: cy,
        });
        for (part, paint) in parts {
            match paint {
                logo::Paint::Highlight => brush.SetColor(&white),
                _ => brush.SetColor(&mark),
            }
            dc.FillGeometry(part, brush, None);
        }
        dc.SetTransform(&Matrix3x2::identity());
    }
}

/// An app's icon in `rect`, or a plain rounded tile if it has none.
pub(super) fn draw_icon(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    group: &Tile,
    rect: &D2D_RECT_F,
) {
    unsafe {
        // An outlined icon (6.8b) is bigger than its square: its outline goes around the rect.
        let grow = (rect.right - rect.left) * group.icon_pad;
        let outlined = D2D_RECT_F {
            left: rect.left - grow,
            top: rect.top - grow,
            right: rect.right + grow,
            bottom: rect.bottom + grow,
        };
        match &group.icon {
            Some(bitmap) => dc.DrawBitmap(
                bitmap,
                Some(&outlined),
                1.0,
                // Made for shrinking bitmaps (icons are fetched at 2x): as smooth as
                // high-quality cubic here, at a quarter of the GPU-flush cost (measured in 2.2).
                D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR,
                None,
                None,
            ),
            None => {
                brush.SetColor(&ink(Role::Ink, 0.25));
                let tile = D2D1_ROUNDED_RECT {
                    rect: *rect,
                    radiusX: (theme::tile_radius() - 1.0).max(0.0),
                    radiusY: (theme::tile_radius() - 1.0).max(0.0),
                };
                dc.FillRoundedRectangle(&tile, brush);
            }
        }
    }
}

/// An empty section's drop slot (shown while dragging): a faint dashed rounded square, "you
/// can put something here".
pub(super) fn draw_drop_slot(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    rect: &D2D_RECT_F,
) {
    unsafe {
        // The dash pattern. Made per draw: slots only exist while dragging, so it's rare.
        let Ok(factory) = dc.GetFactory() else {
            return;
        };
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            dashStyle: D2D1_DASH_STYLE_DASH,
            dashCap: D2D1_CAP_STYLE_ROUND,
            ..Default::default()
        };
        let style = factory.CreateStrokeStyle(&props, None).ok();
        brush.SetColor(&ink(Role::Ink, 0.35));
        let tile = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left + 1.0,
                top: rect.top + 1.0,
                right: rect.right - 1.0,
                bottom: rect.bottom - 1.0,
            },
            radiusX: (theme::tile_radius() - 2.0).max(0.0),
            radiusY: (theme::tile_radius() - 2.0).max(0.0),
        };
        dc.DrawRoundedRectangle(&tile, brush, 1.2, style.as_ref());
    }
}

/// A collapsed section's folder (4.3) in `rect`: a frosted rounded square with its first four
/// tiles in a 2×2 grid, like a phone's app folder.
impl Dock {
    /// The icons' plate picture (6.8d): a plate for an icon at the magnification's peak size,
    /// drawn once (again on a theme / content-colour / DPI / magnification change) and pasted
    /// smaller under every icon. `None` when the theme has no plates.
    fn plate_picture(&mut self, dc: &ID2D1DeviceContext) -> Option<ID2D1Bitmap1> {
        if theme::surface().plate <= 0.0 {
            return None;
        }
        let (mut dpi, mut _y) = (96.0, 96.0);
        unsafe { dc.GetDpi(&mut dpi, &mut _y) };
        let peak = self.magnification.max(1.0);
        let key = (theme::stamp(), dpi, peak.to_bits());
        if let Some((k, bitmap)) = &self.plate
            && *k == key
        {
            return Some(bitmap.clone());
        }
        let side = (ICON + 2.0 * PLATE_PAD) * peak; // logical px
        let px = (side * dpi / 96.0).ceil() as u32;
        let bitmap = crate::render::cache::target_bitmap(dc, (px, px), dpi).ok()?;
        let drawn = crate::render::cache::paint_into(dc, &bitmap, |dc| unsafe {
            let brush = dc.CreateSolidColorBrush(&ink(Role::Ink, 1.0), None)?;
            let rect = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: side,
                bottom: side,
            };
            // Corners and edge scaled with it: pasted at 1/peak the size (at rest) they're
            // the same as a plate drawn at that size.
            draw_plate(dc, &brush, rect, peak);
            Ok(())
        });
        drawn.inspect_err(|e| eprintln!("plate: {e}")).ok()?;
        self.plate = Some((key, bitmap.clone()));
        Some(bitmap)
    }
}

/// A tile's plate (6.8d, theme `[surface] plate`): a rounded square a shade darker than the
/// bar with a faint light edge. Nothing when the theme has none.
fn paint_plate(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, rect: D2D_RECT_F) {
    draw_plate(dc, brush, rect, 1.0);
}

/// `paint_plate` with its corners and edge `scale` times as big.
fn draw_plate(dc: &ID2D1DeviceContext, brush: &ID2D1SolidColorBrush, rect: D2D_RECT_F, scale: f32) {
    let strength = theme::surface().plate;
    if strength <= 0.0 {
        return;
    }
    let radius = ((theme::tile_radius() + 2.0) * scale).min((rect.bottom - rect.top) / 2.0);
    let plate = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.left + 0.5,
            top: rect.top + 0.5,
            right: rect.right - 0.5,
            bottom: rect.bottom - 0.5,
        },
        radiusX: radius,
        radiusY: radius,
    };
    unsafe {
        brush.SetColor(&crate::render::rgba(0x000000, strength));
        dc.FillRoundedRectangle(&plate, brush);
        brush.SetColor(&ink(Role::Ink, 0.35 * strength));
        dc.DrawRoundedRectangle(&plate, brush, scale, None);
    }
}

pub(super) fn draw_folder(
    dc: &ID2D1DeviceContext,
    brush: &ID2D1SolidColorBrush,
    folder: &Folder,
    rect: &D2D_RECT_F,
) {
    let size = rect.right - rect.left;
    if size < 1.0 {
        return;
    }
    // Proportions of the icon's size, so it magnifies cleanly.
    let pad = size * 0.14;
    let gap = size * 0.08;
    let cell = (size - 2.0 * pad - gap) / 2.0;
    unsafe {
        let plate = D2D1_ROUNDED_RECT {
            rect: *rect,
            radiusX: size * 0.28,
            radiusY: size * 0.28,
        };
        brush.SetColor(&ink(Role::Ink, 0.16));
        dc.FillRoundedRectangle(&plate, brush);
        brush.SetColor(&ink(Role::Ink, 0.22));
        dc.DrawRoundedRectangle(&plate, brush, 1.0, None);
        for (k, mini) in folder.minis.iter().enumerate() {
            let (col, row) = ((k % 2) as f32, (k / 2) as f32);
            let left = rect.left + pad + col * (cell + gap);
            let top = rect.top + pad + row * (cell + gap);
            let cell_rect = D2D_RECT_F {
                left,
                top,
                right: left + cell,
                bottom: top + cell,
            };
            match mini {
                Some(bitmap) => dc.DrawBitmap(
                    bitmap,
                    Some(&cell_rect),
                    1.0,
                    D2D1_INTERPOLATION_MODE_MULTI_SAMPLE_LINEAR,
                    None,
                    None,
                ),
                None => {
                    brush.SetColor(&ink(Role::Ink, 0.35));
                    let blank = D2D1_ROUNDED_RECT {
                        rect: cell_rect,
                        radiusX: cell * 0.25,
                        radiusY: cell * 0.25,
                    };
                    dc.FillRoundedRectangle(&blank, brush);
                }
            }
        }
    }
}

/// Copy icon pixels into a GPU bitmap.
/// An icon's GPU picture: plain, or with the ink outline `edge` = (thickness in its pixels,
/// colour) around it (6.8b) — then also how far that sticks out on each side, as a share of
/// the icon's width.
fn icon_bitmap(
    dc: &ID2D1DeviceContext,
    px: &icons::Pixels,
    edge: (f32, u32),
) -> (Option<ID2D1Bitmap1>, f32) {
    if edge.0 <= 0.0 {
        return (upload(dc, px).ok(), 0.0);
    }
    let (outlined, pad) = crate::render::outline::outlined(px, edge.0, edge.1);
    let share = pad as f32 / px.width.max(1) as f32;
    (upload(dc, &outlined).ok(), share)
}

pub(super) fn upload(dc: &ID2D1DeviceContext, px: &icons::Pixels) -> Result<ID2D1Bitmap1> {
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

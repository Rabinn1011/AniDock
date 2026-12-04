//! Drawing the window (Direct2D + DirectWrite, like the dock). The colours, sizes and words are
//! the user's pick "A" from the mockups.
//!
//! A setup window is drawn a handful of times in its life, so everything here is made fresh per
//! paint (brushes, the check mark) — simple, and nothing to keep in step. Only the fonts are kept.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, HSTRING, Result, w};
use windows_numerics::Vector2;

use super::layout::{self, Element, PAD, Rect};
use super::{Mode, Stage, Ui};
use crate::logo::{self, Paint, Shape};
use crate::{brand, steps};

const BACKGROUND: u32 = 0x202020;
const PANEL: u32 = 0x2B2B2B;
const LINE: u32 = 0x3A3A3A;
const TEXT: u32 = 0xFFFFFF;
const TEXT_2: u32 = 0xC5C5C5;
const TEXT_3: u32 = 0x9A9A9A;
const PLATE: u32 = 0x1C2541; // the exe icon's navy plate
const ACCENT: u32 = logo::MARK;
const ACCENT_HOVER: u32 = 0x9DC0FF;
const ACCENT_PRESSED: u32 = 0x79A2EC;
const ON_ACCENT: u32 = 0x10172E;
const WARNING: u32 = 0xFFB46B;

fn colour(rgb: u32) -> D2D1_COLOR_F {
    let c = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F {
        r: c(16),
        g: c(8),
        b: c(0),
        a: 1.0,
    }
}

fn d2d(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

fn rounded(r: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: d2d(r),
        radiusX: radius,
        radiusY: radius,
    }
}

/// The text styles, made once.
pub struct Painter {
    factory: ID2D1Factory,
    title: IDWriteTextFormat,
    title_small: IDWriteTextFormat,
    heading: IDWriteTextFormat,
    body: IDWriteTextFormat,
    /// One line, centred top to bottom in its box (checkbox labels).
    body_mid: IDWriteTextFormat,
    paragraph: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_paragraph: IDWriteTextFormat,
    /// The install folder: one line, "…" if it's too long.
    path: IDWriteTextFormat,
    button: IDWriteTextFormat,
    button_bold: IDWriteTextFormat,
}

impl Painter {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let ui = ui_font(&dw);
            let make = |family: &HSTRING,
                        weight: DWRITE_FONT_WEIGHT,
                        size: f32,
                        wrap: bool,
                        line: Option<f32>|
             -> Result<IDWriteTextFormat> {
                let f = dw.CreateTextFormat(
                    family,
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("en-us"),
                )?;
                if !wrap {
                    f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                }
                if let Some(height) = line {
                    f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, height, height * 0.8)?;
                }
                Ok(f)
            };
            let normal = DWRITE_FONT_WEIGHT_NORMAL;
            let semi = DWRITE_FONT_WEIGHT_SEMI_BOLD;
            let body_mid = make(&ui, normal, 14.0, false, None)?;
            body_mid.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            let path = make(&HSTRING::from("Consolas"), normal, 12.0, false, None)?;
            let ellipsis = dw.CreateEllipsisTrimmingSign(&path)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            path.SetTrimming(&trimming, &ellipsis)?;
            let centred = |f: IDWriteTextFormat| -> Result<IDWriteTextFormat> {
                f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                Ok(f)
            };
            Ok(Painter {
                title: make(&ui, semi, 26.0, false, None)?,
                title_small: make(&ui, semi, 22.0, false, None)?,
                heading: make(&ui, semi, 16.0, true, None)?,
                body: make(&ui, normal, 14.0, true, None)?,
                body_mid,
                paragraph: make(&ui, normal, 13.0, true, Some(19.0))?,
                small: make(&ui, normal, 12.0, false, None)?,
                small_paragraph: make(&ui, normal, 12.0, true, Some(17.0))?,
                path,
                button: centred(make(&ui, normal, 14.0, false, None)?)?,
                button_bold: centred(make(&ui, semi, 14.0, false, None)?)?,
                factory,
            })
        }
    }

    /// A render target for the window, drawing in logical pixels at `dpi`.
    pub fn target(
        &self,
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: u32,
    ) -> Result<ID2D1HwndRenderTarget> {
        unsafe {
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            };
            let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: D2D_SIZE_U { width, height },
                presentOptions: D2D1_PRESENT_OPTIONS_NONE,
            };
            self.factory.CreateHwndRenderTarget(&props, &hwnd_props)
        }
    }

    pub fn paint(&self, rt: &ID2D1HwndRenderTarget, ui: &Ui) -> Result<()> {
        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&colour(BACKGROUND)));
            let d = Draw { rt, p: self };
            match ui.mode {
                Mode::Install => d.install_header()?,
                Mode::Uninstall => d.uninstall_header()?,
            }
            match (&ui.stage, ui.mode) {
                (Stage::Start, Mode::Install) => d.install_options(ui)?,
                (Stage::Start, Mode::Uninstall) => d.uninstall_options(ui)?,
                (Stage::Busy(done), mode) => d.busy(mode, *done)?,
                (Stage::Done { launched }, mode) => d.done(mode, *launched)?,
                (Stage::Failed(why), mode) => d.failed(mode, why)?,
            }
            let layout = layout::layout(ui.mode, &ui.stage);
            for b in &layout.buttons {
                d.button(b, ui)?;
            }
            if ui.keyboard
                && let Some(focus) = ui.focus
                && let Some(r) = layout.rect_of(focus)
            {
                let grow = 3.0;
                let ring = Rect::new(r.x - grow, r.y - grow, r.w + 2.0 * grow, r.h + 2.0 * grow);
                rt.DrawRoundedRectangle(&rounded(ring, 9.0), &d.brush(TEXT)?, 2.0, None);
            }
            rt.EndDraw(None, None)
        }
    }
}

/// One paint's helpers.
struct Draw<'a> {
    rt: &'a ID2D1HwndRenderTarget,
    p: &'a Painter,
}

impl Draw<'_> {
    fn brush(&self, rgb: u32) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&colour(rgb), None) }
    }

    fn text(&self, s: &str, format: &IDWriteTextFormat, r: Rect, rgb: u32) -> Result<()> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.rt.DrawText(
                &wide,
                format,
                &d2d(r),
                &self.brush(rgb)?,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
        Ok(())
    }

    fn fill(&self, r: Rect, radius: f32, rgb: u32) -> Result<()> {
        unsafe {
            self.rt
                .FillRoundedRectangle(&rounded(r, radius), &self.brush(rgb)?)
        };
        Ok(())
    }

    fn circle(&self, x: f32, y: f32, radius: f32, rgb: u32) -> Result<()> {
        let e = D2D1_ELLIPSE {
            point: Vector2 { X: x, Y: y },
            radiusX: radius,
            radiusY: radius,
        };
        unsafe { self.rt.FillEllipse(&e, &self.brush(rgb)?) };
        Ok(())
    }

    /// The logo on its navy plate (as the exe's icon): the mark `mark_w` wide.
    fn plate(&self, r: Rect, radius: f32, mark_w: f32) -> Result<()> {
        self.fill(r, radius, PLATE)?;
        // The logo's box is −0.96..0.96 wide and −0.83..0.71 tall: centre it on the plate.
        let k = mark_w / 1.92;
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0 + 0.06 * k);
        for (shape, paint) in logo::LAYERS {
            // Holes show the plate, so they're painted in its colour.
            let rgb = match paint {
                Paint::Accent => ACCENT,
                Paint::Hole => PLATE,
                Paint::Highlight => logo::HIGHLIGHT,
            };
            match shape {
                Shape::Pill {
                    left,
                    top,
                    right,
                    bottom,
                } => {
                    let pill = Rect::new(
                        cx + left * k,
                        cy + top * k,
                        (right - left) * k,
                        (bottom - top) * k,
                    );
                    self.fill(pill, pill.h / 2.0, rgb)?
                }
                Shape::Circle { x, y, r } => self.circle(cx + x * k, cy + y * k, r * k, rgb)?,
            }
        }
        Ok(())
    }

    fn install_header(&self) -> Result<()> {
        self.plate(layout::PLATE_INSTALL, 16.0, 52.0)?;
        let x = layout::PLATE_INSTALL.right() + 18.0;
        let w = layout::WIDTH - PAD - x;
        self.text(
            brand::NAME,
            &self.p.title,
            Rect::new(x, 14.0, w, 34.0),
            TEXT,
        )?;
        self.text(
            steps::TAGLINE,
            &self.p.body,
            Rect::new(x, 50.0, w, 20.0),
            TEXT_2,
        )?;
        let version = format!("Version {}", steps::VERSION);
        self.text(&version, &self.p.small, Rect::new(x, 72.0, w, 16.0), TEXT_3)
    }

    fn uninstall_header(&self) -> Result<()> {
        self.plate(layout::PLATE_UNINSTALL, 13.0, 40.0)?;
        let x = layout::PLATE_UNINSTALL.right() + 16.0;
        let w = layout::WIDTH - PAD - x;
        let title = format!("Uninstall {}", brand::NAME);
        self.text(
            &title,
            &self.p.title_small,
            Rect::new(x, 12.0, w, 30.0),
            TEXT,
        )?;
        let line = format!(
            "This closes {} and gives you back the Windows taskbar, set up the way you had it.",
            brand::NAME
        );
        self.text(
            &line,
            &self.p.paragraph,
            Rect::new(x, 44.0, w, 40.0),
            TEXT_2,
        )
    }

    fn checkbox(&self, row: Rect, checked: bool, hot: bool, label: &str) -> Result<()> {
        let bx = Rect::new(row.x, row.y + 4.0, 18.0, 18.0);
        if checked {
            self.fill(bx, 4.0, if hot { ACCENT_HOVER } else { ACCENT })?;
            unsafe {
                let mark = self.p.factory.CreatePathGeometry()?;
                let sink = mark.Open()?;
                let pt = |x: f32, y: f32| Vector2 {
                    X: bx.x + x,
                    Y: bx.y + y,
                };
                sink.BeginFigure(pt(4.5, 9.5), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(pt(7.8, 12.6));
                sink.AddLine(pt(13.5, 6.0));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                let round = self.p.factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        ..Default::default()
                    },
                    None,
                )?;
                self.rt
                    .DrawGeometry(&mark, &self.brush(ON_ACCENT)?, 2.0, &round);
            }
        } else {
            let inner = Rect::new(bx.x + 0.5, bx.y + 0.5, bx.w - 1.0, bx.h - 1.0);
            let edge = if hot { 0xD0D0D0 } else { 0xA0A0A0 };
            unsafe {
                self.rt
                    .DrawRoundedRectangle(&rounded(inner, 4.0), &self.brush(edge)?, 1.0, None)
            };
        }
        let text = Rect::new(row.x + 28.0, row.y, row.w - 28.0, 26.0);
        self.text(label, &self.p.body_mid, text, TEXT)
    }

    fn install_options(&self, ui: &Ui) -> Result<()> {
        let panel = layout::PANEL_INSTALL;
        self.fill(panel, 8.0, PANEL)?;
        let rows = layout::layout(ui.mode, &ui.stage).checks;
        let labels = [
            format!("Start {} when Windows starts", brand::NAME),
            format!("Open {} when setup finishes", brand::NAME),
        ];
        for (i, (row, label)) in rows.iter().zip(&labels).enumerate() {
            self.checkbox(
                *row,
                ui.checks[i],
                ui.hover == Some(Element::Check(i)),
                label,
            )?;
        }
        let x = panel.x + 16.0;
        let w = panel.w - 32.0;
        self.fill(Rect::new(x, 186.0, w, 1.0), 0.0, LINE)?;
        let note = "Installs for you only, no admin needed";
        self.text(note, &self.p.small, Rect::new(x, 196.0, w, 16.0), TEXT_3)?;
        self.text(
            &ui.install_path,
            &self.p.path,
            Rect::new(x, 214.0, w, 16.0),
            TEXT_2,
        )
    }

    fn uninstall_options(&self, ui: &Ui) -> Result<()> {
        self.fill(layout::PANEL_UNINSTALL, 8.0, PANEL)?;
        let row = layout::layout(ui.mode, &ui.stage).checks[0];
        let label = "Also delete my settings and pins";
        self.checkbox(
            row,
            ui.checks[0],
            ui.hover == Some(Element::Check(0)),
            label,
        )?;
        let note = "Your sections, pinned apps and themes. Leave this unticked to keep them for next time.";
        let r = Rect::new(row.x + 28.0, row.y + 26.0, row.w - 28.0, 36.0);
        self.text(note, &self.p.small_paragraph, r, 0xA8A8A8)
    }

    /// Where the busy / done / failed screens start, under the header.
    fn top(mode: Mode) -> f32 {
        match mode {
            Mode::Install => 116.0,
            Mode::Uninstall => 104.0,
        }
    }

    fn busy(&self, mode: Mode, done: f32) -> Result<()> {
        let y = Self::top(mode) + 8.0;
        let (what, note) = match mode {
            Mode::Install => (
                "Installing…",
                format!("Copying files and adding {} to the Start menu", brand::NAME),
            ),
            Mode::Uninstall => (
                "Removing…",
                format!(
                    "Closing {}, restoring the taskbar, removing files",
                    brand::NAME
                ),
            ),
        };
        let w = layout::INNER_W;
        self.text(what, &self.p.body, Rect::new(PAD, y, w, 20.0), TEXT)?;
        self.fill(Rect::new(PAD, y + 28.0, w, 4.0), 2.0, LINE)?;
        let filled = w * done.clamp(0.0, 1.0);
        if filled > 0.5 {
            self.fill(Rect::new(PAD, y + 28.0, filled, 4.0), 2.0, ACCENT)?;
        }
        self.text(
            &note,
            &self.p.small,
            Rect::new(PAD, y + 42.0, w, 16.0),
            TEXT_3,
        )
    }

    /// A round badge: a tick (done) or "!" (failed).
    fn badge(&self, y: f32, ok: bool) -> Result<()> {
        let (cx, cy) = (PAD + 11.0, y + 11.0);
        self.circle(cx, cy, 10.0, if ok { ACCENT } else { WARNING })?;
        if ok {
            unsafe {
                let mark = self.p.factory.CreatePathGeometry()?;
                let sink = mark.Open()?;
                let pt = |x: f32, y: f32| Vector2 {
                    X: cx + x,
                    Y: cy + y,
                };
                sink.BeginFigure(pt(-4.5, 0.2), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddLine(pt(-1.5, 3.2));
                sink.AddLine(pt(4.5, -3.0));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.rt
                    .DrawGeometry(&mark, &self.brush(ON_ACCENT)?, 2.0, None);
            }
            Ok(())
        } else {
            self.fill(Rect::new(cx - 1.1, cy - 5.5, 2.2, 7.0), 1.1, ON_ACCENT)?;
            self.circle(cx, cy + 4.3, 1.3, ON_ACCENT)
        }
    }

    fn done(&self, mode: Mode, launched: bool) -> Result<()> {
        let y = Self::top(mode);
        self.badge(y, true)?;
        let x = PAD + 34.0;
        let w = layout::WIDTH - PAD - x;
        match mode {
            Mode::Install => {
                let title = if launched {
                    format!("{} is installed and running.", brand::NAME)
                } else {
                    format!("{} is installed.", brand::NAME)
                };
                self.text(
                    &title,
                    &self.p.heading,
                    Rect::new(x, y - 1.0, w, 24.0),
                    TEXT,
                )?;
                let more = format!(
                    "It's in your Start menu. While it runs, your Windows taskbar stays hidden. \
                     Exit from {}'s right-click menu brings it back.",
                    brand::NAME
                );
                self.text(
                    &more,
                    &self.p.paragraph,
                    Rect::new(x, y + 27.0, w, 60.0),
                    TEXT_2,
                )
            }
            Mode::Uninstall => {
                let title = format!("{} is removed. Your taskbar is back.", brand::NAME);
                self.text(
                    &title,
                    &self.p.heading,
                    Rect::new(x, y - 1.0, w, 24.0),
                    TEXT,
                )
            }
        }
    }

    fn failed(&self, mode: Mode, why: &str) -> Result<()> {
        let y = Self::top(mode);
        self.badge(y, false)?;
        let x = PAD + 34.0;
        let w = layout::WIDTH - PAD - x;
        let title = match mode {
            Mode::Install => format!("Couldn't install {}", brand::NAME),
            Mode::Uninstall => format!("Couldn't uninstall {}", brand::NAME),
        };
        self.text(
            &title,
            &self.p.heading,
            Rect::new(x, y - 1.0, w, 24.0),
            TEXT,
        )?;
        let mut message = why.to_string();
        if let Some(first) = message.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        if !message.ends_with('.') {
            message.push('.');
        }
        self.text(
            &message,
            &self.p.paragraph,
            Rect::new(x, y + 27.0, w, 96.0),
            TEXT_2,
        )
    }

    fn button(&self, b: &layout::Button, ui: &Ui) -> Result<()> {
        let el = Element::Button(b.which);
        let pressed = ui.pressed == Some(el) && ui.hover == Some(el);
        let hot = ui.hover == Some(el);
        let (fill, edge, ink) = match (b.enabled, b.primary) {
            (false, _) => (0x262626, Some(LINE), 0x7A7A7A),
            (true, true) => (
                if pressed {
                    ACCENT_PRESSED
                } else if hot {
                    ACCENT_HOVER
                } else {
                    ACCENT
                },
                None,
                ON_ACCENT,
            ),
            (true, false) => (
                if pressed {
                    0x292929
                } else if hot {
                    0x363636
                } else {
                    0x2D2D2D
                },
                Some(0x454545),
                TEXT,
            ),
        };
        self.fill(b.rect, 6.0, fill)?;
        if let Some(edge) = edge {
            let r = b.rect;
            let inner = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0);
            unsafe {
                self.rt
                    .DrawRoundedRectangle(&rounded(inner, 6.0), &self.brush(edge)?, 1.0, None)
            };
        }
        let format = if b.primary {
            &self.p.button_bold
        } else {
            &self.p.button
        };
        self.text(b.label, format, b.rect, ink)
    }
}

/// Windows 11's UI font, or Windows 10's.
fn ui_font(dw: &IDWriteFactory) -> HSTRING {
    let preferred = HSTRING::from("Segoe UI Variable Text");
    unsafe {
        let mut fonts = None;
        if dw.GetSystemFontCollection(&mut fonts, false).is_ok()
            && let Some(fonts) = fonts
        {
            let (mut index, mut exists) = (0, BOOL(0));
            if fonts
                .FindFamilyName(&preferred, &mut index, &mut exists)
                .is_ok()
                && exists.as_bool()
            {
                return preferred;
            }
        }
    }
    HSTRING::from("Segoe UI")
}

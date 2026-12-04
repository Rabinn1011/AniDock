//! The drag window ("ghost", 2.5): the icon you're dragging, drawn in its own little window
//! that follows the mouse anywhere on screen.
//!
//! Why a separate window: the dock's window ends 32 px above the bar, and dragging an icon off
//! to unpin it goes well past that. So while a drag (or its landing / unpin poof) plays, a
//! small square window carries the icon. It exists only then: created when a drag starts,
//! destroyed when the animation ends — nothing extra while idle.
//!
//! How it's drawn — cheaper than the dock's GPU chain, fine for a 128 px square:
//!  - A *layered* window (`WS_EX_LAYERED`): we hand Windows a finished bitmap with per-pixel
//!    alpha (`UpdateLayeredWindow`) and it composites it on screen. No swap chain needed.
//!  - Direct2D draws into that bitmap through a *DC render target* in software mode (CPU):
//!    no second GPU device, no GPU wake-up.
//!  - `WS_EX_TRANSPARENT`: the mouse passes straight through it, so the dock underneath keeps
//!    getting the mouse (it has the mouse captured during a drag anyway).
//!
//! It only draws what the dock tells it (`View`): where, how big, how opaque, and the puffs.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

use crate::anim::dust::Puffs;
use crate::apps::icons::Pixels;
use crate::render::rgba;
use crate::ui::dock::{HOVER_PAD, ICON};
use crate::widgets::{Canvas, Fonts, Widget};

/// Side of the (square) window in logical px: fits the biggest magnified icon (60 px) and the
/// unpin poof's dust cloud around it.
const SIDE: f32 = 128.0;

/// What to show this frame. Coordinates are logical px relative to the dock window's top-left
/// corner (the dock's own drawing coordinates), even far outside it.
pub struct View<'a> {
    /// Centre of the icon (and of this window).
    pub x: f32,
    pub y: f32,
    /// Icon size (0 = no icon, e.g. at the end of the poof).
    pub size: f32,
    pub opacity: f32,
    /// Dust puffs to draw on top (the unpin poof), in the same coordinates.
    pub puffs: &'a Puffs,
    /// A dragged widget (4.4) and the fonts it draws with: drawn instead of an icon, `size`
    /// wide.
    pub widget: Option<(&'a dyn Widget, &'a Fonts)>,
}

pub struct Ghost {
    hwnd: HWND,
    /// Memory device context holding `dib`, the bitmap we draw into and hand to Windows.
    dc: HDC,
    dib: HBITMAP,
    /// What `dc` held before we put `dib` in (GDI wants it put back before deleting).
    old: HGDIOBJ,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    /// The app's icon, uploaded to this render target (bitmaps belong to the target that
    /// made them, so the dock's own GPU copy can't be used here).
    icon: Option<ID2D1Bitmap>,
    /// Window side in physical px, and logical → physical scale.
    side: i32,
    scale: f32,
    visible: bool,
    /// What the bitmap holds now: icon size, opacity and its sub-pixel offset. While you
    /// drag, only the position changes — then the window just moves, without redrawing (half
    /// the CPU of a drag frame went into redrawing an unchanged picture).
    drawn: Option<(f32, f32, f32, f32)>,
}

impl Ghost {
    /// Make the (hidden) window and its drawing surface for an icon, at the dock's DPI.
    pub fn new(pixels: Option<&Pixels>, dpi: u32) -> Result<Self> {
        let scale = dpi as f32 / 96.0;
        let side = (SIDE * scale).ceil() as i32;
        unsafe {
            // 1) A 32-bit bitmap with alpha in a memory DC. Negative height = top row first.
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: side,
                    biHeight: -side,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let dib = match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(dib) => dib,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    return Err(e);
                }
            };
            let old = SelectObject(dc, dib.into());

            // 2) Direct2D drawing into that DC, on the CPU. With the DPI set, we draw in
            //    logical px like everywhere else.
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                ..Default::default()
            };
            let target = factory.CreateDCRenderTarget(&props)?;
            target.BindDC(
                dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: side,
                    bottom: side,
                },
            )?;
            let brush = target.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;
            let icon = pixels.and_then(|px| upload(&target, px).ok());

            // 3) The window: borderless, see-through to the mouse, never activated, on top.
            let instance = GetModuleHandleW(None)?;
            let class_name = wide!(crate::brand::ID, "Ghost");
            let wc = WNDCLASSW {
                hInstance: instance.into(),
                lpszClassName: class_name,
                lpfnWndProc: Some(wndproc),
                ..Default::default()
            };
            // Fails harmlessly ("class already exists") on every drag after the first.
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE,
                class_name,
                wide!(crate::brand::NAME, " drag"),
                WS_POPUP,
                0,
                0,
                side,
                side,
                None,
                None,
                Some(instance.into()),
                None,
            )?;
            Ok(Self {
                hwnd,
                dc,
                dib,
                old,
                target,
                brush,
                icon,
                side,
                scale,
                visible: false,
                drawn: None,
            })
        }
    }

    /// Draw `view` and put the window there. `origin` = the dock window's top-left corner on
    /// screen (physical px).
    pub fn show(&mut self, view: &View, origin: (i32, i32)) -> Result<()> {
        // Window position in whole physical pixels, then the drawing offset derived from that
        // rounded position, so the icon lands exactly where the dock means it to be.
        let half = SIDE / 2.0;
        let left = origin.0 + ((view.x - half) * self.scale).round() as i32;
        let top = origin.1 + ((view.y - half) * self.scale).round() as i32;
        let dx = (left - origin.0) as f32 / self.scale;
        let dy = (top - origin.1) as f32 / self.scale;
        let picture = (view.size, view.opacity, view.x - dx, view.y - dy);
        let same = self.drawn.is_some_and(|d| {
            let close = |a: f32, b: f32| (a - b).abs() < 0.01;
            close(d.0, picture.0)
                && close(d.1, picture.1)
                && close(d.2, picture.2)
                && close(d.3, picture.3)
        });
        if same && !view.puffs.any() {
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    None,
                    left,
                    top,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
            return Ok(());
        }
        self.drawn = Some(picture);
        unsafe {
            let t = &self.target;
            t.BeginDraw();
            t.Clear(Some(&rgba(0x000000, 0.0)));
            // Shift the dock's coordinates into this window's.
            t.SetTransform(&windows_numerics::Matrix3x2::translation(-dx, -dy));
            if let Some((widget, fonts)) = view.widget {
                if view.size > 0.5 {
                    self.draw_widget(widget, fonts, view);
                }
            } else if view.size > 0.5 {
                let r = view.size / 2.0;
                let rect = D2D_RECT_F {
                    left: view.x - r,
                    top: view.y - r,
                    right: view.x + r,
                    bottom: view.y + r,
                };
                match &self.icon {
                    Some(icon) => t.DrawBitmap(
                        icon,
                        Some(&rect),
                        view.opacity,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    ),
                    None => {
                        // No icon: the same plain tile the dock draws.
                        self.brush.SetColor(&rgba(0xFFFFFF, 0.25 * view.opacity));
                        let tile = D2D1_ROUNDED_RECT {
                            rect,
                            radiusX: 7.0,
                            radiusY: 7.0,
                        };
                        t.FillRoundedRectangle(&tile, &self.brush);
                    }
                }
            }
            // Dust goes over the icon: it vanishes *in* the cloud.
            view.puffs.paint(t, &self.brush);
            t.EndDraw(None, None)?;

            // Hand the finished pixels to Windows. AC_SRC_ALPHA = use each pixel's own alpha
            // (premultiplied, which is what Direct2D wrote).
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&POINT { x: left, y: top }),
                Some(&SIZE {
                    cx: self.side,
                    cy: self.side,
                }),
                Some(self.dc),
                Some(&POINT { x: 0, y: 0 }),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )?;
            if !self.visible {
                self.visible = true;
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    /// A dragged widget: on a small plate in the bar's own fill (its text is white — on a bare
    /// light wallpaper it would vanish), faded by the view's opacity, scaled to `view.size`.
    /// Called between BeginDraw and EndDraw.
    fn draw_widget(&self, widget: &dyn Widget, fonts: &Fonts, view: &View) {
        use windows_numerics::Matrix3x2;
        let t = &self.target;
        let width = widget.width();
        let scale = view.size / width;
        let rect = D2D_RECT_F {
            left: view.x - width / 2.0,
            top: view.y - (ICON + 8.0) / 2.0,
            right: view.x + width / 2.0,
            bottom: view.y + (ICON + 8.0) / 2.0,
        };
        unsafe {
            // Fade everything together: a layer is drawn with one overall opacity. (`None` =
            // let Direct2D manage the layer's memory itself, Windows 8+.)
            let layer = D2D1_LAYER_PARAMETERS {
                contentBounds: D2D_RECT_F {
                    left: -1e9,
                    top: -1e9,
                    right: 1e9,
                    bottom: 1e9,
                },
                opacity: view.opacity,
                maskTransform: Matrix3x2::identity(),
                ..Default::default()
            };
            t.PushLayer(&layer, None);
            // Scale about the centre on top of the window shift already in place.
            let mut shift = Matrix3x2::default();
            t.GetTransform(&mut shift);
            let about_centre = Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: view.x * (1.0 - scale),
                M32: view.y * (1.0 - scale),
            };
            t.SetTransform(&(about_centre * shift));
            let look = crate::render::look::style();
            let plate = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: rect.left - HOVER_PAD,
                    top: rect.top - 2.0,
                    right: rect.right + HOVER_PAD,
                    bottom: rect.bottom + 2.0,
                },
                radiusX: 10.0,
                radiusY: 10.0,
            };
            // The bar's fill is see-through in most looks (the blur makes it readable there);
            // with no blur here, give it at least a solid-ish base.
            let fill = D2D1_COLOR_F {
                a: look.fill.a.max(0.85),
                ..look.fill
            };
            self.brush.SetColor(&fill);
            t.FillRoundedRectangle(&plate, &self.brush);
            self.brush.SetColor(&look.outline);
            t.DrawRoundedRectangle(&plate, &self.brush, 1.0, None);
            let canvas = Canvas {
                dc: t,
                brush: &self.brush,
                fonts,
            };
            widget.draw(&canvas, rect);
            t.SetTransform(&shift);
            t.PopLayer();
        }
    }
}

impl Drop for Ghost {
    /// Window and GDI objects are plain handles we own: free them ourselves. (The Direct2D
    /// objects are COM objects and release themselves right after this.)
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Copy icon pixels into a bitmap of `target` (also used by the preview popup).
pub fn upload(target: &ID2D1DCRenderTarget, px: &Pixels) -> Result<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    unsafe {
        target.CreateBitmap(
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

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

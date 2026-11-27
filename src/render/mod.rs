//! GPU renderer: Direct3D 11 → DXGI swap chain → Direct2D drawing → Windows.UI.Composition.
//!
//! Why this stack: a normal window can't have smooth per-pixel transparency *and* GPU drawing.
//! A composition visual tree can. The chain is:
//!   1. Direct3D 11 device   = our handle to the GPU
//!   2. DXGI swap chain      = a pair of off-screen images (with alpha) we draw into
//!   3. Direct2D context     = the 2D drawing API (shapes, text, images) that draws into it
//!   4. Windows.UI.Composition = tells Windows' compositor (DWM) what the window shows:
//!
//! ```text
//! root ─┬─ backdrop: bar     (blur, rounded clip)  ← only for Acrylic / Mica
//!       ├─ backdrop: island  (same)
//!       └─ content           (our swap chain, on top)
//! ```
//!
//! Until 3.7 step 4 was DirectComposition, which can't show "what's behind the window". The
//! newer Windows.UI.Composition (same engine, WinRT API) can: its *host backdrop brush* is the
//! blur Windows' own acrylic uses (spike in 3.7: ~0.2 MB, documented; the undocumented
//! "accent policy" TranslucentTB uses ignored our window shape and blurred the whole strip).
//! The blur layers sit in the same tree as our drawing, so they always line up with it.

pub mod look;

use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionRoundedRectangleGeometry,
    CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::WinRT::Composition::{ICompositorDesktopInterop, ICompositorInterop};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::core::{BOOL, Interface, Result};
use windows_numerics::Vector2;

use crate::render::look::Blur;

/// The swap chain is created with this flag so it hands out a "ready for the next frame"
/// waitable object (see `Renderer::frame_waitable`). Every `ResizeBuffers` must repeat it.
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

pub struct Renderer {
    dc: ID2D1DeviceContext,
    swap_chain: IDXGISwapChain1,
    dpi: f32,
    /// Signalled when the swap chain can take another frame (about once per screen refresh
    /// while we're drawing). The frame loop waits on it instead of on a timer.
    waitable: HANDLE,
    /// The visual tree's root, sized to the window.
    root: ContainerVisual,
    /// Blur layers under the bar and the island, each clipped to a rounded rectangle.
    backdrops: [Backdrop; 2],
    /// The blur brushes: what's behind the window, and the wallpaper (`None` before Windows
    /// 11). Which one the layers show is `blur`.
    behind: CompositionBackdropBrush,
    wallpaper: Option<CompositionBackdropBrush>,
    blur: Option<Blur>,
    /// How strongly the blur layers show (fading between looks, 3.7b).
    blur_opacity: f32,
    // Not used after setup, but they must stay alive or the window goes blank.
    // (A leading `_` tells Rust "I know this field is never read".)
    _queue: windows::System::DispatcherQueueController,
    _compositor: Compositor,
    _target: DesktopWindowTarget,
}

/// One blur layer: a sprite showing the host backdrop, clipped to `shape`.
struct Backdrop {
    sprite: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
    /// Last placement (physical px: left, top, right, bottom, radius), to skip identical
    /// updates.
    last: Option<[f32; 5]>,
}

impl Renderer {
    /// `width`/`height` are physical pixels; `dpi` is the window's DPI (96 = 100% scaling).
    pub fn new(hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<Self> {
        unsafe {
            // 1) GPU device. Fall back to WARP (Microsoft's CPU renderer) if there's no usable
            //    GPU. Set KIRADOCK_FORCE_WARP=1 to test the fallback.
            let d3d = if std::env::var_os("KIRADOCK_FORCE_WARP").is_some() {
                create_d3d_device(None, D3D_DRIVER_TYPE_WARP)?
            } else {
                // On laptops with two GPUs, use the power-saving (integrated) one: a dock
                // must never wake the gaming GPU and drain the battery.
                let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
                let low_power: Option<IDXGIAdapter> = factory
                    .EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER)
                    .ok();
                match low_power {
                    // An explicit adapter requires driver type UNKNOWN (D3D11 rule).
                    Some(adapter) => create_d3d_device(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN),
                    None => create_d3d_device(None, D3D_DRIVER_TYPE_HARDWARE),
                }
                .or_else(|_| create_d3d_device(None, D3D_DRIVER_TYPE_WARP))?
            };
            // `cast()` asks a COM object for another of its interfaces (like a typed downcast).
            let dxgi_device: IDXGIDevice = d3d.cast()?;
            if cfg!(debug_assertions) {
                let desc = dxgi_device.GetAdapter()?.GetDesc()?;
                let name = String::from_utf16_lossy(&desc.Description);
                println!("GPU adapter: {}", name.trim_end_matches('\0'));
            }

            // 2) Swap chain made for composition, with premultiplied alpha = real transparency.
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                Flags: SWAP_FLAGS.0 as u32,
                ..Default::default()
            };
            let swap_chain = factory.CreateSwapChainForComposition(&dxgi_device, &desc, None)?;
            // At most one frame queued ahead of the screen: lowest latency, and the waitable
            // object then means "the previous frame is on screen, draw the next one".
            let swap_chain2: IDXGISwapChain2 = swap_chain.cast()?;
            swap_chain2.SetMaximumFrameLatency(1)?;
            let waitable = swap_chain2.GetFrameLatencyWaitableObject();

            // 3) Direct2D on the same GPU device.
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d_device = d2d_factory.CreateDevice(&dxgi_device)?;
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            // 4) Windows.UI.Composition. It needs a "dispatcher queue" on this thread (its way
            //    of running work on our message loop), and a window opt-in for the backdrop
            //    blur (documented, Windows 11; on older Windows the blur layers stay empty).
            let queue = CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })?;
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &on as *const BOOL as *const _,
                size_of::<BOOL>() as u32,
            );
            let compositor = Compositor::new()?;
            // `true` = above anything else drawn in the window (there's nothing else).
            let target = compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, true)?;
            let root = compositor.CreateContainerVisual()?;
            root.SetSize(Vector2 {
                X: width as f32,
                Y: height as f32,
            })?;
            let whole = Vector2 { X: 1.0, Y: 1.0 }; // "as big as my parent"
            // The blur brushes, each shared by both layers.
            let behind = compositor.CreateHostBackdropBrush()?;
            let wallpaper = compositor.TryCreateBlurredWallpaperBackdropBrush().ok();
            let make_backdrop = || -> Result<Backdrop> {
                let sprite = compositor.CreateSpriteVisual()?;
                sprite.SetRelativeSizeAdjustment(whole)?;
                let shape = compositor.CreateRoundedRectangleGeometry()?;
                sprite.SetClip(&compositor.CreateGeometricClipWithGeometry(&shape)?)?;
                sprite.SetIsVisible(false)?;
                root.Children()?.InsertAtTop(&sprite)?;
                Ok(Backdrop {
                    sprite,
                    shape,
                    last: None,
                })
            };
            let backdrops = [make_backdrop()?, make_backdrop()?];
            // Our drawing on top: the swap chain as a brush, pinned to the top-left and never
            // stretched (mid-resize the image and the visual can briefly differ in size).
            let surface = compositor
                .cast::<ICompositorInterop>()?
                .CreateCompositionSurfaceForSwapChain(&swap_chain)?;
            let content_brush = compositor.CreateSurfaceBrushWithSurface(&surface)?;
            content_brush.SetStretch(CompositionStretch::None)?;
            content_brush.SetHorizontalAlignmentRatio(0.0)?;
            content_brush.SetVerticalAlignmentRatio(0.0)?;
            let content = compositor.CreateSpriteVisual()?;
            content.SetRelativeSizeAdjustment(whole)?;
            content.SetBrush(&content_brush)?;
            root.Children()?.InsertAtTop(&content)?;
            target.SetRoot(&root)?;

            let renderer = Self {
                dc,
                swap_chain,
                dpi,
                waitable,
                root,
                backdrops,
                behind,
                wallpaper,
                blur: None,
                blur_opacity: 1.0,
                _queue: queue,
                _compositor: compositor,
                _target: target,
            };
            renderer.bind_back_buffer()?;
            Ok(renderer)
        }
    }

    /// Handle that is signalled when it's time to draw the next frame. Wait on it (once per
    /// frame) before drawing; see the frame loop in app/frame.rs.
    pub fn frame_waitable(&self) -> HANDLE {
        self.waitable
    }

    /// Point Direct2D at the swap chain's back buffer. Needed after creation and every resize.
    fn bind_back_buffer(&self) -> Result<()> {
        unsafe {
            let surface: IDXGISurface = self.swap_chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: self.dpi,
                dpiY: self.dpi,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = self
                .dc
                .CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
            self.dc.SetTarget(&bitmap);
            // With the DPI set, all drawing coordinates are in logical pixels ("DIPs"):
            // a 64-unit-tall bar is 64 px at 100% scaling and 80 px at 125%, automatically.
            self.dc.SetDpi(self.dpi, self.dpi);
        }
        Ok(())
    }

    /// Resize the drawing surface (physical pixels), e.g. after a DPI change.
    pub fn resize(&mut self, width: u32, height: u32, dpi: f32) -> Result<()> {
        unsafe {
            // The back buffer can't be resized while Direct2D still points at it.
            self.dc.SetTarget(None);
            self.swap_chain
                .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, SWAP_FLAGS)?;
        }
        self.root.SetSize(Vector2 {
            X: width as f32,
            Y: height as f32,
        })?;
        self.dpi = dpi;
        // Positions were in the old pixels: place the blur layers again next frame.
        self.backdrops.iter_mut().for_each(|b| b.last = None);
        self.bind_back_buffer()
    }

    /// Surface size in logical pixels (physical size scaled by the DPI).
    pub fn size(&self) -> D2D_SIZE_F {
        unsafe { self.dc.GetSize() }
    }

    /// Can this Windows draw `blur`? (The wallpaper blur needs Windows 11.)
    pub fn supports(&self, blur: Blur) -> bool {
        blur == Blur::Behind || self.wallpaper.is_some()
    }

    /// Place the blur layers: which blur (`None` = no blur) and how strongly (0..1), and one
    /// rounded rectangle per layer (logical px, window coordinates; `None` = hide that layer).
    /// Only changes are passed on to the compositor.
    pub fn set_backdrops(
        &mut self,
        blur: Option<Blur>,
        opacity: f32,
        shapes: [Option<D2D_RECT_F>; 2],
        radius: f32,
    ) -> Result<()> {
        let blur = blur.filter(|_| opacity > 0.0);
        let brush = match blur {
            Some(Blur::Behind) => Some(&self.behind),
            Some(Blur::Wallpaper) => self.wallpaper.as_ref(),
            None => None,
        };
        // SetBrush wants the general brush type: `cast` = "use it as its base class".
        let brush: Option<CompositionBrush> = brush.map(|b| b.cast()).transpose()?;
        let shapes = if brush.is_some() {
            shapes
        } else {
            [None, None]
        };
        if blur != self.blur {
            self.blur = blur;
            for backdrop in &self.backdrops {
                backdrop.sprite.SetBrush(brush.as_ref())?;
            }
        }
        if opacity != self.blur_opacity {
            self.blur_opacity = opacity;
            for backdrop in &self.backdrops {
                backdrop.sprite.SetOpacity(opacity)?;
            }
        }
        let k = self.dpi / 96.0; // composition works in physical pixels
        for (backdrop, shape) in self.backdrops.iter_mut().zip(shapes) {
            let place =
                shape.map(|r| [r.left * k, r.top * k, r.right * k, r.bottom * k, radius * k]);
            if place == backdrop.last {
                continue;
            }
            backdrop.last = place;
            backdrop.sprite.SetIsVisible(place.is_some())?;
            if let Some([left, top, right, bottom, radius]) = place {
                let geometry = &backdrop.shape;
                geometry.SetOffset(Vector2 { X: left, Y: top })?;
                geometry.SetSize(Vector2 {
                    X: right - left,
                    Y: bottom - top,
                })?;
                geometry.SetCornerRadius(Vector2 {
                    X: radius,
                    Y: radius,
                })?;
            }
        }
        Ok(())
    }

    /// Draw one frame with `paint`, which gets the Direct2D context and the surface size in
    /// logical pixels. The surface starts fully transparent.
    ///
    /// `impl FnOnce(...)` = "any closure with this signature"; a closure is an inline function
    /// that can use variables from where it was written.
    pub fn draw_with(
        &self,
        paint: impl FnOnce(&ID2D1DeviceContext, D2D_SIZE_F) -> Result<()>,
    ) -> Result<()> {
        unsafe {
            let size = self.dc.GetSize();
            self.dc.BeginDraw();
            self.dc.Clear(Some(&rgba(0x000000, 0.0)));
            let painted = paint(&self.dc, size);
            // Always end the frame, even if painting failed, then report the first error.
            let ended = self.dc.EndDraw(None, None);
            painted?;
            ended?;
            // Show the frame. `1` = wait for the monitor's next refresh (no tearing).
            self.swap_chain.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}

impl Drop for Renderer {
    /// The waitable object is a plain Windows handle we own, so close it ourselves (the COM
    /// objects release themselves).
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.waitable);
        }
    }
}

fn create_d3d_device(
    adapter: Option<&IDXGIAdapter>,
    driver: D3D_DRIVER_TYPE,
) -> Result<ID3D11Device> {
    let mut device = None;
    unsafe {
        D3D11CreateDevice(
            adapter, // None = default graphics adapter
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, // required for Direct2D interop
            None,                             // accept any feature level
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    // `Option` → value; D3D11CreateDevice succeeded, so the device is always there.
    Ok(device.expect("D3D11CreateDevice returned no device"))
}

/// A soft dark glow behind light content, so white text and glyphs stay readable when a
/// see-through look sits over a white page (user, 3.8). Like the shadow under desktop icon
/// labels; our own recipe: Direct2D's built-in shadow effect.
///
/// How: `begin` points drawing at a *command list* (a recording of drawing commands) instead
/// of the screen. `finish` points it back, then plays the recording twice — once through the
/// shadow effect (blurred, dark), once as it is on top. If painting fails in between, `Drop`
/// still points drawing back at the screen, so a failed frame can't leave the dock drawing
/// into a recording forever.
pub struct Halo {
    dc: ID2D1DeviceContext,
    /// What we were drawing to before (the swap chain's bitmap); `None` once put back.
    target: Option<ID2D1Image>,
    list: ID2D1CommandList,
    strength: f32,
}

/// Blur radius of the glow (standard deviation, logical px) and its darkness at full strength.
const HALO_BLUR: f32 = 1.5;
const HALO_ALPHA: f32 = 0.85;

impl Halo {
    /// Start recording. `strength` 0..1 (0 = no halo: returns `None`, draw straight away).
    pub fn begin(dc: &ID2D1DeviceContext, strength: f32) -> Result<Option<Halo>> {
        if strength < 0.01 {
            return Ok(None);
        }
        unsafe {
            let target = dc.GetTarget()?;
            let list = dc.CreateCommandList()?;
            dc.SetTarget(&list);
            Ok(Some(Halo {
                dc: dc.clone(), // a COM clone: one more reference to the same object
                target: Some(target),
                list,
                strength,
            }))
        }
    }

    /// Stop recording and draw: glow first, content on top.
    pub fn finish(mut self) -> Result<()> {
        let dc = self.dc.clone();
        unsafe {
            if let Some(target) = self.target.take() {
                dc.SetTarget(&target);
            }
            self.list.Close()?;
            let shadow = dc.CreateEffect(&CLSID_D2D1Shadow)?;
            shadow.SetInput(0, &self.list, true);
            shadow.SetValue(
                D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &HALO_BLUR.to_le_bytes(),
            )?;
            let colour: Vec<u8> = [0.0f32, 0.0, 0.0, HALO_ALPHA * self.strength]
                .iter()
                .flat_map(|c| c.to_le_bytes())
                .collect();
            shadow.SetValue(
                D2D1_SHADOW_PROP_COLOR.0 as u32,
                D2D1_PROPERTY_TYPE_VECTOR4,
                &colour,
            )?;
            let glow = shadow.GetOutput()?;
            let draw = |image: &ID2D1Image| {
                dc.DrawImage(
                    image,
                    None,
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
            };
            draw(&glow);
            draw(&self.list.cast()?);
        }
        Ok(())
    }
}

impl Drop for Halo {
    fn drop(&mut self) {
        if let Some(target) = self.target.take() {
            unsafe { self.dc.SetTarget(&target) };
        }
    }
}

/// Colour from 0xRRGGBB plus alpha (0.0 = invisible, 1.0 = solid).
pub fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

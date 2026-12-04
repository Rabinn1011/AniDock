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

pub mod cache;
pub mod ink;
pub mod look;
pub mod outline;
pub mod surface;

use std::cell::Cell;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{
    CompositionBackdropBrush, CompositionBrush, CompositionRoundedRectangleGeometry,
    CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObjectEx;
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
    /// The frame loop's wait on `waitable` succeeded and no frame has used it yet (see
    /// `frame_ready` / `take_frame_slot`).
    slot: Cell<bool>,
    /// The visual tree's root, sized to the window.
    root: ContainerVisual,
    /// Blur layers under the bar, the status island and the left island (6.7b), each clipped
    /// to a rounded rectangle.
    backdrops: [Backdrop; 3],
    /// The blur brushes: what's behind the window, and the wallpaper (`None` before Windows
    /// 11). Which one the layers show is `blur`.
    behind: CompositionBackdropBrush,
    wallpaper: Option<CompositionBackdropBrush>,
    blur: Option<Blur>,
    /// How strongly the blur layers show (fading between looks, 3.7b).
    blur_opacity: f32,
    /// The GPU device and the Direct2D device on it, kept so a second window (the top bar, 8.0a)
    /// draws with the same ones. It must be the same Direct2D device: our caches (pictures, the
    /// screentone brush, sprites) are shared between the windows, and Direct2D refuses to mix
    /// objects from two devices ("must be created from the same factory instance" — every dock
    /// frame failed when the top bar had its own).
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    // Not used after setup, but they must stay alive or the window goes blank.
    // (A leading `_` tells Rust "I know this field is never read".) A sibling renderer has no
    // queue of its own: one per thread, and the first renderer's serves both.
    _queue: Option<windows::System::DispatcherQueueController>,
    compositor: Compositor,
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
    ///
    /// `device`: the GPU device if one is being made already (`start_device`); `None` = make
    /// it here.
    pub fn new(
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: f32,
        device: Option<PendingDevice>,
    ) -> Result<Self> {
        // 1) GPU device: made on a background thread while startup went on, or here.
        let made = device.and_then(PendingDevice::take);
        let d3d = match made {
            Some(device) => device,
            None => unsafe { gpu_device()? },
        };
        // Windows.UI.Composition needs a "dispatcher queue" on this thread (its way of running
        // work on our message loop).
        let queue = unsafe {
            CreateDispatcherQueueController(DispatcherQueueOptions {
                dwSize: size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_STA,
            })?
        };
        Self::build(
            hwnd,
            width,
            height,
            dpi,
            d3d,
            None,
            Compositor::new()?,
            Some(queue),
        )
    }

    /// A renderer for another window of ours (the top bar, 8.0a) on the same GPU device and
    /// compositor: no second device to make (that took ~0.5 s with the NVIDIA driver) and no
    /// second copy of the driver's per-device memory.
    pub fn sibling(&self, hwnd: HWND, width: u32, height: u32, dpi: f32) -> Result<Self> {
        Self::build(
            hwnd,
            width,
            height,
            dpi,
            self.d3d.clone(),
            Some(self.d2d.clone()),
            self.compositor.clone(),
            None,
        )
    }

    /// Swap chain, Direct2D and the visual tree for `hwnd`, on `d3d` (and `d2d`, if given: a
    /// sibling's) and `compositor`.
    #[allow(clippy::too_many_arguments)]
    fn build(
        hwnd: HWND,
        width: u32,
        height: u32,
        dpi: f32,
        d3d: ID3D11Device,
        d2d: Option<ID2D1Device>,
        compositor: Compositor,
        queue: Option<windows::System::DispatcherQueueController>,
    ) -> Result<Self> {
        unsafe {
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

            // 3) Direct2D on the same GPU device (a sibling: on the first renderer's Direct2D
            //    device — one device, a drawing context per window).
            let d2d_device = match d2d {
                Some(device) => device,
                None => {
                    let d2d_factory: ID2D1Factory1 =
                        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                    d2d_factory.CreateDevice(&dxgi_device)?
                }
            };
            let dc = d2d_device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;

            // 4) Windows.UI.Composition, with a window opt-in for the backdrop blur
            //    (documented, Windows 11; on older Windows the blur layers stay empty).
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                &on as *const BOOL as *const _,
                size_of::<BOOL>() as u32,
            );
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
            let backdrops = [make_backdrop()?, make_backdrop()?, make_backdrop()?];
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
                slot: Cell::new(false),
                root,
                backdrops,
                behind,
                wallpaper,
                blur: None,
                blur_opacity: 1.0,
                d3d,
                d2d: d2d_device,
                _queue: queue,
                compositor,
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

    /// The frame loop's wait on `frame_waitable` came back "ready" (or timed out, see the
    /// loop's safety net): the next `draw_with` goes ahead without waiting again.
    pub fn frame_ready(&self) {
        self.slot.set(true);
    }

    /// Make sure this frame has its "ready" signal before it's drawn (6.0a bug hunt).
    ///
    /// The waitable is a counter: +1 each time the swap chain can take a frame, −1 per wait.
    /// Every Present must be matched by exactly one wait. Frames drawn from a timer while a
    /// right-click menu is open (`settle_for_menu`: the menu runs its own message loop) used
    /// to skip the wait — each one left an extra signal behind, *for good*. From then on the
    /// loop's wait returned at once, frames piled up, and Present blocked until the screen's
    /// refresh — on this Intel driver by spinning: ~16 ms of CPU per frame, 10–13% of all
    /// cores while hovering (user, 2026-11-28: right-click a widget, close the menu, hover).
    /// The longer the dock ran, the more menus, the more likely.
    ///
    /// So: wait here if the loop didn't (up to one refresh-and-a-bit; on timeout draw anyway),
    /// then drop any extra signals — that heals a counter that is already off.
    fn take_frame_slot(&self) {
        unsafe {
            if !self.slot.replace(false) {
                WaitForSingleObjectEx(self.waitable, 50, false);
            }
            // With at most one frame queued, nothing else can be signalled right now: any
            // signal still there is left over from an unmatched frame.
            while WaitForSingleObjectEx(self.waitable, 0, false) == WAIT_OBJECT_0 {}
        }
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

    /// Slide everything we show (drawing and blur layers) `down` physical pixels below where it
    /// belongs, over `ms` milliseconds (7.1b: the dock sliding away and back). Windows' compositor
    /// runs the animation itself, so it costs us no frames; a new slide starts from wherever the
    /// previous one has got to. `ms` = 0 jumps there at once.
    pub fn slide(&self, down: f32, ms: u32, easing: [f32; 4]) -> Result<()> {
        const PROPERTY: &str = "Offset.Y";
        if ms == 0 {
            self.root.StopAnimation(&PROPERTY.into())?;
            return self.root.SetOffset(windows_numerics::Vector3 {
                X: 0.0,
                Y: down,
                Z: 0.0,
            });
        }
        let [x1, y1, x2, y2] = easing; // a CSS-style cubic-bezier curve
        let curve = self
            .compositor
            .CreateCubicBezierEasingFunction(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 })?;
        let animation = self.compositor.CreateScalarKeyFrameAnimation()?;
        // Only an end key frame: the animation starts from the current value.
        animation.InsertKeyFrameWithEasingFunction(1.0, down, &curve)?;
        // TimeSpan counts in 100 ns ticks.
        animation.SetDuration(windows::Foundation::TimeSpan {
            Duration: ms as i64 * 10_000,
        })?;
        self.root.StartAnimation(&PROPERTY.into(), &animation)
    }

    /// Give back the memory the drawing stack kept from busy moments (fix after 8.5, user: 40 MB
    /// in Task Manager after a day of use, 6 MB of it actually touched while idle).
    ///
    /// Direct2D keeps caches (glyphs, gradients, scratch textures) and the GPU driver keeps the
    /// upload buffers it grew to for the busiest frame — 13 MB of "write-combined" memory in the
    /// user's dock. Both are documented as "free this when you go quiet": `ClearResources(0)` =
    /// drop every cache entry, `Trim` = let the driver shrink its buffers (after `ClearState`,
    /// as its docs ask). One call covers the top bar too (same devices). The next frame builds
    /// back only what it needs. Call it when nothing has moved for a while, never per frame.
    pub fn trim(&self) {
        unsafe {
            self.d2d.ClearResources(0);
            if let Ok(context) = self.d3d.GetImmediateContext() {
                context.ClearState();
            }
            if let Ok(dxgi) = self.d3d.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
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
        shapes: [Option<D2D_RECT_F>; 3],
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
            [None, None, None]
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
            // A bar narrower than its corners (the left island growing in): rounder corners.
            let place = shape.map(|r| {
                let radius = radius.min((r.right - r.left) / 2.0).max(0.0);
                [r.left * k, r.top * k, r.right * k, r.bottom * k, radius * k]
            });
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
        self.take_frame_slot();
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

/// The GPU device, being made on a background thread (budget check, 2026-12-01: making it
/// took ~510 ms on the dev laptop — mostly NVIDIA's driver loading into the process — and
/// cold start waited for it; now the rest of startup runs meanwhile).
pub struct PendingDevice(std::thread::JoinHandle<Option<SendDevice>>);

/// A device handed from that thread to the UI thread.
struct SendDevice(ID3D11Device);
// SAFETY: a Direct3D 11 device made without D3D11_CREATE_DEVICE_SINGLETHREADED is
// free-threaded: any thread may use it. (Rust can't know that about a COM pointer, so we say
// it: `unsafe impl` = "I checked this".)
unsafe impl Send for SendDevice {}

impl PendingDevice {
    /// Wait for it. `None` if making it failed (the renderer then tries again itself).
    fn take(self) -> Option<ID3D11Device> {
        self.0.join().ok().flatten().map(|d| d.0)
    }
}

/// Start making the GPU device on another thread (call first thing; `Renderer::new` takes it).
pub fn start_device() -> Option<PendingDevice> {
    std::thread::Builder::new()
        .name("gpu device".into())
        .spawn(|| unsafe { gpu_device() }.ok().map(SendDevice))
        .ok()
        .map(PendingDevice)
}

/// The GPU device. Falls back to WARP (Microsoft's CPU renderer) if there's no usable GPU.
/// Set <ENV>_FORCE_WARP=1 to test the fallback.
unsafe fn gpu_device() -> Result<ID3D11Device> {
    if std::env::var_os(crate::brand::env("FORCE_WARP")).is_some() {
        return create_d3d_device(None, D3D_DRIVER_TYPE_WARP);
    }
    // On laptops with two GPUs, use the power-saving (integrated) one: a dock must never wake
    // the gaming GPU and drain the battery.
    let factory: IDXGIFactory6 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))? };
    let low_power: Option<IDXGIAdapter> =
        unsafe { factory.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_MINIMUM_POWER) }.ok();
    match low_power {
        // An explicit adapter requires driver type UNKNOWN (D3D11 rule).
        Some(adapter) => create_d3d_device(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN),
        None => create_d3d_device(None, D3D_DRIVER_TYPE_HARDWARE),
    }
    .or_else(|_| create_d3d_device(None, D3D_DRIVER_TYPE_WARP))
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

/// Colour from 0xRRGGBB plus alpha (0.0 = invisible, 1.0 = solid).
/// A transform scaling by (`sx`, `sy`) about the point (`x`, `y`): move it to the origin,
/// scale, move back.
pub fn scale_about(sx: f32, sy: f32, x: f32, y: f32) -> windows_numerics::Matrix3x2 {
    windows_numerics::Matrix3x2 {
        M11: sx,
        M12: 0.0,
        M21: 0.0,
        M22: sy,
        M31: x * (1.0 - sx),
        M32: y * (1.0 - sy),
    }
}

pub fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

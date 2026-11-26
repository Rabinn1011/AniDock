//! GPU renderer: Direct3D 11 → DXGI swap chain → Direct2D drawing → DirectComposition.
//!
//! Why this stack: a normal window can't have smooth per-pixel transparency *and* GPU drawing.
//! DirectComposition can. The chain is:
//!   1. Direct3D 11 device   = our handle to the GPU
//!   2. DXGI swap chain      = a pair of off-screen images (with alpha) we draw into
//!   3. Direct2D context     = the 2D drawing API (shapes, text, images) that draws into it
//!   4. DirectComposition    = tells Windows' compositor (DWM) "show this image as the window"

use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};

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
    // Not used after setup, but they must stay alive or the window goes blank.
    // (A leading `_` tells Rust "I know this field is never read".)
    _dcomp_device: IDCompositionDevice,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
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

            // 4) DirectComposition: window ← target ← visual ← swap chain.
            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)?;
            let target = dcomp_device.CreateTargetForHwnd(hwnd, true)?;
            let visual = dcomp_device.CreateVisual()?;
            visual.SetContent(&swap_chain)?;
            target.SetRoot(&visual)?;
            dcomp_device.Commit()?;

            let renderer = Self {
                dc,
                swap_chain,
                dpi,
                waitable,
                _dcomp_device: dcomp_device,
                _target: target,
                _visual: visual,
            };
            renderer.bind_back_buffer()?;
            Ok(renderer)
        }
    }

    /// Handle that is signalled when it's time to draw the next frame. Wait on it (once per
    /// frame) before drawing; see the frame loop in main.rs.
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
        self.dpi = dpi;
        self.bind_back_buffer()
    }

    /// Surface size in logical pixels (physical size scaled by the DPI).
    pub fn size(&self) -> D2D_SIZE_F {
        unsafe { self.dc.GetSize() }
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

/// Colour from 0xRRGGBB plus alpha (0.0 = invisible, 1.0 = solid).
pub fn rgba(hex: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a,
    }
}

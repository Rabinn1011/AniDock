//! The popup's drawing surface: a CPU bitmap Direct2D draws into, handed to a
//! layered window (see mod.rs for why not the GPU).

use super::*;

impl Surface {
    pub(super) fn new(width: i32, height: i32, dpi: u32) -> Result<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    biHeight: -height, // top row first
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
            // From here on `Drop` cleans up the GDI objects, even if a Direct2D step fails.
            let make = || -> Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
                let factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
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
                let rect = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                target.BindDC(dc, &rect)?;
                // ClearType needs an opaque background to blend against; we're see-through.
                target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
                let brush = target.CreateSolidColorBrush(&rgba(0xFFFFFF, 1.0), None)?;
                Ok((target, brush))
            };
            match make() {
                Ok((target, brush)) => Ok(Self {
                    dc,
                    dib,
                    old,
                    target,
                    brush,
                    icon: None,
                    width,
                    height,
                }),
                Err(e) => {
                    SelectObject(dc, old);
                    let _ = DeleteObject(dib.into());
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.dib.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

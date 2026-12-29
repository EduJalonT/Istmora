//! Lienzo Direct2D sobre un DIB (sirve para ventanas por capas y normales) e iconos.
use std::collections::HashMap;
use std::rc::Rc;
use windows::core::*;
use windows::Foundation::Numerics::Matrix3x2;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub type Color = D2D1_COLOR_F;

pub const fn rgba(hex: u32, a: f32) -> Color {
    Color {
        r: ((hex >> 16) & 255) as f32 / 255.0,
        g: ((hex >> 8) & 255) as f32 / 255.0,
        b: (hex & 255) as f32 / 255.0,
        a,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn r(x: f32, y: f32, w: f32, h: f32) -> R {
    R { x, y, w, h }
}

impl R {
    pub fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> R {
        r(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}

fn pt(x: f32, y: f32) -> D2D_POINT_2F {
    D2D_POINT_2F { x, y }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas {
    rt: ID2D1DCRenderTarget,
    dw: IDWriteFactory,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
    brush: ID2D1SolidColorBrush,
    bitmaps: HashMap<(usize, usize), (Rc<Image>, ID2D1Bitmap)>,
    formats: HashMap<(u32, u32), IDWriteTextFormat>,
    glyphs: PCWSTR,
}

impl Canvas {
    pub fn new() -> Result<Canvas> {
        unsafe {
            let f: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let rt = f.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                // Por software: el resultado va a un DIB, así se evita releer de la GPU.
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                ..Default::default()
            })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            // La fuente de iconos de Windows 11; en Windows 10 se llama de otra forma.
            let mut fonts = None;
            let _ = dw.GetSystemFontCollection(&mut fonts, false);
            let (mut n, mut found) = (0, BOOL(0));
            if let Some(c) = fonts {
                let _ = c.FindFamilyName(w!("Segoe Fluent Icons"), &mut n, &mut found);
            }
            let glyphs = if found.as_bool() { w!("Segoe Fluent Icons") } else { w!("Segoe MDL2 Assets") };
            let brush = rt.CreateSolidColorBrush(&rgba(0, 1.0), None)?;
            Ok(Canvas {
                rt,
                dw,
                dc: CreateCompatibleDC(None),
                bmp: HBITMAP::default(),
                old: HGDIOBJ::default(),
                w: 0,
                h: 0,
                scale: 1.0,
                brush,
                bitmaps: HashMap::new(),
                formats: HashMap::new(),
                glyphs,
            })
        }
    }

    pub fn resize(&mut self, w: i32, h: i32, scale: f32) {
        self.scale = scale;
        if (w, h) == (self.w, self.h) {
            return;
        }
        unsafe {
            self.free_bmp();
            let bi = bitmap_info(w, h);
            let mut bits = std::ptr::null_mut();
            self.bmp = CreateDIBSection(self.dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
            self.old = SelectObject(self.dc, self.bmp);
        }
        self.w = w;
        self.h = h;
    }

    unsafe fn free_bmp(&mut self) {
        if !self.bmp.is_invalid() {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bmp);
            self.bmp = HBITMAP::default();
        }
    }

    pub fn begin(&mut self, clear: Color) {
        unsafe {
            let _ = self.rt.BindDC(self.dc, &RECT { left: 0, top: 0, right: self.w, bottom: self.h });
            self.rt.SetDpi(96.0 * self.scale, 96.0 * self.scale);
            self.rt.BeginDraw();
            self.rt.SetTransform(&Matrix3x2::identity());
            self.rt.Clear(Some(&clear));
        }
    }

    pub fn end(&mut self) {
        unsafe {
            let _ = self.rt.EndDraw(None, None);
        }
        // Evita acumular bitmaps de iconos que ya no se usan.
        if self.bitmaps.len() > 400 {
            self.bitmaps.clear();
        }
    }

    pub fn present_layered(&self, hwnd: HWND, x: i32, y: i32) {
        unsafe {
            let _ = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&POINT { x, y }),
                Some(&SIZE { cx: self.w, cy: self.h }),
                self.dc,
                Some(&POINT::default()),
                COLORREF(0),
                Some(&BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                }),
                ULW_ALPHA,
            );
        }
    }

    pub fn blit(&self, dc: HDC) {
        unsafe {
            let _ = BitBlt(dc, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
        }
    }

    fn set(&self, c: Color) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn rr(&self, q: R, rad: f32, c: Color) {
        let b = self.set(c);
        unsafe {
            self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: q.d2d(), radiusX: rad, radiusY: rad }, b)
        }
    }

    pub fn rr_line(&self, q: R, rad: f32, c: Color, w: f32) {
        let b = self.set(c);
        unsafe {
            self.rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: q.d2d(), radiusX: rad, radiusY: rad },
                b,
                w,
                None,
            )
        }
    }

    pub fn rr_grad(&self, q: R, rad: f32, top: Color, bottom: Color) {
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP { position: 0.0, color: top },
                D2D1_GRADIENT_STOP { position: 1.0, color: bottom },
            ];
            let Ok(sc) = self.rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
            else {
                return;
            };
            let p = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: pt(q.x, q.y),
                endPoint: pt(q.x, q.y + q.h),
            };
            if let Ok(b) = self.rt.CreateLinearGradientBrush(&p, None, &sc) {
                self.rt
                    .FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: q.d2d(), radiusX: rad, radiusY: rad }, &b);
            }
        }
    }

    pub fn poly(&self, p: &[(f32, f32)], c: Color) {
        let b = self.set(c);
        unsafe {
            let Ok(g) = self.rt.GetFactory().and_then(|f| f.CreatePathGeometry()) else { return };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(pt(p[0].0, p[0].1), D2D1_FIGURE_BEGIN_FILLED);
            let rest: Vec<_> = p[1..].iter().map(|q| pt(q.0, q.1)).collect();
            s.AddLines(&rest);
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            if s.Close().is_ok() {
                self.rt.FillGeometry(&g, b, None);
            }
        }
    }

    pub fn circle(&self, x: f32, y: f32, rad: f32, c: Color) {
        let b = self.set(c);
        unsafe { self.rt.FillEllipse(&D2D1_ELLIPSE { point: pt(x, y), radiusX: rad, radiusY: rad }, b) }
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: Color, w: f32) {
        let b = self.set(c);
        unsafe { self.rt.DrawLine(pt(x0, y0), pt(x1, y1), b, w, None) }
    }

    pub fn clip(&self, q: R) {
        unsafe { self.rt.PushAxisAlignedClip(&q.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) }
    }

    pub fn unclip(&self) {
        unsafe { self.rt.PopAxisAlignedClip() }
    }

    /// Dibuja un icono de la fuente de Windows centrado en `q`.
    pub fn glyph(&mut self, g: char, q: R, size: f32, c: Color) {
        self.draw_text(&g.to_string(), q, size, 2, Align::Center, c);
    }

    /// `style`: 0 normal, 1 seminegrita, 2 fuente de iconos.
    fn format(&mut self, size: f32, style: u32) -> Option<IDWriteTextFormat> {
        let bold = style == 1;
        let key = ((size * 4.0) as u32, style);
        if let Some(f) = self.formats.get(&key) {
            return Some(f.clone());
        }
        // Con el dock ampliándose hay muchos tamaños: se acota la caché.
        if self.formats.len() > 200 {
            self.formats.clear();
        }
        unsafe {
            let f = self
                .dw
                .CreateTextFormat(
                    if style == 2 { self.glyphs } else { w!("Segoe UI") },
                    None,
                    if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size.max(1.0),
                    w!("es"),
                )
                .ok()?;
            let _ = f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let _ = f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            if let Ok(sign) = self.dw.CreateEllipsisTrimmingSign(&f) {
                let _ = f.SetTrimming(
                    &DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 },
                    &sign,
                );
            }
            self.formats.insert(key, f.clone());
            Some(f)
        }
    }

    pub fn text(&mut self, s: &str, q: R, size: f32, bold: bool, al: Align, c: Color) {
        self.draw_text(s, q, size, bold as u32, al, c);
    }

    fn draw_text(&mut self, s: &str, q: R, size: f32, style: u32, al: Align, c: Color) {
        let Some(f) = self.format(size, style) else { return };
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let _ = f.SetTextAlignment(match al {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let b = self.set(c);
            self.rt.DrawText(&ws, &f, &q.d2d(), b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
    }

    pub fn text_width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let Some(f) = self.format(size, bold as u32) else { return 0.0 };
        let ws: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&ws, &f, 4000.0, 100.0) else { return 0.0 };
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = l.GetMetrics(&mut m);
            m.widthIncludingTrailingWhitespace
        }
    }

    /// Dibuja la imagen encajada en `q`, recortada con esquinas de radio `rad`.
    pub fn image(&mut self, im: &Rc<Image>, q: R, rad: f32, alpha: f32) {
        let need = (q.w.max(q.h) * self.scale) as u32;
        let idx = im.mips.iter().rposition(|m| m.w.max(m.h) >= need).unwrap_or(0);
        let key = (Rc::as_ptr(im) as usize, idx);
        let m = &im.mips[idx];
        if !self.bitmaps.contains_key(&key) {
            let props = D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
            };
            let Ok(b) = (unsafe {
                self.rt.CreateBitmap(
                    D2D_SIZE_U { width: m.w, height: m.h },
                    Some(m.px.as_ptr() as *const _),
                    m.w * 4,
                    &props,
                )
            }) else {
                return;
            };
            // Se guarda también el Rc: así la dirección usada como clave no se reutiliza.
            self.bitmaps.insert(key, (im.clone(), b));
        }
        let b = &self.bitmaps[&key].1;
        let k = (q.w / m.w as f32).min(q.h / m.h as f32);
        let (w, h) = (m.w as f32 * k, m.h as f32 * k);
        let d = r(q.x + (q.w - w) / 2.0, q.y + (q.h - h) / 2.0, w, h);
        unsafe {
            if rad <= 0.0 {
                self.rt.DrawBitmap(b, Some(&d.d2d()), alpha, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
                return;
            }
            let bp = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            let pp = D2D1_BRUSH_PROPERTIES {
                opacity: alpha,
                transform: Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: d.x, M32: d.y },
            };
            if let Ok(br) = self.rt.CreateBitmapBrush(b, Some(&bp), Some(&pp)) {
                self.rt
                    .FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: d.d2d(), radiusX: rad, radiusY: rad }, &br);
            }
        }
    }
}

impl Canvas {
    /// Llena `q` con la imagen muy ampliada desde su copia más pequeña: queda difuminada.
    pub fn backdrop(&self, im: &Image, q: R) {
        let Some(m) = im.mips.last() else { return };
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        let k = (q.w / m.w as f32).max(q.h / m.h as f32);
        let (w, h) = (m.w as f32 * k, m.h as f32 * k);
        let d = r(q.x + (q.w - w) / 2.0, q.y + (q.h - h) / 2.0, w, h);
        unsafe {
            if let Ok(b) = self.rt.CreateBitmap(D2D_SIZE_U { width: m.w, height: m.h }, Some(m.px.as_ptr() as *const _), m.w * 4, &props) {
                self.rt.DrawBitmap(&b, Some(&d.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            self.free_bmp();
            let _ = DeleteDC(self.dc);
        }
    }
}

fn bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

// ---------------------------------------------------------------- iconos

pub struct Mip {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>, // BGRA premultiplicado
}

pub struct Image {
    pub mips: Vec<Mip>, // de mayor a menor
}

impl Image {
    fn new(w: u32, h: u32, mut px: Vec<u8>, crop: bool) -> Option<Image> {
        if w == 0 || h == 0 {
            return None;
        }
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        // Si algún canal supera al alfa, no venía premultiplicado.
        if px.chunks_exact(4).any(|p| p[0].max(p[1]).max(p[2]) as u16 > p[3] as u16 + 1) {
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                for c in &mut p[..3] {
                    *c = (*c as u32 * a / 255) as u8;
                }
            }
        }
        let (mut w, mut h) = (w, h);
        if crop {
            // Muchos iconos pequeños llegan centrados en un lienzo de 256: se recorta el borde.
            let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
            for y in 0..h {
                for x in 0..w {
                    if px[((y * w + x) * 4 + 3) as usize] > 12 {
                        x0 = x0.min(x);
                        x1 = x1.max(x + 1);
                        y0 = y0.min(y);
                        y1 = y1.max(y + 1);
                    }
                }
            }
            if x1 <= x0 || y1 <= y0 {
                return None;
            }
            let side = (x1 - x0).max(y1 - y0);
            let (ox, oy) = ((side - (x1 - x0)) / 2, (side - (y1 - y0)) / 2);
            let mut out = vec![0u8; (side * side * 4) as usize];
            for y in y0..y1 {
                let n = ((x1 - x0) * 4) as usize;
                let s = ((y * w + x0) * 4) as usize;
                let d = (((y - y0 + oy) * side + ox) * 4) as usize;
                out[d..d + n].copy_from_slice(&px[s..s + n]);
            }
            px = out;
            w = side;
            h = side;
        }
        let mut mips = vec![Mip { w, h, px }];
        while mips.last().unwrap().w.min(mips.last().unwrap().h) > 32 {
            let m = mips.last().unwrap();
            let (nw, nh) = (m.w / 2, m.h / 2);
            let mut o = Vec::with_capacity((nw * nh * 4) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let i = ((y * 2 * m.w + x * 2) * 4) as usize;
                    let j = i + (m.w * 4) as usize;
                    for c in 0..4 {
                        let s = m.px[i + c] as u32 + m.px[i + 4 + c] as u32 + m.px[j + c] as u32 + m.px[j + 4 + c] as u32;
                        o.push((s / 4) as u8);
                    }
                }
            }
            mips.push(Mip { w: nw, h: nh, px: o });
        }
        Some(Image { mips })
    }

    unsafe fn from_hbitmap(b: HBITMAP, crop: bool) -> Option<Image> {
        let mut bm = BITMAP::default();
        GetObjectW(b, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth, bm.bmHeight.abs());
        if w <= 0 || h <= 0 {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let mut bi = bitmap_info(w, h);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 { None } else { Image::new(w as u32, h as u32, px, crop) }
    }

    /// Papelera nativa de Windows, vacía o llena.
    pub fn recycle_bin(full: bool) -> Option<Image> {
        unsafe {
            let mut i = SHSTOCKICONINFO { cbSize: std::mem::size_of::<SHSTOCKICONINFO>() as u32, ..Default::default() };
            SHGetStockIconInfo(if full { SIID_RECYCLERFULL } else { SIID_RECYCLER }, SHGSI_ICONLOCATION, &mut i).ok()?;
            let mut h = [HICON::default()];
            let path = i.szPath;
            if PrivateExtractIconsW(&path, i.iIcon, 256, 256, Some(&mut h), None, 0) == 0 {
                return None;
            }
            let mut ii = ICONINFO::default();
            GetIconInfo(h[0], &mut ii).ok()?;
            let im = Image::from_hbitmap(ii.hbmColor, true);
            let _ = DeleteObject(ii.hbmColor);
            let _ = DeleteObject(ii.hbmMask);
            let _ = DestroyIcon(h[0]);
            im
        }
    }

    /// Una imagen del disco (PNG, ICO, JPG…), para los iconos elegidos a mano.
    pub fn from_file(path: &std::path::Path) -> Option<Image> {
        unsafe {
            let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let d = f
                .CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
                .ok()?;
            // Un .ico trae varios tamaños: el mayor.
            let size = |s: &IWICBitmapSource| {
                let (mut w, mut h) = (0, 0);
                s.GetSize(&mut w, &mut h).ok().filter(|_| w > 0 && h > 0).map(|_| (w, h))
            };
            let mut best: Option<(IWICBitmapSource, (u32, u32))> = None;
            for n in 0..d.GetFrameCount().ok()? {
                let Some(s) = d.GetFrame(n).ok().and_then(|q| q.cast::<IWICBitmapSource>().ok()) else { continue };
                let Some(z) = size(&s) else { continue };
                if best.as_ref().map_or(true, |b| z.0 > b.1 .0) {
                    best = Some((s, z));
                }
            }
            let (src, (w, h)) = best?;
            let k = (256.0 / w.max(h) as f32).min(1.0);
            let (w, h) = (((w as f32 * k) as u32).max(1), ((h as f32 * k) as u32).max(1));
            let c = f.CreateFormatConverter().ok()?;
            c.Initialize(&src, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
            let s = f.CreateBitmapScaler().ok()?;
            s.Initialize(&c, w, h, WICBitmapInterpolationModeFant).ok()?;
            let mut px = vec![0u8; (w * h * 4) as usize];
            s.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
            Image::new(w, h, px, true)
        }
    }

    /// Icono de una app tal como lo muestra la barra de Windows: sin placa si la app lo ofrece.
    pub fn of_app(path: &str) -> Option<Image> {
        isla::unplated_logo(path, 128)
            .and_then(|(w, h, px)| Image::new(w, h, px, true))
            .or_else(|| Image::from_shell(path, 256, false))
    }

    /// Icono (o miniatura) que da el shell para una ruta o `shell:AppsFolder\...`.
    pub fn from_shell(path: &str, px: i32, thumb: bool) -> Option<Image> {
        unsafe {
            let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
            let flags = if thumb { SIIGBF_RESIZETOFIT } else { SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK };
            let b = f.GetImage(SIZE { cx: px, cy: px }, flags).ok()?;
            let im = Image::from_hbitmap(b, !thumb);
            let _ = DeleteObject(b);
            im
        }
    }
}

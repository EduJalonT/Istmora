//! Cristal con el desenfoque de Windows para las ventanas por capas de Istmora.
//!
//! Una ventana por capas no puede desenfocar lo que tiene detrás, así que el
//! cristal es otra ventana, transparente a los clics, justo debajo de ella.

use windows::Foundation::Numerics::Vector2;
use windows::System::DispatcherQueueController;
use windows::UI::Color;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionColorBrush, CompositionRoundedRectangleGeometry, Compositor, ContainerVisual};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, Interface, Result, w};

/// Un trozo de cristal, en píxeles de la ventana.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Piece {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub radius: f32,
}

struct Pane {
    visual: ContainerVisual,
    shape: CompositionRoundedRectangleGeometry,
    at: Option<Piece>,
}

pub struct Glass {
    hwnd: HWND,
    c: Compositor,
    _target: DesktopWindowTarget,
    root: ContainerVisual,
    tint: CompositionColorBrush,
    color: [u8; 4],
    panes: Vec<Pane>,
    place: (i32, i32, i32, i32),
    shown: bool,
}

/// ¿Desenfoca Windows? No, con los efectos de transparencia apagados.
pub fn blurs() -> bool {
    crate::render::blur_behind()
}

/// Lo que necesita el hilo que use `Glass`; hay que conservarlo.
pub fn thread() -> Result<DispatcherQueueController> {
    unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })
    }
}

fn color(c: [u8; 4]) -> Color {
    Color { R: c[0], G: c[1], B: c[2], A: c[3] }
}

impl Glass {
    pub fn new() -> Result<Glass> {
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                w!("Static"),
                w!("Istmora cristal"),
                WS_POPUP | WS_DISABLED,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            let on = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, (&raw const on).cast(), size_of::<BOOL>() as u32);
            let c = Compositor::new()?;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(hwnd, true)?;
            let root = c.CreateContainerVisual()?;
            root.SetRelativeSizeAdjustment(Vector2 { x: 1.0, y: 1.0 })?;
            target.SetRoot(&root)?;
            let tint = c.CreateColorBrushWithColor(color([0; 4]))?;
            Ok(Glass { hwnd, c, _target: target, root, tint, color: [0; 4], panes: vec![], place: (0, 0, 1, 1), shown: false })
        }
    }

    fn pane(&self) -> Result<Pane> {
        let full = Vector2 { x: 1.0, y: 1.0 };
        let visual = self.c.CreateContainerVisual()?;
        visual.SetRelativeSizeAdjustment(full)?;
        let shape = self.c.CreateRoundedRectangleGeometry()?;
        visual.SetClip(&self.c.CreateGeometricClipWithGeometry(&shape)?)?;
        let back = self.c.CreateSpriteVisual()?;
        back.SetRelativeSizeAdjustment(full)?;
        back.SetBrush(&self.c.CreateHostBackdropBrush()?)?;
        let over = self.c.CreateSpriteVisual()?;
        over.SetRelativeSizeAdjustment(full)?;
        over.SetBrush(&self.tint)?;
        visual.Children()?.InsertAtTop(&back)?;
        visual.Children()?.InsertAtTop(&over)?;
        self.root.Children()?.InsertAtTop(&visual)?;
        Ok(Pane { visual, shape, at: None })
    }

    /// Pone el cristal debajo de `under`, en `place` (x, y, ancho, alto).
    /// Sin piezas, lo esconde.
    pub fn show(&mut self, under: isize, place: (i32, i32, i32, i32), pieces: &[Piece], tint: [u8; 4]) -> Result<()> {
        if pieces.is_empty() {
            self.hide();
            return Ok(());
        }
        if tint != self.color {
            self.color = tint;
            self.tint.SetColor(color(tint))?;
        }
        while self.panes.len() < pieces.len() {
            let p = self.pane()?;
            self.panes.push(p);
        }
        for (i, pane) in self.panes.iter_mut().enumerate() {
            let at = pieces.get(i).copied();
            if at == pane.at {
                continue;
            }
            match at {
                Some(q) => {
                    pane.shape.SetOffset(Vector2 { x: q.x, y: q.y })?;
                    pane.shape.SetSize(Vector2 { x: q.w.max(0.0), y: q.h.max(0.0) })?;
                    pane.shape.SetCornerRadius(Vector2 { x: q.radius, y: q.radius })?;
                    if pane.at.is_none() {
                        pane.visual.SetIsVisible(true)?;
                    }
                }
                None => pane.visual.SetIsVisible(false)?,
            }
            pane.at = at;
        }
        if !self.shown || place != self.place {
            self.shown = true;
            self.place = place;
            self.stack(under);
        }
        Ok(())
    }

    /// Vuelve a colocarlo justo debajo de `under`.
    pub fn stack(&self, under: isize) {
        if !self.shown {
            return;
        }
        let (x, y, w, h) = self.place;
        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND(under as *mut _)), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }

    pub fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

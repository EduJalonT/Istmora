//! Panel del grupo de ventanas minimizadas: la miniatura de cada una, con su X.
//! No es una ventana en capas, como las carpetas: DWM no dibuja miniaturas en ellas.
use crate::apps::{self, hwnd};
use crate::config::Pos;
use crate::gfx::*;
use crate::with_dock;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("IstmoraMinis");
const PAD: f32 = 12.0;
const TITLE: f32 = 38.0;
const GAP: f32 = 10.0;
const CARD: (f32, f32) = (212.0, 166.0);
/// Nombre y X, encima de la miniatura.
const HEAD: f32 = 32.0;

/// Una ventana minimizada, con su icono.
pub type Mini = (isize, String, Option<Rc<Image>>);

struct Card {
    hwnd: isize,
    title: String,
    icon: Option<Rc<Image>>,
    thumb: isize,
    /// Tamaño de la imagen que guarda Windows.
    src: (f32, f32),
    at: R,
}

struct Panel {
    hwnd: HWND,
    canvas: Canvas,
    cards: Vec<Card>,
    at: POINT,
    side: Pos,
    mon: RECT,
    dark: bool,
    mouse: (f32, f32),
    /// Tarjeta pulsada, dónde y si ya se está arrastrando.
    press: Option<(isize, (f32, f32), bool)>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    static CLOSED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

pub fn is_open() -> bool {
    with(|_| ()).is_some()
}

/// Columnas, tamaño del panel y escala de las tarjetas para `n` ventanas en `max`.
fn grid(n: usize, max: (f32, f32)) -> (usize, (f32, f32), f32) {
    let size = |cols: usize, k: f32| {
        let rows = n.max(1).div_ceil(cols) as f32;
        let w = cols as f32 * (CARD.0 * k + GAP) - GAP + 2.0 * PAD;
        (w, TITLE + rows * (CARD.1 * k + GAP) - GAP + PAD)
    };
    let mut cols = match n {
        0..=2 => n.max(1),
        4 => 2,
        3..=9 => 3,
        _ => 4,
    };
    while size(cols, 1.0).1 > max.1 && size(cols + 1, 1.0).0 <= max.0 {
        cols += 1;
    }
    let mut k = 1.0;
    while k > 0.3 && (size(cols, k).1 > max.1 || size(cols, k).0 > max.0) {
        k -= 0.05;
    }
    (cols, size(cols, k), k)
}

pub fn toggle(at: POINT, side: Pos, scale: f32, mon: RECT, dark: bool) {
    if is_open() {
        return close();
    }
    // Al pulsar otra vez el icono, perder el foco ya lo cerró: no hay que reabrirlo.
    if CLOSED.get().is_some_and(|t| t.elapsed().as_millis() < 350) {
        return;
    }
    let Ok(mut canvas) = Canvas::new() else { return };
    canvas.resize(8, 8, scale);
    unsafe {
        let Ok(h) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("Ventanas minimizadas"),
            WS_POPUP,
            at.x,
            at.y,
            8,
            8,
            None,
            None,
            crate::instance(),
            None,
        ) else {
            return;
        };
        let set = |a: DWMWINDOWATTRIBUTE, v: i32| {
            let _ = DwmSetWindowAttribute(h, a, &v as *const _ as *const _, 4);
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND.0);
        set(DWMWA_USE_IMMERSIVE_DARK_MODE, dark as i32);
        let p = Panel { hwnd: h, canvas, cards: vec![], at, side, mon, dark, mouse: (-1.0, -1.0), press: None };
        PANEL.with(|s| *s.borrow_mut() = Some(p));
        update();
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetForegroundWindow(h);
        SetTimer(h, 1, 150, None);
    }
}

pub fn close() {
    let p = PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.take()));
    if let Some(mut p) = p {
        p.clear();
        CLOSED.set(Some(Instant::now()));
        unsafe {
            let _ = DestroyWindow(p.hwnd);
        }
    }
}

/// Pone al día las tarjetas con lo que sabe el dock. Sin ventanas, se cierra.
fn update() {
    let Some(list) = with_dock(|d| d.minis()) else { return };
    if list.is_empty() {
        return close();
    }
    let moved = with(|p| p.update(list)).flatten();
    if let Some((h, q)) = moved {
        // Fuera del préstamo: mover la ventana le envía mensajes a ella misma.
        unsafe {
            let _ = SetWindowPos(h, None, q.left, q.top, q.right - q.left, q.bottom - q.top, SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(h, None, false);
        }
    }
}

impl Panel {
    fn clear(&mut self) {
        for c in self.cards.drain(..).filter(|c| c.thumb != 0) {
            unsafe {
                let _ = DwmUnregisterThumbnail(c.thumb);
            }
        }
    }

    /// Devuelve el sitio nuevo de la ventana si cambiaron las tarjetas.
    fn update(&mut self, list: Vec<Mini>) -> Option<(HWND, RECT)> {
        if self.cards.iter().map(|c| c.hwnd).eq(list.iter().map(|m| m.0)) {
            let mut new = false;
            for (c, m) in self.cards.iter_mut().zip(list) {
                new |= c.title != m.1;
                c.title = m.1;
            }
            if new {
                self.draw();
            }
            return None;
        }
        let mut old = std::mem::take(&mut self.cards);
        for (h, title, icon) in list {
            // Las que siguen conservan su miniatura: así no parpadean.
            if let Some(n) = old.iter().position(|c| c.hwnd == h) {
                self.cards.push(Card { title, icon, ..old.swap_remove(n) });
                continue;
            }
            let (mut thumb, mut src) = (0, (0.0, 0.0));
            unsafe {
                if let Ok(t) = DwmRegisterThumbnail(self.hwnd, hwnd(h)) {
                    // Una app que arrancó minimizada solo tiene la barra de título.
                    match DwmQueryThumbnailSourceSize(t) {
                        Ok(s) if s.cx > 0 && s.cy > 60 => (thumb, src) = (t, (s.cx as f32, s.cy as f32)),
                        _ => {
                            let _ = DwmUnregisterThumbnail(t);
                        }
                    }
                }
            }
            self.cards.push(Card { hwnd: h, title, icon, thumb, src, at: R::default() });
        }
        for c in old.into_iter().filter(|c| c.thumb != 0) {
            unsafe {
                let _ = DwmUnregisterThumbnail(c.thumb);
            }
        }

        let s = self.canvas.scale;
        let m = self.mon;
        let max = ((m.right - m.left) as f32 / s - 120.0, (m.bottom - m.top) as f32 / s - 150.0);
        let (cols, size, k) = grid(self.cards.len(), max);
        let (cw, ch) = (CARD.0 * k, CARD.1 * k);
        for (n, c) in self.cards.iter_mut().enumerate() {
            c.at = r(PAD + (n % cols) as f32 * (cw + GAP), TITLE + (n / cols) as f32 * (ch + GAP), cw, ch);
        }
        let (w, h) = ((size.0 * s) as i32, (size.1 * s) as i32);
        let (x, y) = match self.side {
            Pos::Bottom => (self.at.x - w / 2, self.at.y - h),
            Pos::Left => (self.at.x, self.at.y - h / 2),
            Pos::Right => (self.at.x - w, self.at.y - h / 2),
        };
        let x = x.clamp(m.left + 8, (m.right - w - 8).max(m.left + 8));
        let y = y.clamp(m.top + 8, (m.bottom - h - 8).max(m.top + 8));
        self.canvas.resize(w, h, s);
        for c in &self.cards {
            self.place(c);
        }
        self.draw();
        Some((self.hwnd, RECT { left: x, top: y, right: x + w, bottom: y + h }))
    }

    /// Miniatura entera y centrada, sin deformar ni agrandar.
    fn place(&self, c: &Card) {
        if c.thumb == 0 {
            return;
        }
        let q = Self::view(c.at);
        let s = self.canvas.scale;
        let k = (q.w * s / c.src.0).min(q.h * s / c.src.1).min(1.0);
        let (w, h) = (c.src.0 * k, c.src.1 * k);
        let (x, y) = ((q.x + q.w / 2.0) * s - w / 2.0, (q.y + q.h / 2.0) * s - h / 2.0);
        let at = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
        unsafe {
            let _ = DwmUpdateThumbnailProperties(
                c.thumb,
                &DWM_THUMBNAIL_PROPERTIES {
                    dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                    rcDestination: at,
                    opacity: 255,
                    fVisible: TRUE,
                    ..Default::default()
                },
            );
        }
    }

    fn view(q: R) -> R {
        r(q.x + 6.0, q.y + HEAD, q.w - 12.0, q.h - HEAD - 6.0)
    }

    fn cross(q: R) -> R {
        r(q.x + q.w - 29.0, q.y + 4.0, 24.0, 24.0)
    }

    /// Tarjeta bajo el cursor, y si está sobre su X.
    fn hit(&self) -> Option<(usize, bool)> {
        let (x, y) = self.mouse;
        let n = self.cards.iter().position(|c| c.at.has(x, y))?;
        Some((n, Self::cross(self.cards[n].at).has(x, y)))
    }

    fn draw(&mut self) {
        let (bg, fg) = if self.dark { (0x24262D, 0xFFFFFF) } else { (0xF4F6FA, 0x1B1C20) };
        let hit = self.hit();
        let held = self.press.filter(|p| p.2).map(|p| p.0);
        let w = self.canvas.w as f32 / self.canvas.scale;
        let c = &mut self.canvas;
        c.begin(rgba(bg, 1.0));
        let n = self.cards.len();
        let title = if n == 1 { "1 ventana minimizada".into() } else { format!("{n} ventanas minimizadas") };
        c.text(&title, r(PAD + 6.0, 4.0, w - 2.0 * PAD - 12.0, TITLE - 8.0), 13.5, true, Align::Left, rgba(fg, 1.0));
        for (n, d) in self.cards.iter().enumerate() {
            let q = d.at;
            let hot = hit.is_some_and(|h| h.0 == n);
            let on = if held == Some(d.hwnd) { 0.22 } else if hot { 0.14 } else { 0.06 };
            c.rr(q, 8.0, rgba(fg, on));
            if let Some(im) = &d.icon {
                c.image(im, r(q.x + 9.0, q.y + 8.0, 16.0, 16.0), 0.0, 1.0);
            }
            c.text(&d.title, r(q.x + 31.0, q.y + 4.0, q.w - 64.0, 24.0), 12.0, false, Align::Left, rgba(fg, 0.95));
            let x = Self::cross(q);
            let over = hit == Some((n, true));
            if over {
                c.rr(x, 5.0, rgba(0xC42B1C, 1.0));
            }
            let ink = if over { rgba(0xFFFFFF, 1.0) } else { rgba(fg, if hot { 0.9 } else { 0.55 }) };
            let (cx, cy) = (x.x + 12.0, x.y + 12.0);
            c.line(cx - 4.0, cy - 4.0, cx + 4.0, cy + 4.0, ink, 1.3);
            c.line(cx + 4.0, cy - 4.0, cx - 4.0, cy + 4.0, ink, 1.3);
            if d.thumb == 0 {
                let v = Self::view(q);
                if let Some(im) = &d.icon {
                    c.image(im, r(v.x + v.w / 2.0 - 22.0, v.y + v.h / 2.0 - 30.0, 44.0, 44.0), 0.0, 1.0);
                }
                c.text("Sin vista previa", r(v.x, v.y + v.h / 2.0 + 18.0, v.w, 20.0), 11.5, false, Align::Center, rgba(fg, 0.6));
            }
        }
        c.end();
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let xy = || {
        let k = with(|p| p.canvas.scale).unwrap_or(1.0);
        ((l.0 & 0xFFFF) as i16 as f32 / k, ((l.0 >> 16) & 0xFFFF) as i16 as f32 / k)
    };
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with(|p| p.canvas.blit(dc));
            let _ = EndPaint(h, &ps);
        }
        WM_TIMER => update(),
        WM_MOUSEMOVE => {
            let q = xy();
            // Arrastrando sobre otra tarjeta: ocupa su sitio.
            let swap = with(|p| {
                let was = p.hit();
                p.mouse = q;
                let mut swap = None;
                if let Some((held, from, on)) = &mut p.press {
                    *on |= (q.0 - from.0).abs().max((q.1 - from.1).abs()) > 6.0;
                    if *on {
                        let held = *held;
                        swap = p.hit().map(|(n, _)| (held, p.cards[n].hwnd)).filter(|(a, b)| a != b);
                    }
                }
                if was != p.hit() || p.press.is_some() {
                    p.draw();
                }
                swap
            });
            if let Some(Some((a, b))) = swap {
                with_dock(|d| d.move_mini(a, b));
                update();
            }
        }
        WM_LBUTTONDOWN => {
            let q = xy();
            with(|p| {
                p.mouse = q;
                p.press = p.hit().filter(|x| !x.1).map(|(n, _)| (p.cards[n].hwnd, q, false));
            });
            SetCapture(h);
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            let q = xy();
            let hit = with(|p| {
                p.mouse = q;
                let press = p.press.take();
                p.draw();
                let (n, x) = p.hit()?;
                let c = p.cards[n].hwnd;
                // Cuenta si se suelta donde se pulsó; tras arrastrar, no abre nada.
                let shut = x && press.is_none() || m == WM_MBUTTONUP;
                (shut || press.is_some_and(|(p, _, on)| p == c && !on && !x)).then_some((c, shut))
            });
            let _ = ReleaseCapture();
            match hit.flatten() {
                Some((c, true)) => apps::close(c),
                Some((c, false)) => {
                    // Antes de cerrar: mientras estamos delante, Windows deja ceder el foco.
                    apps::activate(c);
                    close();
                }
                None => {}
            }
        }
        WM_CAPTURECHANGED => {
            with(|p| p.press = None);
        }
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => close(),
        WM_ACTIVATE if w.0 & 0xFFFF == WA_INACTIVE as usize => {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        WM_CLOSE => {
            if with(|p| p.hwnd == h) == Some(true) {
                close();
            }
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default());
            return LRESULT(1);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_panel_cabe_en_pantalla() {
        let max = (1416.0, 714.0);
        assert_eq!((grid(4, max).0, grid(7, max).0), (2, 3));
        for n in 1..=40 {
            let (cols, size, k) = grid(n, max);
            assert!(cols > 0 && k > 0.3 && size.0 <= max.0 && size.1 <= max.1, "{n}: {cols} {size:?} {k}");
        }
    }
}

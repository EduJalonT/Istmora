//! Lo poco que no se puede pedir a Windows como imagen.
use crate::gfx::*;

/// Iconos de la fuente "Segoe Fluent Icons", la que usa la propia barra de Windows 11.
pub const WIDGETS: char = '\u{F246}';
pub const TASK_VIEW: char = '\u{E7C4}';
pub const TRAY_SHOWN: char = '\u{E71D}';
pub const TRAY: char = '\u{E70E}';
pub const SETTINGS: char = '\u{E713}';
/// Un PC, para no confundirla con la rueda de los ajustes propios.
pub const WIN_SETTINGS: char = '\u{E770}';
pub const TRASH: char = '\u{E74D}';

/// Todas las apps: una rejilla de colores. Es un dibujo propio, sin el logotipo de nadie.
pub fn start(c: &Canvas, q: R) {
    let k = q.w / 100.0;
    let t = q.inset(3.0 * k);
    c.rr(r(t.x, t.y + 1.5 * k, t.w, t.h), 22.0 * k, rgba(0, 0.18));
    c.rr_grad(t, 22.0 * k, rgba(0xF7F8FB, 1.0), rgba(0xD3D8E2, 1.0));
    c.rr_line(t.inset(0.3), 22.0 * k, rgba(0xFFFFFF, 0.25), 0.7);
    let cols = [0xFF5B52, 0xFF9F1C, 0xFFD02E, 0x35C759, 0x22B8CF, 0x2F80FF, 0x7A5CFF, 0xE64FB5, 0x8A93A3];
    for (n, col) in cols.into_iter().enumerate() {
        let x = q.x + (21.0 + 21.0 * (n % 3) as f32) * k;
        let y = q.y + (21.0 + 21.0 * (n / 3) as f32) * k;
        c.rr(r(x, y, 16.0 * k, 16.0 * k), 4.5 * k, rgba(col, 1.0));
    }
}

/// Ventanita al estilo de Windows XP: marco y título azules, cierre rojo y cuerpo claro.
/// El icono de la app va dentro, en el cuerpo.
pub fn window(c: &Canvas, q: R) {
    let k = q.w / 100.0;
    let at = |x: f32, y: f32, w: f32, h: f32| r(q.x + x * k, q.y + y * k, w * k, h * k);
    c.rr(at(3.0, 9.5, 94.0, 84.0), 9.0 * k, rgba(0, 0.22));
    c.rr(at(3.0, 8.0, 94.0, 84.0), 9.0 * k, rgba(0x0A48C8, 1.0));
    // El título: brillo arriba y azul intenso abajo.
    c.rr_grad(at(4.0, 9.0, 92.0, 21.0), 8.0 * k, rgba(0x4A9BFF, 1.0), rgba(0x0A55E0, 1.0));
    c.rr_grad(at(7.0, 29.0, 86.0, 59.5), 1.5 * k, rgba(0xFFFFFF, 1.0), rgba(0xECE9D8, 1.0));
    for (x, top, bottom) in [(47.0, 0x6FA8FF, 0x2A62DC), (62.5, 0x6FA8FF, 0x2A62DC), (78.0, 0xF08A6A, 0xCC3A16)] {
        let b = at(x, 12.0, 13.0, 13.0);
        c.rr_grad(b, 3.0 * k, rgba(top, 1.0), rgba(bottom, 1.0));
        c.rr_line(b, 3.0 * k, rgba(0xFFFFFF, 0.9), 1.2 * k);
    }
    let (ink, w) = (rgba(0xFFFFFF, 1.0), 2.0 * k);
    let p = |x: f32, y: f32| (q.x + x * k, q.y + y * k);
    let line = |a: (f32, f32), b: (f32, f32)| c.line(a.0, a.1, b.0, b.1, ink, w);
    line(p(50.0, 21.5), p(56.0, 21.5));
    c.rr_line(at(66.0, 15.5, 6.0, 6.0), 0.0, ink, 1.6 * k);
    line(p(81.5, 15.5), p(87.5, 21.5));
    line(p(87.5, 15.5), p(81.5, 21.5));
}

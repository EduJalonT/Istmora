//! Estilos del dock: colores del cristal o del fondo, y su miniatura en los ajustes.
use crate::config::{Config, Theme};
use crate::gfx::*;

/// En el orden en que se muestran.
pub const ALL: [(Theme, &str); 8] = [
    (Theme::Glass, "Cristal"),
    (Theme::Dark, "Oscuro"),
    (Theme::Light, "Claro"),
    (Theme::Auto, "Según Windows"),
    (Theme::Shoreline, "Orilla"),
    (Theme::Ember, "Brasa"),
    (Theme::Meadow, "Pradera"),
    (Theme::NightLake, "Lago nocturno"),
];

/// Sin desenfoque de Windows, el cristal tiene que tapar más para poder leerse.
const NO_BLUR: f32 = 0.9;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    /// Fondo oscuro: textos y trazos claros.
    pub dark: bool,
    pub glass: bool,
    pub fill: u32,
    pub alpha: f32,
    /// Placa de los botones: arriba, abajo y trazo.
    pub tile: (u32, u32, u32),
    /// Color propio de énfasis; `None` = el de Windows.
    pub accent: Option<u32>,
}

pub fn of(c: &Config, system_dark: bool, blurs: bool) -> Style {
    let theme = c.shown();
    let glass = theme.is_glass();
    let dark = match theme {
        Theme::Glass | Theme::Auto => system_dark,
        Theme::Dark | Theme::Ember | Theme::NightLake => true,
        Theme::Light | Theme::Shoreline | Theme::Meadow => false,
    };
    let plain = if dark { (0x4B515E, 0x2B303A, 0xFFFFFF) } else { (0xFFFFFF, 0xE6EBF3, 0x2A2F3A) };
    let (fill, tile, accent) = match theme {
        Theme::Glass => (if dark { 0x1A1D24 } else { 0xFFFFFF }, plain, None),
        Theme::Shoreline => (0xA6DFE4, (0x1B4650, 0x0D2A32, 0xFFFFFF), Some(0x0E6A78)),
        Theme::Ember => (0x34131A, (0xFFEBD0, 0xFFD6A6, 0x5A2310), Some(0xFFC98A)),
        Theme::Meadow => (0xD3E8A4, (0xFFE27A, 0xFFCF33, 0x3A3A0C), Some(0x4A761B)),
        Theme::NightLake => (0x0A1A2D, (0xFFFFFF, 0xDCE8F6, 0x12263E), Some(0xBFD9FF)),
        _ => (if dark { 0x0A0D12 } else { 0xF3F5F9 }, plain, None),
    };
    let alpha = match (glass, blurs) {
        (false, _) => c.opacity,
        (true, true) => c.glass_opacity,
        (true, false) => c.glass_opacity.max(NO_BLUR),
    };
    Style { dark, glass, fill, alpha, tile, accent }
}

pub fn name(t: Theme) -> &'static str {
    ALL.iter().find(|a| a.0 == t).map_or("", |a| a.1)
}

impl Style {
    /// El mismo aspecto para la isla, que tiene más que leer y tapa algo más.
    pub fn island(&self, accent: u32) -> isla::Look {
        let [_, r, g, b] = self.fill.to_be_bytes();
        let a = if self.glass { 0.55 + 0.45 * self.alpha } else { self.alpha };
        let [_, ar, ag, ab] = self.accent.unwrap_or(accent).to_be_bytes();
        isla::Look { tint: [r, g, b, (a * 255.0).round() as u8], light_text: self.dark, accent: [ar, ag, ab], glass: self.glass }
    }
}

/// Paisaje en miniatura del estilo, con sus tres módulos delante.
pub fn preview(c: &Canvas, t: Theme, q: R, card: Color) {
    let (x, y, w, h) = (q.x, q.y, q.w, q.h);
    let sky = |a: u32, b: u32| c.rr_grad(q, 0.0, rgba(a, 1.0), rgba(b, 1.0));
    c.clip(q);
    match t {
        Theme::Glass => {
            sky(0x6FA8FF, 0xC79BF2);
            c.circle(x + w * 0.2, y + h * 0.95, h * 0.62, rgba(0xFF8FB8, 0.85));
            c.circle(x + w * 0.82, y + h * 0.25, h * 0.55, rgba(0x57E0D2, 0.75));
        }
        Theme::Dark => sky(0x39404E, 0x12151B),
        Theme::Light => sky(0xF8FAFD, 0xCBD5E4),
        Theme::Auto => {
            sky(0xF3F6FA, 0xD3DBE7);
            c.poly(&[(x + w * 0.56, y), (x + w, y), (x + w, y + h), (x + w * 0.44, y + h)], rgba(0x1B1F28, 1.0));
        }
        Theme::Shoreline => {
            sky(0x25B3BA, 0x0B6B83);
            c.poly(&[(x + w * 0.52, y + h), (x + w * 0.78, y + h * 0.5), (x + w, y + h * 0.3), (x + w, y + h)], rgba(0xF4FBFB, 0.9));
            c.poly(&[(x + w * 0.6, y + h), (x + w * 0.83, y + h * 0.58), (x + w, y + h * 0.42), (x + w, y + h)], rgba(0xE2C596, 1.0));
        }
        Theme::Ember => {
            sky(0xE9A27C, 0xD9824E);
            c.poly(&[(x, y + h * 0.42), (x + w * 0.35, y + h * 0.3), (x + w, y + h * 0.46), (x + w, y + h), (x, y + h)], rgba(0xD0621F, 1.0));
            c.poly(&[(x, y + h * 0.8), (x + w * 0.6, y + h * 0.5), (x + w, y + h * 0.62), (x + w, y + h), (x, y + h)], rgba(0xB04A12, 1.0));
        }
        Theme::Meadow => {
            sky(0xC9DEE9, 0xF0F3E2);
            c.circle(x + w * 0.75, y + h * 1.75, h * 1.3, rgba(0x86B53F, 1.0));
            c.circle(x + w * 0.2, y + h * 1.9, h * 1.32, rgba(0x62A02C, 1.0));
        }
        Theme::NightLake => {
            sky(0x0A2B50, 0x3D7DA3);
            let peaks = [(0.0, 0.5), (0.12, 0.34), (0.24, 0.52), (0.4, 0.22), (0.52, 0.46), (0.66, 0.2), (0.8, 0.48), (0.9, 0.36), (1.0, 0.5)];
            let mut p: Vec<(f32, f32)> = peaks.iter().map(|(a, b)| (x + w * a, y + h * b)).collect();
            p.extend([(x + w, y + h * 0.62), (x, y + h * 0.62)]);
            c.poly(&p, rgba(0x0E1D33, 1.0));
            c.rr_grad(r(x, y + h * 0.62, w, h * 0.38), 0.0, rgba(0x174A70, 1.0), rgba(0x0A2442, 1.0));
        }
    }
    c.unclip();
    // Redondea las esquinas tapando lo que sobra.
    c.rr_line(q.inset(-3.0), 11.0, card, 6.0);

    let (pill, on) = match t {
        Theme::Glass => (rgba(0xFFFFFF, 0.45), rgba(0xFFFFFF, 0.95)),
        Theme::Dark => (rgba(0x05070A, 0.95), rgba(0x5A6170, 1.0)),
        Theme::Light => (rgba(0xFFFFFF, 1.0), rgba(0x8FA0B8, 1.0)),
        Theme::Auto => (rgba(0x7C8696, 0.9), rgba(0xFFFFFF, 1.0)),
        Theme::Shoreline => (rgba(0xDDF0F2, 0.55), rgba(0x0F3038, 1.0)),
        Theme::Ember => (rgba(0x5A1A10, 0.75), rgba(0xFFE1BB, 1.0)),
        Theme::Meadow => (rgba(0xF1F6E6, 0.65), rgba(0xFFD43F, 1.0)),
        Theme::NightLake => (rgba(0x0A1626, 0.8), rgba(0xF1F6FD, 1.0)),
    };
    let (ph, by) = (12.0, y + h - 20.0);
    let mut px = x + (w - 126.0) / 2.0;
    for (len, col) in [(44.0, pill), (30.0, on), (44.0, pill)] {
        c.rr(r(px, by, len, ph), ph / 2.0, col);
        c.rr_line(r(px, by, len, ph).inset(0.5), ph / 2.0 - 0.5, rgba(0xFFFFFF, 0.3), 1.0);
        px += len + 4.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_estilo_se_puede_leer() {
        let lum = |c: u32| {
            let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
            0.2126 * f(16) + 0.7152 * f(8) + 0.0722 * f(0)
        };
        for (t, name) in ALL {
            for sys in [false, true] {
                let c = Config { theme: t, ..Config::default() };
                let s = of(&c, sys, true);
                assert_eq!(s.glass, t.is_glass(), "{name}");
                assert_eq!(s.dark, lum(s.fill) < 0.5, "{name}: el texto debe contrastar con el fondo");
                for edge in [s.tile.0, s.tile.1] {
                    assert!((lum(edge) - lum(s.tile.2)).abs() > 0.45, "{name}: trazo sobre su placa");
                }
                assert!(of(&c, sys, false).alpha >= if s.glass { NO_BLUR } else { 0.0 });
            }
        }
    }
}

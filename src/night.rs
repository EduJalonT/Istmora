//! Cuándo es de noche, para pasar al estilo oscuro y volver al de día.
//!
//! El atardecer se calcula aquí, sin internet: con el lugar que la isla ya
//! encontró para el tiempo o, si no hay, con el del país elegido en Windows.
use crate::config::{Config, Night};
use std::sync::OnceLock;
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};

const DAY: i32 = 24 * 60;
/// Sin lugar conocido, o donde el sol no sale o no se pone ese día.
const USUAL: (u16, u16) = (18 * 60 + 30, 6 * 60 + 30);

/// Minutos del día en que empieza y acaba la noche; `None` = nunca cambia.
pub fn plan(c: &Config) -> Option<(u16, u16)> {
    match c.night {
        Night::Off => None,
        Night::Hours => Some((c.night_from, c.night_to)),
        Night::Sunset => Some(c.place.or_else(country).and_then(|p| tonight(p)).unwrap_or(USUAL)),
    }
}

pub fn active(c: &Config) -> bool {
    plan(c).is_some_and(|(from, to)| within(now(), from, to))
}

fn within(t: u16, from: u16, to: u16) -> bool {
    if from <= to { (from..to).contains(&t) } else { t >= from || t < to }
}

pub fn clock(m: u16) -> String {
    format!("{}:{:02}", m / 60, m % 60)
}

fn now() -> u16 {
    // En la variante de pruebas la hora se puede fijar.
    if cfg!(feature = "sim") {
        if let Some(m) = std::fs::read_to_string(crate::config::base_dir().join("hora.txt")).ok().and_then(|s| s.trim().parse().ok()) {
            return m;
        }
    }
    let t = unsafe { GetLocalTime() };
    t.wHour * 60 + t.wMinute
}

fn tonight(place: (f64, f64)) -> Option<(u16, u16)> {
    let (l, u) = unsafe { (GetLocalTime(), GetSystemTime()) };
    let min = |h: u16, m: u16| h as i32 * 60 + m as i32;
    // Diferencia con UTC, horario de verano incluido; el redondeo quita el cambio de minuto entre ambas lecturas.
    let ahead = (min(l.wHour, l.wMinute) - min(u.wHour, u.wMinute) + 2).div_euclid(5) * 5;
    let (rise, set) = sun(day_of_year(l.wYear, l.wMonth, l.wDay), place.0, place.1)?;
    let local = |m: f64| (m.round() as i32 + ahead).rem_euclid(DAY) as u16;
    Some((local(set), local(rise)))
}

fn day_of_year(y: u16, m: u16, d: u16) -> u16 {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    [0, 31, 28 + leap as u16, 31, 30, 31, 30, 31, 31, 30, 31, 30][..m.clamp(1, 12) as usize].iter().sum::<u16>() + d
}

/// Salida y puesta del sol en minutos UTC (fórmula de la NOAA, con un error de un par de minutos).
fn sun(day: u16, lat: f64, lon: f64) -> Option<(f64, f64)> {
    let g = std::f64::consts::TAU / 365.0 * (day as f64 - 1.0 + 0.5);
    let eq = 229.18 * (0.000075 + 0.001868 * g.cos() - 0.032077 * g.sin() - 0.014615 * (2.0 * g).cos() - 0.040849 * (2.0 * g).sin());
    let decl = 0.006918 - 0.399912 * g.cos() + 0.070257 * g.sin() - 0.006758 * (2.0 * g).cos() + 0.000907 * (2.0 * g).sin()
        - 0.002697 * (3.0 * g).cos()
        + 0.00148 * (3.0 * g).sin();
    let lat = lat.to_radians();
    let cos = 90.833f64.to_radians().cos() / (lat.cos() * decl.cos()) - lat.tan() * decl.tan();
    if !(-1.0..=1.0).contains(&cos) {
        return None;
    }
    let half = cos.acos().to_degrees();
    Some((720.0 - 4.0 * (lon + half) - eq, 720.0 - 4.0 * (lon - half) - eq))
}

/// Centro del país elegido en Windows.
fn country() -> Option<(f64, f64)> {
    static AT: OnceLock<Option<(f64, f64)>> = OnceLock::new();
    *AT.get_or_init(|| unsafe {
        let id = GetUserGeoID(GEOCLASS_NATION);
        let ask = |what| {
            let mut b = [0u16; 32];
            let n = GetGeoInfoW(id, what, Some(&mut b), 0);
            let s = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
            s.trim().replace(',', ".").parse::<f64>().ok()
        };
        Some((ask(GEO_LATITUDE)?, ask(GEO_LONGITUDE)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_noche_puede_cruzar_la_medianoche() {
        let (from, to) = (1110, 390);
        assert!(within(1110, from, to) && within(1439, from, to) && within(0, from, to) && within(389, from, to));
        assert!(!within(390, from, to) && !within(1109, from, to));
        assert!(within(100, 60, 200) && !within(200, 60, 200) && !within(5, 5, 5));
    }

    #[test]
    fn el_sol_sale_y_se_pone_a_su_hora() {
        let near = |a: f64, h: f64, m: f64| (a - (h * 60.0 + m)).abs() < 5.0;
        // Madrid, 21 de junio: 4:44 y 19:48 UTC.
        let (r, s) = sun(day_of_year(2026, 6, 21), 40.42, -3.70).unwrap();
        assert!(near(r, 4.0, 44.0) && near(s, 19.0, 48.0), "{r} {s}");
        // En el ecuador el día dura siempre unas 12 h 7 min.
        let (r, s) = sun(day_of_year(2026, 12, 28), 0.0, -78.5).unwrap();
        assert!((s - r - 727.0).abs() < 3.0, "{r} {s}");
        // Tromsø en diciembre: no sale.
        assert!(sun(355, 69.65, 18.96).is_none());
    }

    #[test]
    fn dia_del_anio() {
        assert_eq!((day_of_year(2026, 1, 1), day_of_year(2026, 12, 31), day_of_year(2028, 3, 1)), (1, 365, 61));
    }

    #[test]
    fn windows_sabe_donde_esta_el_pais() {
        let (lat, lon) = country().expect("coordenadas del país");
        assert!(lat.abs() <= 90.0 && lon.abs() <= 180.0 && (lat, lon) != (0.0, 0.0), "{lat} {lon}");
    }
}

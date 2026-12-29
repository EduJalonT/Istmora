//! Vista de tareas propia. La de Windows se dibuja en una capa del sistema por encima
//! de cualquier app y tapa el dock; esta es una ventana normal y queda justo debajo de él.
use crate::apps::{self, hwnd};
use crate::gfx::*;
use crate::with_dock;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("IstmoraVista");
const DESKTOPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
const HEAD: f32 = 34.0;
const GAP: f32 = 22.0;

struct Card {
    hwnd: isize,
    title: String,
    icon: Option<Rc<Image>>,
    /// Miniatura de DWM: en vivo, o la última imagen si está minimizada. 0 si no tiene.
    thumb: isize,
    at: R,
}

struct Desk {
    id: GUID,
    name: String,
    paper: Option<Rc<Image>>,
    current: bool,
    at: R,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Card(usize),
    Close(usize),
    Desk(usize),
    New,
}

/// Tarjeta pulsada. Al alejarse del punto inicial, se arrastra.
struct Press {
    card: usize,
    from: (f32, f32),
    moving: bool,
}

struct Vista {
    hwnd: HWND,
    press: Option<Press>,
    /// Dónde empezó el clic: solo cuenta si acaba en lo mismo.
    down: Option<Option<Hit>>,
    /// Por qué no se pudo mover una ventana.
    note: Option<&'static str>,
    canvas: Canvas,
    mon: RECT,
    work: RECT,
    dark: bool,
    accent: u32,
    prev: isize,
    cards: Vec<Card>,
    desks: Vec<Desk>,
    minis: Vec<isize>,
    strip: R,
    new: R,
    hot: Option<Hit>,
    sel: Option<usize>,
    sig: String,
}

thread_local! {
    static VISTA: RefCell<Option<Vista>> = const { RefCell::new(None) };
    static PAPERS: RefCell<HashMap<String, Option<Rc<Image>>>> = RefCell::new(HashMap::new());
}
static OPEN: AtomicIsize = AtomicIsize::new(0);

pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed) != 0
}

fn with<T>(f: impl FnOnce(&mut Vista) -> T) -> Option<T> {
    VISTA.with(|v| v.try_borrow_mut().ok().and_then(|mut v| v.as_mut().map(f)))
}

// ------------------------------------------------------ escritorios

fn reg_value(key: &str, name: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Vec<u8> {
    let key = HSTRING::from(key);
    let mut n = 0u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, &key, name, kind, None, None, Some(&mut n)).is_err() {
            return vec![];
        }
        let mut b = vec![0u8; n as usize];
        if RegGetValueW(HKEY_CURRENT_USER, &key, name, kind, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)).is_err() {
            return vec![];
        }
        b.truncate(n as usize);
        b
    }
}

fn reg_text(key: &str, name: PCWSTR) -> String {
    let b = reg_value(key, name, RRF_RT_REG_SZ);
    let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&u).trim_end_matches('\0').to_string()
}

fn guid(b: &[u8]) -> GUID {
    GUID::from_values(
        u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        u16::from_le_bytes([b[4], b[5]]),
        u16::from_le_bytes([b[6], b[7]]),
        [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
    )
}

/// Los escritorios en orden, y cuál es el actual.
fn desktops() -> (Vec<GUID>, usize) {
    let ids: Vec<GUID> = reg_value(DESKTOPS, w!("VirtualDesktopIDs"), RRF_RT_REG_BINARY).chunks_exact(16).map(guid).collect();
    let cur = reg_value(DESKTOPS, w!("CurrentVirtualDesktop"), RRF_RT_REG_BINARY);
    let at = (cur.len() == 16).then(|| guid(&cur)).and_then(|c| ids.iter().position(|i| *i == c)).unwrap_or(0);
    (ids, at)
}

fn paper(id: &GUID) -> Option<Rc<Image>> {
    if let Some((_, p)) = apps::demo() {
        return Image::from_shell(&p, 480, true).map(Rc::new);
    }
    let mut p = reg_text(&format!("{DESKTOPS}\\Desktops\\{{{id:?}}}"), w!("Wallpaper"));
    if p.is_empty() {
        p = reg_text(r"Control Panel\Desktop", w!("WallPaper"));
    }
    if p.is_empty() {
        return None;
    }
    PAPERS.with(|c| c.borrow_mut().entry(p.clone()).or_insert_with(|| Image::from_shell(&p, 480, true).map(Rc::new)).clone())
}

/// Pasa del escritorio `from` al `to` con los atajos de Windows.
fn go(from: usize, to: usize) {
    let k = if to > from { VK_RIGHT } else { VK_LEFT };
    for _ in 0..from.abs_diff(to) {
        apps::chord(&[VK_LWIN, VK_CONTROL, k]);
    }
}

// ------------------------------------------------------ disposición

/// Reparte ventanas de proporción `asp` en filas, con la mayor altura posible.
/// Cada tarjeta mide `HEAD` más que su miniatura.
fn pack(asp: &[f32], area: R) -> Vec<R> {
    let n = asp.len();
    let total: f32 = asp.iter().sum();
    let mut best: (f32, Vec<Vec<usize>>) = (0.0, vec![]);
    for rows in 1..=n {
        let mut v = vec![vec![]; rows];
        let mut acc = 0.0;
        for (i, a) in asp.iter().enumerate() {
            let k = ((acc + a / 2.0) / total * rows as f32) as usize;
            v[k.min(rows - 1)].push(i);
            acc += a;
        }
        v.retain(|r| !r.is_empty());
        let mut h = (area.h - (v.len() - 1) as f32 * GAP) / v.len() as f32 - HEAD;
        for row in &v {
            let sum: f32 = row.iter().map(|i| asp[*i]).sum();
            h = h.min((area.w - (row.len() - 1) as f32 * GAP) / sum);
        }
        if h > best.0 {
            best = (h, v);
        }
    }
    // Con pocas ventanas no llenan la pantalla.
    let h = best.0.min(area.h * 0.62);
    let mut out = vec![R::default(); n];
    let tall = best.1.len() as f32 * (h + HEAD + GAP) - GAP;
    let mut y = area.y + (area.h - tall) / 2.0;
    for row in &best.1 {
        let wide: f32 = row.iter().map(|i| asp[*i] * h + GAP).sum::<f32>() - GAP;
        let mut x = area.x + (area.w - wide) / 2.0;
        for i in row {
            out[*i] = r(x, y, asp[*i] * h, h + HEAD);
            x += asp[*i] * h + GAP;
        }
        y += h + HEAD + GAP;
    }
    out
}

impl Vista {
    fn px(&self, q: R) -> RECT {
        let k = self.canvas.scale;
        RECT {
            left: (q.x * k).round() as i32,
            top: (q.y * k).round() as i32,
            right: ((q.x + q.w) * k).round() as i32,
            bottom: ((q.y + q.h) * k).round() as i32,
        }
    }

    unsafe fn place_thumb(&self, t: isize, q: R) {
        let _ = DwmUpdateThumbnailProperties(
            t,
            &DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: self.px(q),
                opacity: 255,
                fVisible: TRUE,
                ..Default::default()
            },
        );
    }

    fn clear(&mut self) {
        for t in self.cards.iter().map(|c| c.thumb).chain(self.minis.drain(..)).filter(|t| *t != 0) {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
        }
        self.cards.clear();
        self.desks.clear();
    }

    fn moving(&self) -> Option<usize> {
        self.press.as_ref().filter(|p| p.moving).map(|p| p.card)
    }

    /// Escritorio (o uno nuevo) bajo el punto.
    fn hit_desk(&self, x: f32, y: f32) -> Option<Hit> {
        // El nombre también cuenta.
        let grow = |q: R| r(q.x - 6.0, q.y - 30.0, q.w + 12.0, q.h + 38.0);
        if let Some(i) = self.desks.iter().position(|d| grow(d.at).has(x, y)) {
            return Some(Hit::Desk(i));
        }
        grow(self.new).has(x, y).then_some(Hit::New)
    }

    /// Lleva la miniatura con el puntero. Falso si no se está arrastrando.
    fn drag(&mut self, x: f32, y: f32) -> bool {
        let Some(p) = &mut self.press else { return false };
        let start = !p.moving && (x - p.from.0).hypot(y - p.from.1) > 6.0;
        if !p.moving && !start {
            return false;
        }
        p.moving = true;
        let i = p.card;
        let Some(c) = self.cards.get_mut(i) else { return false };
        if start && c.thumb != 0 {
            // De nuevo, para que quede por encima de las demás.
            unsafe {
                let _ = DwmUnregisterThumbnail(c.thumb);
                c.thumb = DwmRegisterThumbnail(self.hwnd, hwnd(c.hwnd)).unwrap_or(0);
            }
        }
        let (at, thumb) = (c.at, c.thumb);
        if thumb != 0 {
            let k = (self.new.w * 0.8 / at.w).min(1.0);
            let (w, h) = ((at.w - 12.0) * k, (at.h - HEAD - 6.0) * k);
            unsafe { self.place_thumb(thumb, r(x - w / 2.0, y - h / 2.0, w, h)) };
        }
        let hot = self.hit_desk(x, y);
        if start || hot != self.hot {
            self.hot = hot;
            self.note = None;
            self.draw();
        }
        true
    }

    /// Suelta la tarjeta y la devuelve a su sitio. Da la ventana y dónde cayó.
    fn drop_card(&mut self) -> Option<(isize, Option<Hit>)> {
        let p = self.press.take().filter(|p| p.moving)?;
        let c = self.cards.get(p.card)?;
        if c.thumb != 0 {
            unsafe { self.place_thumb(c.thumb, r(c.at.x + 6.0, c.at.y + HEAD, c.at.w - 12.0, c.at.h - HEAD - 6.0)) };
        }
        let out = (c.hwnd, self.hot.take());
        self.draw();
        Some(out)
    }

    /// Lee ventanas y escritorios. Solo rehace las miniaturas si algo cambió.
    fn update(&mut self) {
        if self.press.is_some() {
            return;
        }
        let Some(wins) = with_dock(|d| {
            let wins = d.scanner.scan();
            wins.into_iter().map(|w| (d.win_icon(w.hwnd), w)).collect::<Vec<_>>()
        }) else {
            return;
        };
        let (mut ids, mut cur) = desktops();
        let mut away = away(&ids);
        if apps::demo().is_some() {
            ids.truncate(2);
            cur = 0;
            away.clear();
        }
        let sig = format!("{:?} {ids:?} {cur} {away:?}", wins.iter().map(|(_, w)| (w.hwnd, w.minimized)).collect::<Vec<_>>());
        if sig == self.sig {
            let mut changed = false;
            for (c, (_, w)) in self.cards.iter_mut().zip(&wins) {
                if c.title != w.title {
                    c.title = w.title.clone();
                    changed = true;
                }
            }
            if changed {
                self.draw();
            }
            return;
        }
        self.sig = sig;
        self.clear();
        self.hot = None;
        self.sel = self.sel.filter(|s| *s < wins.len());

        let k = self.canvas.scale;
        let (mw, mh) = (self.canvas.w as f32 / k, self.canvas.h as f32 / k);
        let left = (self.work.left - self.mon.left) as f32 / k;
        let right = (self.work.right - self.mon.left) as f32 / k;
        let bottom = (self.work.bottom - self.mon.top) as f32 / k;
        let n = ids.len() as f32;
        let dw = ((right - left - 64.0) / (n + 1.0) - 18.0).clamp(60.0, 190.0);
        let dh = dw * mh / mw;
        let strip_h = dh + 48.0;
        self.strip = r(left + 12.0, bottom - 12.0 - strip_h, right - left - 24.0, strip_h);

        // Ventanas del escritorio actual.
        for (icon, w) in wins {
            let (mut thumb, mut size) = (0, (16.0, 10.0));
            unsafe {
                if let Ok(t) = DwmRegisterThumbnail(self.hwnd, hwnd(w.hwnd)) {
                    // Una app que arrancó minimizada solo tiene la barra de título.
                    match DwmQueryThumbnailSourceSize(t) {
                        Ok(s) if s.cx > 0 && s.cy > if w.minimized { 60 } else { 0 } => {
                            thumb = t;
                            size = (s.cx as f32, s.cy as f32);
                        }
                        _ => {
                            let _ = DwmUnregisterThumbnail(t);
                        }
                    }
                }
            }
            let at = r(0.0, 0.0, size.0, size.1);
            self.cards.push(Card { hwnd: w.hwnd, title: w.title, icon, thumb, at });
        }
        let asp: Vec<f32> = self.cards.iter().map(|c| (c.at.w / c.at.h).clamp(0.7, 2.6)).collect();
        let area = r(left + 60.0, 64.0, right - left - 120.0, self.strip.y - 64.0 - 20.0);
        for (c, q) in self.cards.iter_mut().zip(pack(&asp, area)) {
            c.at = q;
        }
        for c in &self.cards {
            if c.thumb != 0 {
                unsafe { self.place_thumb(c.thumb, r(c.at.x + 6.0, c.at.y + HEAD, c.at.w - 12.0, c.at.h - HEAD - 6.0)) };
            }
        }

        // Tira de escritorios, con sus ventanas en pequeño.
        let wide = (n + 1.0) * (dw + 18.0) - 18.0;
        let mut x = self.strip.x + (self.strip.w - wide) / 2.0;
        for (i, id) in ids.iter().enumerate() {
            let at = r(x, self.strip.y + 34.0, dw, dh);
            x += dw + 18.0;
            let name = reg_text(&format!("{DESKTOPS}\\Desktops\\{{{id:?}}}"), w!("Name"));
            let name = if name.is_empty() || apps::demo().is_some() { format!("Escritorio {}", i + 1) } else { name };
            self.desks.push(Desk { id: *id, name, paper: paper(id), current: i == cur, at });
            let mut list: Vec<isize> = away.iter().filter(|a| a.1 == i).map(|a| a.0).collect();
            if i == cur {
                list = self.cards.iter().filter(|c| c.thumb != 0).map(|c| c.hwnd).collect();
            }
            // De la más lejana a la más cercana.
            for h in list.into_iter().rev() {
                unsafe {
                    let mut q = RECT::default();
                    if GetWindowRect(hwnd(h), &mut q).is_err() {
                        continue;
                    }
                    let f = |v: i32, o: i32, k: f32, max: f32| ((v - o) as f32 * k).clamp(0.0, max);
                    let s = dw / (self.mon.right - self.mon.left) as f32;
                    let (x0, x1) = (f(q.left, self.mon.left, s, dw), f(q.right, self.mon.left, s, dw));
                    let (y0, y1) = (f(q.top, self.mon.top, s, dh), f(q.bottom, self.mon.top, s, dh));
                    if x1 - x0 < 2.0 || y1 - y0 < 2.0 {
                        continue;
                    }
                    if let Ok(t) = DwmRegisterThumbnail(self.hwnd, hwnd(h)) {
                        self.place_thumb(t, r(at.x + x0, at.y + y0, x1 - x0, y1 - y0));
                        self.minis.push(t);
                    }
                }
            }
        }
        self.new = r(x, self.strip.y + 34.0, dw, dh);
        self.draw();
    }

    fn close_box(q: R) -> R {
        r(q.x + q.w - 32.0, q.y + 4.0, 26.0, 26.0)
    }

    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        if let Some(i) = self.cards.iter().position(|c| c.at.has(x, y)) {
            return Some(if Self::close_box(self.cards[i].at).has(x, y) { Hit::Close(i) } else { Hit::Card(i) });
        }
        self.hit_desk(x, y)
    }

    fn draw(&mut self) {
        let moving = self.moving();
        let note = self.note;
        let (bg, card, ink) = if self.dark { (0x14161B, 0x2B2E36, 0xFFFFFF) } else { (0xE9EEF6, 0xFFFFFF, 0x1B1C20) };
        let accent = rgba(self.accent, 1.0);
        let (hot, sel) = (self.hot, self.sel);
        let c = &mut self.canvas;
        c.begin(rgba(bg, 1.0));
        let all = r(0.0, 0.0, c.w as f32 / c.scale, c.h as f32 / c.scale);
        if let Some(im) = self.desks.iter().find(|d| d.current).and_then(|d| d.paper.as_ref()) {
            c.backdrop(im, all);
            c.rr(all, 0.0, rgba(bg, 0.42));
        }
        for (i, w) in self.cards.iter().enumerate() {
            if moving == Some(i) {
                // Su hueco, mientras se lleva a otro escritorio.
                c.rr(w.at, 8.0, rgba(card, 0.25));
                continue;
            }
            let over = hot == Some(Hit::Card(i)) || hot == Some(Hit::Close(i));
            if over || sel == Some(i) {
                c.rr_line(w.at.inset(-3.0), 11.0, accent, 3.0);
            }
            c.rr(w.at, 8.0, rgba(card, if over { 1.0 } else { 0.92 }));
            let mut x = w.at.x + 10.0;
            if let Some(im) = &w.icon {
                c.image(im, r(x, w.at.y + 9.0, 16.0, 16.0), 0.0, 1.0);
                x += 24.0;
            }
            let end = w.at.x + w.at.w - if over { 36.0 } else { 10.0 };
            c.text(&w.title, r(x, w.at.y, (end - x).max(0.0), HEAD), 12.5, false, Align::Left, rgba(ink, 0.95));
            if over {
                let b = Self::close_box(w.at);
                let red = hot == Some(Hit::Close(i));
                if red {
                    c.rr(b, 5.0, rgba(0xC42B1C, 1.0));
                }
                c.glyph('\u{E8BB}', b, 10.0, rgba(if red { 0xFFFFFF } else { ink }, 1.0));
            }
            if w.thumb == 0 {
                // Windows no tiene imagen de ella.
                let q = r(w.at.x + 6.0, w.at.y + HEAD, w.at.w - 12.0, w.at.h - HEAD - 6.0);
                c.rr(q, 5.0, rgba(ink, 0.06));
                let s = (q.h * 0.42).min(72.0);
                if let Some(im) = &w.icon {
                    c.image(im, r(q.x + (q.w - s) / 2.0, q.y + (q.h - s) / 2.0 - 8.0, s, s), 0.0, 1.0);
                }
                c.text("Sin vista previa", r(q.x, q.y + (q.h + s) / 2.0 - 4.0, q.w, 20.0), 11.5, false, Align::Center, rgba(ink, 0.6));
            }
        }
        if self.cards.is_empty() {
            let q = r(self.strip.x, 0.0, self.strip.w, self.strip.y);
            c.text("No hay ventanas abiertas en este escritorio", q, 16.0, false, Align::Center, rgba(ink, 0.8));
        }
        if let Some(t) = note {
            c.text(t, r(self.strip.x, 30.0, self.strip.w, 28.0), 13.5, false, Align::Center, rgba(ink, 0.95));
        }
        c.rr(self.strip, 10.0, rgba(card, 0.55));
        for (i, d) in self.desks.iter().enumerate() {
            let over = hot == Some(Hit::Desk(i));
            c.text(&d.name, r(d.at.x, d.at.y - 27.0, d.at.w, 24.0), 12.5, d.current, Align::Left, rgba(ink, 0.95));
            c.rr(d.at, 4.0, rgba(0x20242C, 1.0));
            if let Some(im) = &d.paper {
                c.clip(d.at);
                // Recortada para llenar, no encajada.
                let m = &im.mips[0];
                let k = (d.at.w / m.w as f32).max(d.at.h / m.h as f32);
                let (w, h) = (m.w as f32 * k, m.h as f32 * k);
                c.image(im, r(d.at.x + (d.at.w - w) / 2.0, d.at.y + (d.at.h - h) / 2.0, w, h), 0.0, 1.0);
                c.unclip();
            }
            if d.current || over {
                c.rr_line(d.at.inset(-2.5), 6.0, if d.current || moving.is_some() { accent } else { rgba(ink, 0.5) }, 2.5);
            }
        }
        let over = hot == Some(Hit::New);
        c.text("Nuevo escritorio", r(self.new.x, self.new.y - 27.0, self.new.w, 24.0), 12.5, false, Align::Left, rgba(ink, 0.95));
        c.rr(self.new, 4.0, rgba(ink, if over { 0.2 } else { 0.1 }));
        c.glyph('\u{E710}', self.new, 18.0, rgba(ink, 0.9));
        c.end();
        unsafe {
            let _ = InvalidateRect(self.hwnd, None, false);
        }
    }

    fn step(&mut self, vk: VIRTUAL_KEY) {
        let n = self.cards.len();
        if n == 0 {
            return;
        }
        let Some(s) = self.sel else {
            self.sel = Some(0);
            return self.draw();
        };
        let mid = |i: usize| (self.cards[i].at.x + self.cards[i].at.w / 2.0, self.cards[i].at.y);
        let (x, y) = mid(s);
        let vertical = |down: bool| {
            (0..n)
                .filter(|i| if down { mid(*i).1 > y + 1.0 } else { mid(*i).1 < y - 1.0 })
                .min_by(|a, b| {
                    let d = |i: usize| (mid(i).1 - y).abs() * 10.0 + (mid(i).0 - x).abs();
                    d(*a).total_cmp(&d(*b))
                })
        };
        self.sel = match vk {
            VK_LEFT => Some((s + n - 1) % n),
            VK_UP => vertical(false).or(Some(s)),
            VK_DOWN => vertical(true).or(Some(s)),
            _ => Some((s + 1) % n),
        };
        self.draw();
    }
}

/// Ventanas de los demás escritorios: (ventana, índice del escritorio).
fn away(ids: &[GUID]) -> Vec<(isize, usize)> {
    unsafe {
        let Ok(m) = CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER) else {
            return vec![];
        };
        apps::windows_elsewhere()
            .into_iter()
            .filter_map(|h| {
                let id = m.GetWindowDesktopId(hwnd(h)).ok()?;
                Some((h, ids.iter().position(|i| *i == id)?))
            })
            .collect()
    }
}

// ------------------------------------------------------ ventana

/// Tecla que no existe en ningún teclado.
const NEUTRAL: VIRTUAL_KEY = VIRTUAL_KEY(0xFF);
/// Tab está pulsado y su pulsación nos la quedamos.
static HELD: AtomicBool = AtomicBool::new(false);
/// Propiedad de la ventana del dock mientras quiera Win + Tab.
const PROP: PCWSTR = w!("IstmoraWinTab");

/// Elige si Win + Tab abre esta vista o la de Windows.
pub fn take_win_tab(on: bool) {
    let h = hwnd(crate::MAIN_HWND.load(Ordering::Relaxed));
    unsafe {
        if on {
            let _ = SetPropW(h, PROP, HANDLE(1 as *mut _));
        } else {
            let _ = RemovePropW(h, PROP);
        }
    }
}

/// Se lo pide al dock. `false` si no está o no quiere Win + Tab.
unsafe fn ask() -> bool {
    FindWindowW(crate::DOCK_CLASS, None)
        .is_ok_and(|h| !GetPropW(h, PROP).is_invalid() && PostMessageW(h, crate::WM_VISTA, WPARAM(0), LPARAM(0)).is_ok())
}

/// Pasa al primer plano. Windows solo lo permite a quien acaba de generar entrada:
/// vale un movimiento de ratón nulo. Si aun así se niega, encima de todo y bajo el dock.
unsafe fn to_front(h: HWND) {
    SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], std::mem::size_of::<INPUT>() as i32);
    let _ = SetForegroundWindow(h);
    if GetForegroundWindow() != h {
        let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        with_dock(|d| d.topmost());
    }
}

/// Vigila Win + Tab, que Windows no deja registrar como atajo normal. Corre en el proceso
/// vigilante: la isla lee el teclado directamente (Bloq Mayús), y con una ventana de ese
/// mismo proceso delante Windows no avisa a sus interceptores.
pub fn watch_keys() {
    std::thread::spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let hook = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), crate::instance(), 0);
        let mut cur = hook();
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_front), 0, 0, WINEVENT_OUTOFCONTEXT);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            if m.message == WM_APP + 1 {
                // Windows llama antes al último en llegar. Si el de la isla va delante y la
                // ventana activa es nuestra, no llega a llamar a este: hay que ser el primero.
                if let Ok(new) = hook() {
                    if let Ok(old) = std::mem::replace(&mut cur, Ok(new)) {
                        let _ = UnhookWindowsHookEx(old);
                    }
                }
            } else if m.message == WM_APP {
                // Una tecla sin uso: si no, al soltar Win se abriría Inicio.
                apps::chord(&[NEUTRAL]);
            }
        }
    });
}

unsafe extern "system" fn on_front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let _ = PostThreadMessageW(GetCurrentThreadId(), WM_APP + 1, WPARAM(0), LPARAM(0));
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        if k.vkCode == NEUTRAL.0 as u32 && k.dwExtraInfo == apps::OWN_KEYS {
            // Directa a Windows: si otro vigilante la retrasara, Win se soltaría antes.
            return LRESULT(0);
        }
        if k.vkCode == VK_TAB.0 as u32 && k.dwExtraInfo != apps::OWN_KEYS {
            let down = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
            if matches!(w.0 as u32, WM_KEYUP | WM_SYSKEYUP) {
                if HELD.swap(false, Ordering::Relaxed) {
                    return LRESULT(1);
                }
            } else if HELD.load(Ordering::Relaxed) {
                return LRESULT(1); // repetición al mantenerla pulsada
            } else if (down(VK_LWIN) || down(VK_RWIN)) && !down(VK_CONTROL) && !down(VK_MENU) && !down(VK_SHIFT) && ask() {
                HELD.store(true, Ordering::Relaxed);
                // La tecla se pulsa al salir de aquí, para no retener el teclado.
                let _ = PostThreadMessageW(GetCurrentThreadId(), WM_APP, WPARAM(0), LPARAM(0));
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// Abre la vista, o la cierra si ya está abierta.
pub fn toggle() {
    if is_open() {
        return close(true);
    }
    let Some((scale, mon, dark, accent, prev)) = with_dock(|d| (d.scale, d.mon, d.dark, d.accent, d.foreground)) else { return };
    let Ok(mut canvas) = Canvas::new() else { return };
    let (w, h) = (mon.right - mon.left, mon.bottom - mon.top);
    canvas.resize(w, h, scale);
    unsafe {
        let Ok(hw) = CreateWindowExW(
            // Sin TOPMOST: así el dock y la isla quedan delante desde el primer instante.
            WS_EX_TOOLWINDOW,
            CLASS,
            w!("Vista de tareas"),
            WS_POPUP,
            mon.left,
            mon.top,
            w,
            h,
            None,
            None,
            crate::instance(),
            None,
        ) else {
            return;
        };
        let set = |a: DWMWINDOWATTRIBUTE, v: i32| {
            let _ = DwmSetWindowAttribute(hw, a, &v as *const _ as *const _, 4);
        };
        set(DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0);
        set(DWMWA_TRANSITIONS_FORCEDISABLED, 1);

        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(hw, MONITOR_DEFAULTTOPRIMARY), &mut mi);
        let mut v = Vista {
            hwnd: hw,
            press: None,
            down: None,
            note: None,
            canvas,
            mon,
            work: mi.rcWork,
            dark,
            accent,
            prev,
            cards: vec![],
            desks: vec![],
            minis: vec![],
            strip: R::default(),
            new: R::default(),
            hot: None,
            sel: None,
            sig: String::new(),
        };
        v.update();
        VISTA.with(|s| *s.borrow_mut() = Some(v));
        OPEN.store(hw.0 as isize, Ordering::Relaxed);
        let _ = ShowWindow(hw, SW_SHOWNOACTIVATE);
        let _ = UpdateWindow(hw);
        to_front(hw);
        with_dock(|d| d.dirty = true);
        SetTimer(hw, 1, 400, None);
    }
}

fn close(back: bool) {
    let Some(mut v) = VISTA.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take())) else { return };
    OPEN.store(0, Ordering::Relaxed);
    v.clear();
    unsafe {
        if back && GetForegroundWindow() == v.hwnd && crate::dock::is_window(v.prev) {
            let _ = SetForegroundWindow(hwnd(v.prev));
        }
        let _ = DestroyWindow(v.hwnd);
    }
}

fn act(h: Option<Hit>) {
    let cur = with(|v| v.desks.iter().position(|d| d.current).unwrap_or(0)).unwrap_or(0);
    match h {
        Some(Hit::Card(i)) => {
            if let Some(Some(w)) = with(|v| v.cards.get(i).map(|c| c.hwnd)) {
                // Antes de cerrar: mientras estamos delante, Windows deja ceder el foco.
                apps::activate(w);
            }
            close(false);
        }
        Some(Hit::Close(i)) => {
            if let Some(Some(w)) = with(|v| v.cards.get(i).map(|c| c.hwnd)) {
                apps::close(w);
            }
        }
        Some(Hit::Desk(i)) => {
            close(i == cur);
            go(cur, i);
        }
        Some(Hit::New) => {
            close(false);
            apps::chord(&[VK_LWIN, VK_CONTROL, VK_D]);
        }
        None => close(true),
    }
}

const NO_MOVE: &str = "Windows no ha dejado mover esta ventana. Con clic derecho en el botón de Vista de tareas puedes abrir la suya.";

/// Lleva la ventana al escritorio donde se soltó. Fuera del préstamo: el Explorador responde
/// a la llamada y, mientras, llegan mensajes a esta misma ventana.
fn drop_on(w: isize, hit: Option<Hit>) {
    match hit {
        Some(Hit::Desk(i)) => {
            let Some(Some(id)) = with(|v| v.desks.get(i).filter(|d| !d.current).map(|d| d.id)) else { return };
            let moved = crate::escritorios::move_to(hwnd(w), &id).is_ok();
            with(|v| {
                if moved && v.prev == w {
                    // Volver a ella al cerrar cambiaría de escritorio.
                    v.prev = 0;
                }
                v.note = (!moved).then_some(NO_MOVE);
                v.update();
                v.draw();
            });
        }
        Some(Hit::New) => {
            let before = desktops().0;
            close(false);
            apps::chord(&[VK_LWIN, VK_CONTROL, VK_D]);
            std::thread::spawn(move || unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                for _ in 0..30 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if let Some(id) = desktops().0.into_iter().find(|i| !before.contains(i)) {
                        if crate::escritorios::move_to(hwnd(w), &id).is_ok() {
                            apps::activate(w);
                        }
                        break;
                    }
                }
                CoUninitialize();
            });
        }
        _ => {}
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let at = || {
        let k = with(|v| v.canvas.scale).unwrap_or(1.0);
        ((l.0 & 0xFFFF) as i16 as f32 / k, ((l.0 >> 16) & 0xFFFF) as i16 as f32 / k)
    };
    match m {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with(|v| v.canvas.blit(dc));
            let _ = EndPaint(h, &ps);
        }
        WM_MOUSEMOVE => {
            let (x, y) = at();
            with(|v| {
                if v.drag(x, y) {
                    return;
                }
                let hot = v.hit(x, y);
                if hot != v.hot {
                    v.hot = hot;
                    v.draw();
                }
            });
        }
        WM_LBUTTONDOWN => {
            let (x, y) = at();
            with(|v| {
                let hit = v.hit(x, y);
                v.down = Some(hit);
                if let Some(Hit::Card(card)) = hit {
                    v.press = Some(Press { card, from: (x, y), moving: false });
                }
            });
            SetCapture(h);
        }
        WM_LBUTTONUP => {
            let (x, y) = at();
            let Some((down, dropped)) = with(|v| (v.down.take(), v.drop_card())) else { return LRESULT(0) };
            let _ = ReleaseCapture();
            if let Some((w, hit)) = dropped {
                drop_on(w, hit);
            } else if let Some(hit) = with(|v| v.hit(x, y)).filter(|h| down == Some(*h)) {
                act(hit);
            }
        }
        WM_CAPTURECHANGED => {
            with(|v| {
                v.down = None;
                v.drop_card();
            });
        }
        WM_MBUTTONUP => {
            let (x, y) = at();
            if let Some(Some(Hit::Card(i))) = with(|v| v.hit(x, y)) {
                act(Some(Hit::Close(i)));
            }
        }
        WM_KEYDOWN => match VIRTUAL_KEY(w.0 as u16) {
            // Durante un arrastre, solo lo cancela.
            VK_ESCAPE if with(|v| v.drop_card()).flatten().is_some() => {
                let _ = ReleaseCapture();
            }
            VK_ESCAPE => close(true),
            VK_RETURN | VK_SPACE => {
                if let Some(Some(i)) = with(|v| v.sel) {
                    act(Some(Hit::Card(i)));
                }
            }
            VK_DELETE => {
                if let Some(Some(i)) = with(|v| v.sel) {
                    act(Some(Hit::Close(i)));
                }
            }
            k @ (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB) => {
                with(|v| v.step(k));
            }
            _ => {}
        },
        WM_TIMER => {
            with(|v| v.update());
        }
        // Se ha pasado a otra ventana, desde aquí, desde el dock o con el teclado.
        WM_ACTIVATE if w.0 & 0xFFFF == WA_INACTIVE as usize => close(false),
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_ventanas_caben_sin_pisarse() {
        let area = r(60.0, 64.0, 1400.0, 520.0);
        for n in [1usize, 2, 5, 9, 24] {
            let asp: Vec<f32> = (0..n).map(|i| [1.78, 1.0, 0.7, 2.6][i % 4]).collect();
            let v = pack(&asp, area);
            for (i, a) in v.iter().enumerate() {
                assert!(a.w > 10.0 && a.h > HEAD, "{n}: {a:?}");
                assert!(a.x >= area.x - 0.5 && a.x + a.w <= area.x + area.w + 0.5, "{n}: {a:?}");
                assert!(a.y >= area.y - 0.5 && a.y + a.h <= area.y + area.h + 0.5, "{n}: {a:?}");
                for b in &v[i + 1..] {
                    assert!(a.x + a.w <= b.x + 0.5 || b.x + b.w <= a.x + 0.5 || a.y + a.h <= b.y + 0.5 || b.y + b.h <= a.y + 0.5);
                }
            }
        }
        assert!(pack(&[], area).is_empty());
    }
}

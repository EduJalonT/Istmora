//! Estado del dock: elementos, disposición, animación y dibujo.
use crate::apps::{self, hwnd, Scanner, Win};
use crate::config::*;
use crate::gfx::*;
use crate::style::{self, Style};
use crate::{icons, taskbar, Act};
use isla::glass::Piece;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;

use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const GAP: f32 = 8.0;
// 30 de icono + 2*6 + 2*3 = 48, la altura de la barra de Windows 11.
pub const PAD: f32 = 6.0;
pub const MARGIN: f32 = 3.0;
/// Línea fina dentro de un módulo.
const SEP: f32 = 13.0;
/// Hueco entre dos módulos, incluido el margen interior de ambos.
const SPLIT: f32 = 2.0 * PAD + 7.0;
/// Del extremo de la pantalla al primer icono, con las regiones en los bordes.
const EDGE: f32 = PAD + 6.0;
const MAX_RECENTS: usize = 3;
/// Desde cuántas ventanas minimizadas se agrupan.
const GROUP_FROM: usize = 4;
/// Alcance de la ampliación, en celdas a cada lado del cursor.
const REACH: f32 = 2.7;

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Explorer,
    Start,
    Widgets,
    /// Apps de la bandeja que Windows deja a la vista.
    TrayShown,
    TaskView,
    App(Pin),
    Sep,
    /// Fin de un módulo y comienzo del siguiente.
    Split,
    /// Igual, pero ocupa todo el hueco hasta la región siguiente.
    Wide,
    Folder(String),
    /// Un archivo suelto: se abre con su app.
    File(String),
    MinWin(isize),
    /// Todas las minimizadas en un icono, con su número.
    MinGroup,
    Trash,
    Tray,
    /// La Configuración de Windows.
    WinSettings,
    Settings,
}

impl Kind {
    /// Lo que no es un icono: ancho propio y sin clics.
    pub fn gap(&self) -> Option<f32> {
        match self {
            Kind::Sep => Some(SEP),
            Kind::Split | Kind::Wide => Some(SPLIT),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub wins: Vec<Win>,
    /// Posición en `config.pins` si está anclado.
    pub pin: Option<usize>,
    pub badge: u32,
    pub attention: bool,
    appear: f32,
    dying: bool,
    bounce: Option<(Instant, f32)>,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Slot {
    pub base: f32,
    pub center: f32,
    pub size: f32,
    width: f32,
}

pub struct Drag {
    pub id: String,
    pub start: (f32, f32),
    pub active: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum DropHint {
    None,
    OnItem(String),
    PinAt(usize),
    /// Una carpeta o un archivo para la región derecha.
    AddFolder,
}

/// Un monitor: su sitio en píxeles y su escala.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Screen {
    rect: RECT,
    scale: f32,
}

/// Lo que tiene cada monitor por separado; lo demás es común. Lo del activo (el último que
/// recibió el ratón) está en `Dock`, y lo de los otros espera aquí.
struct View {
    hwnd: HWND,
    canvas: Canvas,
    scale: f32,
    mon: RECT,
    win: (f32, f32),
    origin: (i32, i32),
    edge_off: i32,
    appbar: bool,
    bar: RECT,
    mouse: Option<(f32, f32)>,
    drag: Option<Drag>,
    drop: DropHint,
    dropping: bool,
    kbd: Option<usize>,
    t: f32,
    shown: f32,
    fullscreen: bool,
    covered: bool,
    redraw: bool,
    focus: f32,
    glass: Option<isla::glass::Glass>,
}

impl View {
    /// Abre la ventana del dock de otro monitor.
    fn open() -> windows::core::Result<View> {
        let canvas = Canvas::new()?;
        let hwnd = window(crate::DOCK_CLASS_2)?;
        crate::drop::register(hwnd);
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(View {
            hwnd,
            canvas,
            scale: 1.0,
            mon: RECT::default(),
            win: (0.0, 0.0),
            origin: (0, 0),
            edge_off: 0,
            appbar: false,
            bar: RECT::default(),
            mouse: None,
            drag: None,
            drop: DropHint::None,
            dropping: false,
            kbd: None,
            t: 0.0,
            shown: 0.0,
            fullscreen: false,
            covered: false,
            redraw: true,
            focus: 0.0,
            glass: isla::glass::Glass::new().ok(),
        })
    }

    fn close(self) {
        if self.appbar {
            remove_bar(self.hwnd);
        }
        unsafe {
            let _ = windows::Win32::System::Ole::RevokeDragDrop(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// La ventana de un dock, todavía sin sitio.
pub fn window(class: windows::core::PCWSTR) -> windows::core::Result<HWND> {
    unsafe {
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            class,
            windows::core::w!("Istmora"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            crate::instance(),
            None,
        )
    }
}

fn remove_bar(h: HWND) {
    let mut d = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, hWnd: h, ..Default::default() };
    crate::tray::appbar(ABM_REMOVE, &mut d);
}

/// Solo en las pruebas: `monitores.txt`, con un rectángulo por línea, hace de varios monitores.
fn fake_screens() -> Option<Vec<RECT>> {
    if !cfg!(feature = "sim") {
        return None;
    }
    let s = std::fs::read_to_string(base_dir().join("monitores.txt")).ok()?;
    let one = |l: &str| {
        let v: Vec<i32> = l.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        (v.len() == 4).then(|| RECT { left: v[0], top: v[1], right: v[2], bottom: v[3] })
    };
    Some(s.lines().filter_map(one).collect())
}

/// Los monitores, con el principal delante y los demás de izquierda a derecha.
fn screens(all: bool) -> Vec<Screen> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        (*(l.0 as *mut Vec<HMONITOR>)).push(m);
        TRUE
    }
    let read = |m: HMONITOR| unsafe {
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut mi).as_bool() {
            return None;
        }
        let (mut dx, mut dy) = (0, 0);
        use windows::Win32::UI::HiDpi::*;
        let scale = match GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) {
            Ok(_) => dx as f32 / 96.0,
            Err(_) => GetDpiForSystem() as f32 / 96.0,
        };
        Some((mi.dwFlags & 1 != 0, Screen { rect: mi.rcMonitor, scale }))
    };
    let main = unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) };
    let mut v: Vec<HMONITOR> = vec![];
    if all {
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut v as *mut _ as isize));
        }
    }
    if !v.contains(&main) {
        v.push(main);
    }
    let mut v: Vec<(bool, Screen)> = v.into_iter().filter_map(read).collect();
    if let (Some(f), Some((_, s))) = (fake_screens(), v.first().copied()) {
        v = f.into_iter().enumerate().map(|(n, rect)| (n == 0, Screen { rect, ..s })).collect();
        v.truncate(if all { v.len() } else { 1 });
    }
    order(v)
}

fn order(mut v: Vec<(bool, Screen)>) -> Vec<Screen> {
    v.sort_by_key(|(main, s)| (!main, s.rect.left, s.rect.top));
    v.into_iter().map(|s| s.1).collect()
}

fn overlap(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

pub struct Dock {
    /// Los monitores que no son el activo.
    others: Vec<View>,
    screens: Vec<Screen>,
    pub hwnd: HWND,
    pub cfg: Config,
    pub canvas: Canvas,
    pub items: Vec<Item>,
    pub scanner: Scanner,
    pub queue: Vec<Act>,
    /// Orden de las ventanas minimizadas: el de llegada, salvo que se arrastren.
    min_order: Vec<isize>,
    icons: HashMap<String, Option<Rc<Image>>>,
    pub scale: f32,
    /// Monitor en píxeles y tamaño de la ventana en DIP.
    pub mon: RECT,
    pub win: (f32, f32),
    pub origin: (i32, i32),
    edge_off: i32,
    appbar: bool,
    /// Lo que reserva del borde de la pantalla.
    bar: RECT,
    /// Una ventana ocupa el sitio del dock.
    covered: bool,
    /// Hay que redibujar este monitor; `dirty` es para todos.
    pub redraw: bool,
    /// Último punto del cursor a lo largo del dock.
    focus: f32,
    /// Se pulsó en el hueco junto al dock.
    pub gap_press: bool,
    pub mouse: Option<(f32, f32)>,
    pub drag: Option<Drag>,
    pub drop: DropHint,
    pub dropping: bool,
    pub kbd: Option<usize>,
    pub busy: bool,
    t: f32,
    shown: f32,
    pub fullscreen: bool,
    pub dirty: bool,
    last: Instant,
    pub trash_full: bool,
    pub foreground: isize,
    flashed: HashSet<isize>,
    pub dark: bool,
    pub accent: u32,
    style: Style,
    /// El cristal de debajo; `None` si Windows no lo permite.
    pub glass: Option<isla::glass::Glass>,
    sig: String,
    launching: HashMap<String, Instant>,
}

impl Dock {
    pub fn new(hwnd: HWND, cfg: Config) -> windows::core::Result<Dock> {
        let style = style::of(&cfg, true, true);
        Ok(Dock {
            others: vec![],
            screens: vec![],
            bar: RECT::default(),
            covered: false,
            redraw: true,
            focus: 0.0,
            gap_press: false,
            hwnd,
            cfg,
            style,
            glass: isla::glass::Glass::new().ok(),
            canvas: Canvas::new()?,
            items: vec![],
            scanner: Scanner::default(),
            queue: vec![],
            min_order: vec![],
            icons: HashMap::new(),
            scale: 1.0,
            mon: RECT::default(),
            win: (0.0, 0.0),
            origin: (0, 0),
            edge_off: 0,
            appbar: false,
            mouse: None,
            drag: None,
            drop: DropHint::None,
            dropping: false,
            kbd: None,
            busy: false,
            t: 0.0,
            shown: 0.0,
            fullscreen: false,
            dirty: true,
            last: Instant::now(),
            trash_full: false,
            foreground: 0,
            flashed: HashSet::new(),
            dark: true,
            accent: crate::accent(true),
            sig: String::new(),
            launching: HashMap::new(),
        })
    }

    pub fn push(&mut self, a: Act) {
        self.queue.push(a);
        unsafe {
            let _ = PostMessageW(self.hwnd, crate::WM_ACT, WPARAM(0), LPARAM(0));
        }
    }

    // ------------------------------------------------------ monitores

    fn swap(&mut self, n: usize) {
        let o = &mut self.others[n];
        macro_rules! swap {
            ($($f:ident)*) => { $(std::mem::swap(&mut self.$f, &mut o.$f);)* };
        }
        swap!(hwnd canvas scale mon win origin edge_off appbar bar mouse drag drop dropping kbd t shown fullscreen covered redraw focus glass);
    }

    /// Hace algo en cada monitor, empezando por el activo.
    pub fn each(&mut self, mut f: impl FnMut(&mut Dock)) {
        f(self);
        for n in 0..self.others.len() {
            self.swap(n);
            f(self);
            self.swap(n);
        }
    }

    /// Pasa al dock de esa ventana. Con un menú abierto no se cambia: `false`.
    pub fn select(&mut self, h: HWND) -> bool {
        if self.hwnd == h {
            return true;
        }
        match self.others.iter().position(|o| o.hwnd == h) {
            Some(n) if !self.busy => {
                self.swap(n);
                true
            }
            _ => false,
        }
    }

    fn own(&self, h: HWND) -> bool {
        self.hwnd == h || self.others.iter().any(|o| o.hwnd == h)
    }

    /// Un dock por monitor, y cada uno con su sitio.
    fn sync_views(&mut self) {
        self.screens = screens(self.cfg.all_monitors);
        self.select(hwnd(crate::MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed)));
        let want = self.screens.len().saturating_sub(1);
        while self.others.len() > want {
            self.others.pop().unwrap().close();
        }
        while self.others.len() < want {
            match View::open() {
                Ok(v) => self.others.push(v),
                Err(_) => break,
            }
        }
        if let Some(s) = self.screens.first() {
            (self.mon, self.scale) = (s.rect, s.scale);
        }
        for (o, s) in self.others.iter_mut().zip(self.screens.iter().skip(1)) {
            (o.mon, o.scale) = (s.rect, s.scale);
        }
    }

    /// Por si se conectó o quitó un monitor sin que llegara el aviso, o había un menú abierto.
    pub fn poll_screens(&mut self) {
        if !self.busy && screens(self.cfg.all_monitors) != self.screens {
            self.place();
        }
    }

    pub fn close_others(&mut self) {
        self.others.drain(..).for_each(View::close);
    }

    // ------------------------------------------------------ geometría

    /// Coloca las ventanas y reserva el borde de cada pantalla.
    pub fn place(&mut self) {
        if self.busy {
            return;
        }
        self.sync_views();
        self.each(|d| d.place_view());
        self.dirty = true;
    }

    fn place_view(&mut self) {
        self.reserve();
        let (mw, mh) = (self.mon.right - self.mon.left, self.mon.bottom - self.mon.top);
        let top = self.cfg.size.max(self.cfg.magnified) + PAD + MARGIN;
        let depth = |extra: f32| ((top + extra) * self.scale) as i32;
        let (x, y, w, h) = match self.cfg.position {
            Pos::Bottom => {
                let d = depth(130.0);
                (self.mon.left, self.mon.bottom - self.edge_off - d, mw, d)
            }
            Pos::Left => (self.mon.left + self.edge_off, self.mon.top, depth(270.0), mh),
            Pos::Right => {
                let d = depth(270.0);
                (self.mon.right - self.edge_off - d, self.mon.top, d, mh)
            }
        };
        self.origin = (x, y);
        self.win = (w as f32 / self.scale, h as f32 / self.scale);
        self.canvas.resize(w, h, self.scale);
    }

    fn reserve(&mut self) {
        self.edge_off = 0;
        if self.cfg.hides() || fake_screens().is_some() {
            self.unreserve_view();
            return;
        }
        if !self.appbar {
            let mut d = APPBARDATA {
                cbSize: std::mem::size_of::<APPBARDATA>() as u32,
                hWnd: self.hwnd,
                uCallbackMessage: crate::WM_APPBAR,
                ..Default::default()
            };
            self.appbar = crate::tray::appbar(ABM_NEW, &mut d) != 0;
        }
        let mut d = self.want_bar();
        self.bar = d.rc;
        self.edge_off = match self.cfg.position {
            Pos::Bottom => self.mon.bottom - d.rc.bottom,
            Pos::Left => d.rc.left - self.mon.left,
            Pos::Right => self.mon.right - d.rc.right,
        };
        crate::tray::appbar(ABM_SETPOS, &mut d);
    }

    /// Otra barra se movió: recolocar solo si cambia lo nuestro, o dos docks se avisarían sin fin.
    pub fn bar_moved(&mut self) {
        let mut moved = false;
        self.each(|d| moved |= d.appbar && d.want_bar().rc != d.bar);
        if moved {
            self.place();
        }
    }

    /// El borde que toca reservar, sin pisar otras barras.
    fn want_bar(&self) -> APPBARDATA {
        let mut d = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            hWnd: self.hwnd,
            uCallbackMessage: crate::WM_APPBAR,
            ..Default::default()
        };
        let t = ((self.cfg.size + 2.0 * PAD + 2.0 * MARGIN) * self.scale) as i32;
        d.rc = self.mon;
        d.uEdge = match self.cfg.position {
            Pos::Bottom => ABE_BOTTOM,
            Pos::Left => ABE_LEFT,
            Pos::Right => ABE_RIGHT,
        };
        crate::tray::appbar(ABM_QUERYPOS, &mut d);
        match self.cfg.position {
            Pos::Bottom => d.rc.top = d.rc.bottom - t,
            Pos::Left => d.rc.right = d.rc.left + t,
            Pos::Right => d.rc.left = d.rc.right - t,
        }
        d
    }

    pub fn unreserve(&mut self) {
        self.each(|d| d.unreserve_view());
    }

    fn unreserve_view(&mut self) {
        if self.appbar {
            remove_bar(self.hwnd);
            self.appbar = false;
        }
    }

    pub fn forget_appbar(&mut self) {
        self.each(|d| d.appbar = false);
    }

    /// (posición a lo largo del dock, distancia al borde de pantalla)
    pub fn axes(&self, x: f32, y: f32) -> (f32, f32) {
        match self.cfg.position {
            Pos::Bottom => (x, self.win.1 - y),
            Pos::Left => (y, x),
            Pos::Right => (y, self.win.0 - x),
        }
    }

    fn axis_len(&self) -> f32 {
        if self.cfg.position == Pos::Bottom { self.win.0 } else { self.win.1 }
    }

    /// Rectángulo cuyo centro está en `a` y cuyo borde interior dista `c` del borde de pantalla.
    fn rect(&self, a: f32, c: f32, len: f32, thick: f32) -> R {
        match self.cfg.position {
            Pos::Bottom => r(a - len / 2.0, self.win.1 - c - thick, len, thick),
            Pos::Left => r(c, a - len / 2.0, thick, len),
            Pos::Right => r(self.win.0 - c - thick, a - len / 2.0, thick, len),
        }
    }

    /// Tamaño real de los iconos: se reduce si no caben.
    fn icon_size(&self) -> f32 {
        let (mut icons, mut fixed) = (0.0, 2.0 * PAD);
        for i in &self.items {
            if let Some(w) = i.kind.gap() {
                fixed += w * i.appear;
            } else {
                icons += i.appear;
                fixed += GAP * i.appear;
            }
        }
        let room = self.axis_len() - 24.0 - fixed;
        fit_size(self.cfg.size, self.cfg.magnify.then_some(self.cfg.magnified), icons, room)
    }

    pub fn layout(&self) -> (Vec<Slot>, f32, f32) {
        let s = self.icon_size();
        let mut v: Vec<Slot> = Vec::with_capacity(self.items.len());
        let base_w = |i: &Item| i.kind.gap().unwrap_or(s + GAP) * i.appear;
        // Regiones separadas por un hueco elástico: la primera y la última van a los extremos.
        let mut groups: Vec<std::ops::Range<usize>> = vec![];
        let mut from = 0;
        for (n, i) in self.items.iter().enumerate() {
            if i.kind == Kind::Wide {
                groups.push(from..n);
                from = n + 1;
            }
        }
        groups.push(from..self.items.len());
        let totals: Vec<f32> = groups.iter().map(|g| self.items[g.clone()].iter().map(base_w).sum()).collect();
        let len = self.axis_len();
        let starts = spread(&totals, &totals.iter().map(|t| (len - t) / 2.0).collect::<Vec<_>>(), len, true);
        for i in &self.items {
            v.push(Slot { base: 0.0, center: 0.0, size: s, width: base_w(i) });
        }
        for (g, start) in groups.iter().zip(&starts) {
            let mut x = *start;
            for slot in &mut v[g.clone()] {
                slot.base = x + slot.width / 2.0;
                x += slot.width;
            }
        }
        let m = match (self.kbd, self.mouse) {
            (Some(k), _) => v.get(k).map(|q| q.base),
            (None, Some((x, y))) => Some(self.axes(x, y).0),
            _ => None,
        }
        .unwrap_or(self.focus);
        let big = if self.cfg.magnify { self.cfg.magnified.max(s) } else { s };
        let reach = REACH * (s + GAP);
        let (mut wants, mut grown) = (vec![], vec![]);
        for (n, ((g, start), total)) in groups.iter().zip(&starts).zip(&totals).enumerate() {
            // Si a un lado no hay sitio para crecer, ahí solo se amplía lo que está bajo el
            // cursor: si no, lo de fuera empujaría hacia dentro el icono que se señala.
            let need = REACH / 2.0 * (big - s) + 1.0;
            let side = |free: f32| if groups.len() == 1 { 1.0 } else { (free / need).clamp(0.0, 1.0) };
            let before = side(if n == 0 { 0.0 } else { start - starts[n - 1] - totals[n - 1] - SPLIT });
            let after = side(starts.get(n + 1).map_or(0.0, |next| next - start - total - SPLIT));
            // Cursor dentro de esta región, o en el borde más cercano a él.
            let near = m.clamp(*start, start + total);
            let far = ((m - near).abs() - PAD).max(0.0);
            // El punto bajo el cursor queda fijo: lo ampliado crece a ambos lados.
            let (mut acc, mut sum, mut at) = (*start, 0.0, 0.0);
            for n in g.clone() {
                let i = &self.items[n];
                let w = v[n].width;
                if i.kind.gap().is_none() {
                    let d = (v[n].base - near).abs() + far;
                    let bell = |r: f32| ((d / r).min(1.0) * std::f32::consts::FRAC_PI_2).cos().powi(2);
                    let room = if v[n].base > near { after } else { before };
                    let k = (bell(s + GAP) * (1.0 - room) + bell(reach) * room) * self.t;
                    let size = s + (big - s) * k;
                    v[n].size = size * i.appear;
                    v[n].width = (size + GAP) * i.appear;
                }
                if near >= acc && w > 0.0 {
                    at = sum + v[n].width * ((near - acc) / w).min(1.0);
                }
                acc += w;
                sum += v[n].width;
            }
            wants.push(near - at);
            grown.push(sum);
        }
        let firsts = spread(&grown, &wants, len, false);
        for (g, first) in groups.iter().zip(&firsts) {
            let mut x = *first;
            for slot in &mut v[g.clone()] {
                slot.center = x + slot.width / 2.0;
                x += slot.width;
            }
        }
        // El hueco elástico va del final de una región al principio de la siguiente.
        for (n, g) in groups.iter().enumerate().skip(1) {
            let (a, b) = (firsts[n - 1] + grown[n - 1], firsts[n]);
            let slot = &mut v[g.start - 1];
            slot.center = (a + b) / 2.0;
            slot.base = slot.center;
            slot.width = b - a;
        }
        let last = groups.len() - 1;
        (v, firsts[0] - PAD, firsts[last] + grown[last] + PAD)
    }


    fn thickness(&self) -> f32 {
        self.icon_size() + 2.0 * PAD
    }

    pub fn in_panel(&self, x: f32, y: f32) -> bool {
        let (a, c) = self.axes(x, y);
        let (v, s, e) = self.layout();
        // Entre dos módulos juntos el cursor sigue dentro; en el hueco elástico, no.
        let over = self.modules(&v, s, e).iter().any(|(s, e)| a >= s - 4.0 && a <= e + 4.0);
        (over || self.cfg.hides() && c <= MARGIN + 2.0) && c >= -2.0 && c <= self.thickness() + MARGIN + 2.0
    }

    /// El hueco del borde que el dock deja libre: ahí se muestra el escritorio.
    fn catches_gap(&self) -> bool {
        self.cfg.show_desktop && !self.cfg.hides() && self.shown > 0.5
    }

    pub fn on_gap(&self, x: f32, y: f32) -> bool {
        let c = self.axes(x, y).1;
        self.catches_gap() && c >= -2.0 && c <= self.thickness() + 2.0 * MARGIN && !self.in_panel(x, y) && self.hit(x, y).is_none()
    }

    /// La app bajo el cursor, si tiene ventanas que enseñar.
    pub fn preview_target(&self) -> Option<String> {
        if !self.cfg.previews || self.busy || self.dropping || self.drag.is_some() || self.shown < 0.9 || crate::vista::is_open() {
            return None;
        }
        let (x, y) = self.mouse?;
        let i = &self.items[self.hit(x, y)?];
        (!i.wins.is_empty() || matches!(i.kind, Kind::MinWin(_))).then(|| i.id.clone())
    }

    /// Las ventanas de un elemento, en un orden que no cambia al usarlas.
    pub fn previews(&mut self, id: &str) -> Vec<crate::minis::Mini> {
        let Some(i) = self.item(id).cloned() else { return vec![] };
        let mut v: Vec<(isize, String)> = match i.kind {
            Kind::MinWin(h) => vec![(h, i.name)],
            _ => i.wins.into_iter().map(|w| (w.hwnd, w.title)).collect(),
        };
        v.sort_by_key(|w| w.0);
        v.into_iter().map(|(h, t)| (h, t, self.win_icon(h))).collect()
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<usize> {
        let (a, c) = self.axes(x, y);
        let (v, ..) = self.layout();
        self.items.iter().zip(&v).position(|(i, s)| {
            i.kind.gap().is_none() && !i.dying && (a - s.center).abs() <= s.width / 2.0 && c >= -2.0 && c <= MARGIN + PAD + s.size + 4.0
        })
    }

    /// Centro del borde superior del elemento, en píxeles de pantalla.
    pub fn anchor(&self, id: &str) -> POINT {
        let (v, ..) = self.layout();
        let (a, sz) = self
            .items
            .iter()
            .position(|i| i.id == id)
            .map(|i| (v[i].center, v[i].size))
            .unwrap_or((self.axis_len() / 2.0, self.cfg.size));
        let q = self.rect(a, MARGIN + PAD + sz + 10.0, 0.0, 0.0);
        POINT {
            x: self.origin.0 + (q.x * self.scale) as i32,
            y: self.origin.1 + (q.y * self.scale) as i32,
        }
    }

    // ------------------------------------------------------ elementos

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id && !i.dying)
    }

    pub fn bounce(&mut self, id: &str, secs: f32) {
        if !self.cfg.bounce {
            return;
        }
        if let Some(i) = self.items.iter_mut().find(|i| i.id == id) {
            i.bounce = Some((Instant::now(), secs));
        }
    }

    pub fn launched(&mut self, id: &str) {
        self.bounce(id, 8.0);
        self.launching.insert(id.into(), Instant::now());
    }

    pub fn flash(&mut self, h: isize) {
        if h == self.foreground {
            return;
        }
        if self.flashed.insert(h) {
            self.refresh();
            let id = self.items.iter().find(|i| i.wins.iter().any(|w| w.hwnd == h)).map(|i| i.id.clone());
            if let Some(id) = id {
                self.bounce(&id, 2.1);
            }
        }
    }

    pub fn refresh(&mut self) {
        unsafe {
            let f = GetForegroundWindow();
            if !self.own(f) {
                self.foreground = f.0 as isize;
            }
            self.each(|d| d.fullscreen = is_fullscreen(f, &d.mon));
        }
        self.flashed.remove(&self.foreground);
        let wins = self.scanner.scan();
        self.flashed.retain(|h| wins.iter().any(|w| w.hwnd == *h));

        let mut new: Vec<Item> = vec![];
        let mk = |id: String, kind: Kind, name: String| Item {
            id,
            kind,
            name,
            wins: vec![],
            pin: None,
            badge: 0,
            attention: false,
            appear: 0.0,
            dying: false,
            bounce: None,
        };
        for (n, p) in self.cfg.pins.iter().enumerate() {
            let kind = match p.kind {
                PinKind::Explorer => Kind::Explorer,
                PinKind::Start => Kind::Start,
                PinKind::Retired => continue,
                PinKind::App => Kind::App(p.clone()),
            };
            let mut it = mk(p.id(), kind, p.name.clone());
            it.pin = Some(n);
            if !new.iter().any(|o| o.id == it.id) {
                new.push(it);
            }
        }
        // Ventanas -> app anclada, o grupo nuevo de app en ejecución.
        let pins_end = new.len();
        let mut running: Vec<Item> = vec![];
        let mut sys = self.cfg.win_settings.then(|| mk("winsettings".into(), Kind::WinSettings, "Configuración de Windows".into()));
        for w in &wins {
            let idx = new.iter().position(|i| match &i.kind {
                Kind::App(p) => !p.aumid.is_empty() && p.aumid.eq_ignore_ascii_case(&w.aumid),
                Kind::Explorer => w.exe.ends_with("\\windows\\explorer.exe"),
                _ => false,
            });
            let idx = idx.or_else(|| {
                (!apps::special(&w.aumid)).then(|| {
                    new.iter().position(
                        |i| matches!(&i.kind, Kind::App(p) if p.exe == w.exe && !apps::special(&p.aumid)),
                    )
                })?
            });
            if let Some(i) = idx {
                new[i].wins.push(w.clone());
                continue;
            }
            if let Some(s) = sys.as_mut().filter(|_| w.aumid.eq_ignore_ascii_case(apps::SETTINGS_ID)) {
                s.wins.push(w.clone());
                continue;
            }
            let p = self.scanner.pin_for(w);
            let id = p.id();
            match running.iter_mut().find(|i| i.id == id) {
                Some(i) => i.wins.push(w.clone()),
                None => {
                    let mut it = mk(id, Kind::App(p.clone()), p.name.clone());
                    it.wins.push(w.clone());
                    running.push(it);
                }
            }
        }
        let spread = self.cfg.layout == Layout::Windows;
        // Orden estable: las que ya estaban conservan su sitio.
        let old_pos: HashMap<&str, usize> = self.items.iter().enumerate().map(|(n, i)| (i.id.as_str(), n)).collect();
        running.sort_by_key(|i| *old_pos.get(i.id.as_str()).unwrap_or(&usize::MAX));

        // Recientes: apps no ancladas que se han usado y ya no están abiertas.
        let mut rec = self.cfg.recents.clone();
        for i in &running {
            if let Kind::App(p) = &i.kind {
                if !rec.iter().any(|x| x.id() == p.id()) {
                    rec.insert(0, p.clone());
                }
            }
        }
        rec.retain(|p| !new[..pins_end].iter().any(|i| i.id == p.id()));
        rec.truncate(12);
        if rec != self.cfg.recents {
            self.cfg.recents = rec;
            self.cfg.save();
        }
        if self.cfg.show_recents {
            let mut n = 0;
            for p in &self.cfg.recents {
                if n < MAX_RECENTS && !running.iter().any(|i| i.id == p.id()) {
                    running.push(mk(p.id(), Kind::App(p.clone()), p.name.clone()));
                    n += 1;
                }
            }
        }
        let view = self.cfg.task_view.then(|| mk("taskview".into(), Kind::TaskView, "Vista de tareas".into()));
        let widgets = self.cfg.widgets.then(|| mk("widgets".into(), Kind::Widgets, "Widgets".into()));
        let (mut view, mut widgets) = (view, widgets);
        if spread {
            // Como en la barra de Windows: Widgets en el extremo, y Vista de tareas tras Inicio.
            let n = new.first().is_some_and(|i| i.kind == Kind::Start) as usize;
            if let Some(i) = view.take() {
                new.insert(n, i);
            }
            new.insert(0, mk("wide".into(), Kind::Wide, String::new()));
            if let Some(i) = widgets.take() {
                new.insert(0, i);
            }
        }
        if !running.is_empty() {
            new.push(mk("sep1".into(), Kind::Sep, String::new()));
            new.extend(running);
        }
        new.push(mk("sep2".into(), Kind::Split, String::new()));
        for f in &self.cfg.files {
            let name = f.rsplit('\\').next().unwrap_or(f);
            new.push(mk(format!("file:{}", f.to_lowercase()), Kind::File(f.clone()), name.into()));
        }
        for f in &self.cfg.folders {
            let name = std::path::Path::new(f)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| f.clone());
            // El nombre real en disco es "Downloads"; el shell lo muestra traducido.
            let name = if apps::downloads_dir().as_deref() == Some(f) { "Descargas".into() } else { name };
            new.push(mk(format!("dir:{}", f.to_lowercase()), Kind::Folder(f.clone()), name));
        }
        self.min_order.retain(|h| wins.iter().any(|w| w.hwnd == *h && w.minimized));
        for w in wins.iter().filter(|w| w.minimized) {
            if !self.min_order.contains(&w.hwnd) {
                self.min_order.push(w.hwnd);
            }
        }
        let count = self.min_order.len();
        if !self.cfg.minimize_to_icon && self.cfg.group_minimized && count >= GROUP_FROM {
            new.push(mk("mingroup".into(), Kind::MinGroup, format!("{count} ventanas minimizadas")));
        } else if !self.cfg.minimize_to_icon {
            for w in self.min_order.iter().filter_map(|h| wins.iter().find(|w| w.hwnd == *h)) {
                new.push(mk(format!("min:{}", w.hwnd), Kind::MinWin(w.hwnd), w.title.clone()));
            }
        }
        if self.cfg.trash {
            new.push(mk("trash".into(), Kind::Trash, "Papelera".into()));
        }
        new.push(mk("sep3".into(), if spread { Kind::Wide } else { Kind::Split }, String::new()));
        new.extend(widgets);
        new.extend(view);
        let both = self.cfg.tray_shown && self.cfg.tray_hidden;
        let name = |s: &str| if both { s.to_string() } else { "Bandeja del sistema".into() };
        let tray = self.cfg.tray_hidden.then(|| mk("tray".into(), Kind::Tray, name("Iconos ocultos de la bandeja")));
        let shown = self.cfg.tray_shown.then(|| mk("trayshown".into(), Kind::TrayShown, name("Apps visibles de la bandeja")));
        if spread {
            // En Windows la flecha va antes que los iconos a la vista.
            new.extend(tray);
            new.extend(shown);
        } else {
            new.extend(shown);
            new.extend(tray);
        }
        new.extend(sys);
        let update = crate::update::ready();
        new.push(mk("settings".into(), Kind::Settings, update.as_ref().map_or("Ajustes".into(), |v| format!("Ajustes · versión {v} disponible"))));

        for i in new.iter_mut() {
            i.badge = i.wins.iter().map(|w| title_count(&w.title)).max().unwrap_or(0);
            i.attention = i.wins.iter().any(|w| self.flashed.contains(&w.hwnd));
            if i.kind == Kind::Settings {
                i.badge = update.is_some() as u32;
            }
        }
        self.launching.retain(|_, t| t.elapsed().as_secs() < 8);

        // Se hereda el estado de animación y lo que desaparece encoge antes de irse.
        let first = self.items.is_empty();
        let old = std::mem::take(&mut self.items);
        for i in new.iter_mut() {
            if let Some(o) = old.iter().find(|o| o.id == i.id) {
                i.appear = o.appear;
                i.bounce = o.bounce;
                let started = o.wins.is_empty() && !i.wins.is_empty();
                if started && self.launching.remove(&i.id).is_some() {
                    i.bounce = None;
                }
            } else if first {
                i.appear = 1.0;
            }
        }
        for (n, o) in old.iter().enumerate() {
            if o.appear > 0.02 && !new.iter().any(|i| i.id == o.id) {
                let at = old[..n]
                    .iter()
                    .rev()
                    .find_map(|p| new.iter().position(|i| i.id == p.id))
                    .map(|p| p + 1)
                    .unwrap_or(0);
                new.insert(at, Item { dying: true, wins: vec![], pin: None, ..o.clone() });
            }
        }
        self.items = new;
        let mut full = vec![];
        self.each(|d| {
            d.kbd = d.kbd.map(|k| k.min(d.items.len() - 1));
            full.push(d.fullscreen);
            if cfg!(feature = "sim") {
                let (v, ..) = d.layout();
                let s: String =
                    d.items.iter().zip(&v).map(|(i, s)| format!("{}\t{}\n", (s.base * d.scale) as i32, i.id)).collect();
                let main = d.hwnd.0 as isize == crate::MAIN_HWND.load(std::sync::atomic::Ordering::Relaxed);
                let _ = std::fs::write(base_dir().join(if main { "sim.txt" } else { "sim2.txt" }), s);
            }
        });
        // El orden depende de cuál es el activo, y eso solo no es un cambio.
        full.sort();
        // Redibujar solo si algo visible cambió: en reposo el dock no gasta CPU.
        let sig = format!(
            "{:?} {:?}",
            self.items.iter().map(|i| (&i.id, &i.name, i.wins.is_empty(), i.badge, i.attention, i.dying, i.wins.iter().any(|w| w.hwnd == self.foreground))).collect::<Vec<_>>(),
            (full, self.dark, self.trash_full, self.accent, &self.min_order)
        );
        if sig != self.sig {
            self.sig = sig;
            self.dirty = true;
        }
    }

    // ------------------------------------------------------ arrastrar

    /// Índice de ancla más cercano a una posición del eje.
    fn pin_index_at(&self, a: f32) -> usize {
        let (v, ..) = self.layout();
        self.items
            .iter()
            .zip(&v)
            .filter(|(i, _)| i.pin.is_some())
            .min_by(|x, y| (x.1.base - a).abs().total_cmp(&(y.1.base - a).abs()))
            .and_then(|(i, _)| i.pin)
            .unwrap_or(0)
    }

    /// ¿Se soltaría fuera del dock (quitar)?
    pub fn dragged_out(&self) -> bool {
        self.mouse.is_some_and(|(x, y)| self.axes(x, y).1 > self.thickness() + MARGIN + 34.0)
    }

    pub fn drag_move(&mut self) {
        let Some((x, y)) = self.mouse else { return };
        let Some(d) = &mut self.drag else { return };
        if !d.active {
            if (x - d.start.0).abs().max((y - d.start.1).abs()) < 6.0 {
                return;
            }
            d.active = true;
        }
        let id = d.id.clone();
        self.dirty = true;
        if self.dragged_out() {
            return;
        }
        let a = self.axes(x, y).0;
        let Some(it) = self.item(&id).cloned() else { return };
        match (&it.kind, it.pin) {
            (Kind::Folder(f) | Kind::File(f), _) => {
                let same = std::mem::discriminant(&it.kind);
                let (v, ..) = self.layout();
                let near = self
                    .items
                    .iter()
                    .zip(&v)
                    .filter_map(|(i, s)| match &i.kind {
                        k @ (Kind::Folder(p) | Kind::File(p)) if std::mem::discriminant(k) == same => Some((p.clone(), (s.base - a).abs())),
                        _ => None,
                    })
                    .min_by(|x, y| x.1.total_cmp(&y.1));
                let list = if matches!(it.kind, Kind::File(_)) { &mut self.cfg.files } else { &mut self.cfg.folders };
                let pos = |p: &str| list.iter().position(|q| q == p);
                if let Some((n, _)) = near {
                    if let (Some(i), Some(j)) = (pos(f), pos(&n)) {
                        if i != j {
                            let v = list.remove(i);
                            list.insert(j, v);
                            self.refresh();
                        }
                    }
                }
            }
            (Kind::MinWin(h), _) => {
                let (v, ..) = self.layout();
                let near = self
                    .items
                    .iter()
                    .zip(&v)
                    .filter_map(|(i, s)| match i.kind {
                        Kind::MinWin(w) if !i.dying => Some((w, (s.base - a).abs())),
                        _ => None,
                    })
                    .min_by(|x, y| x.1.total_cmp(&y.1));
                if let Some((n, _)) = near {
                    self.move_mini(*h, n);
                }
            }
            (_, Some(p)) => {
                let n = self.pin_index_at(a);
                if n != p && n < self.cfg.pins.len() {
                    let v = self.cfg.pins.remove(p);
                    self.cfg.pins.insert(n, v);
                    self.refresh();
                }
            }
            _ => {}
        }
    }

    /// Suelta lo arrastrado. Devuelve `true` si fue un arrastre (no un clic).
    pub fn drag_end(&mut self) -> bool {
        let Some(d) = self.drag.take() else { return false };
        if !d.active {
            return false;
        }
        let out = self.dragged_out();
        if let Some(it) = self.item(&d.id).cloned() {
            let a = self.mouse.map(|(x, y)| self.axes(x, y).0).unwrap_or(0.0);
            match &it.kind {
                Kind::Widgets | Kind::TrayShown | Kind::TaskView | Kind::Trash | Kind::Tray | Kind::WinSettings | Kind::Settings | Kind::MinWin(_) | Kind::MinGroup | Kind::Sep | Kind::Split | Kind::Wide => {}
                Kind::Folder(f) if out => self.cfg.folders.retain(|x| x != f),
                Kind::File(f) if out => self.cfg.files.retain(|x| x != f),
                Kind::Folder(_) | Kind::File(_) => {}
                _ if out => self.unpin(&it.id),
                // Una app en ejecución soltada entre las ancladas se ancla ahí.
                Kind::App(p) if it.pin.is_none() => {
                    let (v, ..) = self.layout();
                    let end = self.items.iter().zip(&v).filter(|(i, _)| i.pin.is_some()).map(|(_, s)| s.base).fold(0.0, f32::max);
                    if a < end + self.icon_size() {
                        let n = if a > end { self.cfg.pins.len() } else { self.pin_index_at(a) };
                        self.cfg.pins.insert(n.min(self.cfg.pins.len()), p.clone());
                    }
                }
                _ => {}
            }
        }
        self.cfg.save();
        self.refresh();
        true
    }

    pub fn unpin(&mut self, id: &str) {
        self.cfg.pins.retain(|p| p.id() != id);
        self.cfg.recents.retain(|p| p.id() != id);
    }

    pub fn pin(&mut self, p: Pin, at: Option<usize>) {
        if !self.cfg.pins.iter().any(|x| x.id() == p.id()) {
            let n = at.unwrap_or(self.cfg.pins.len()).min(self.cfg.pins.len());
            self.cfg.pins.insert(n, p);
        }
        self.cfg.save();
        self.refresh();
    }

    pub fn update_drop(&mut self, x: f32, y: f32, files: &[String]) {
        let a = self.axes(x, y).0;
        let Some(f) = files.first() else {
            self.drop = DropHint::None;
            return;
        };
        let is_dir = std::path::Path::new(f).is_dir();
        let low = f.to_lowercase();
        let is_app = low.ends_with(".exe") || low.ends_with(".lnk") || low.ends_with(".url");
        let (v, ..) = self.layout();
        // La región de archivos, carpetas y Papelera, entre sus dos divisiones.
        let edge = |id: &str| self.items.iter().position(|i| i.id == id).map(|n| v[n].center);
        let here = edge("sep2").is_some_and(|s| a > s) && edge("sep3").is_some_and(|s| a < s);
        self.drop = match self.hit(x, y) {
            Some(n) => {
                let i = &self.items[n];
                let centered = (a - v[n].center).abs() < v[n].size * 0.32;
                match &i.kind {
                    Kind::Trash => DropHint::OnItem(i.id.clone()),
                    Kind::Folder(d) if centered && d != f => DropHint::OnItem(i.id.clone()),
                    Kind::App(_) if is_app => DropHint::PinAt(self.pin_index_at(a)),
                    Kind::App(_) if centered || !is_dir => DropHint::OnItem(i.id.clone()),
                    _ if is_dir => DropHint::AddFolder,
                    _ if is_app => DropHint::PinAt(self.pin_index_at(a)),
                    _ if here => DropHint::AddFolder,
                    _ => DropHint::None,
                }
            }
            None if is_dir => DropHint::AddFolder,
            None if is_app => DropHint::PinAt(self.pin_index_at(a)),
            None if here => DropHint::AddFolder,
            None => DropHint::None,
        };
        self.dirty = true;
    }

    // ------------------------------------------------------ animación

    fn want_shown(&self, active: bool) -> bool {
        if self.kbd.is_some() || active && (self.busy || crate::minis::is_open()) || crate::vista::is_open() {
            return true;
        }
        if self.fullscreen {
            return false;
        }
        let free = !self.cfg.autohide && !(self.cfg.smart_hide && self.covered);
        free || self.mouse.is_some() || self.drag.is_some() || self.dropping || self.items.iter().any(|i| i.attention)
    }

    /// ¿Alguna ventana pisa los módulos del dock?
    pub fn poll_cover(&mut self) {
        if !self.cfg.smart_hide {
            return;
        }
        let (v, s, e) = self.layout();
        let th = self.thickness();
        let mine: Vec<RECT> = self
            .modules(&v, s, e)
            .iter()
            .map(|(a, b)| {
                let q = self.rect((a + b) / 2.0, MARGIN, b - a, th);
                let at = |v: f32, o: i32| o + (v * self.scale).round() as i32;
                RECT {
                    left: at(q.x, self.origin.0),
                    top: at(q.y, self.origin.1),
                    right: at(q.x + q.w, self.origin.0),
                    bottom: at(q.y + q.h, self.origin.1),
                }
            })
            .collect();
        self.covered = self
            .items
            .iter()
            .flat_map(|i| &i.wins)
            .filter_map(|w| apps::visible_rect(w.hwnd))
            .any(|w| mine.iter().any(|m| overlap(m, &w)));
    }

    /// Con autoocultar: ¿el cursor toca el borde junto al dock?
    pub fn poll_edge(&mut self) {
        if !self.cfg.hides() || self.fullscreen || self.mouse.is_some() || self.shown > 0.5 {
            return;
        }
        let mut p = POINT::default();
        unsafe {
            if GetCursorPos(&mut p).is_err() {
                return;
            }
        }
        let m = &self.mon;
        // El borde de este monitor puede ser el interior de otro.
        if p.x < m.left || p.x >= m.right || p.y < m.top || p.y >= m.bottom {
            return;
        }
        let (at, a) = match self.cfg.position {
            Pos::Bottom => (p.y >= m.bottom - 2, (p.x - m.left) as f32),
            Pos::Left => (p.x <= m.left + 1, (p.y - m.top) as f32),
            Pos::Right => (p.x >= m.right - 2, (p.y - m.top) as f32),
        };
        let (_, s, e) = self.layout();
        let a = a / self.scale;
        // Con las regiones repartidas vale todo el borde, como en la barra de Windows.
        if at && (self.cfg.layout == Layout::Windows || a >= s && a <= e) {
            self.mouse = Some(((p.x - self.origin.0) as f32 / self.scale, (p.y - self.origin.1) as f32 / self.scale));
            self.dirty = true;
        }
    }

    /// El aviso de salida del ratón no llega si el cursor nunca entró de verdad.
    pub fn poll_leave(&mut self) {
        if cfg!(feature = "sim") || self.mouse.is_none() || self.drag.is_some() || self.dropping || self.busy {
            return;
        }
        let mut p = POINT::default();
        unsafe {
            if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) != self.hwnd {
                let (x, y) = ((p.x - self.origin.0) as f32 / self.scale, (p.y - self.origin.1) as f32 / self.scale);
                if !self.in_panel(x, y) || self.shown > 0.95 {
                    self.mouse = None;
                    self.dirty = true;
                }
            }
        }
    }

    /// Avanza un fotograma. Devuelve `true` si queda animación pendiente.
    pub fn frame(&mut self) -> bool {
        let dt = self.last.elapsed().as_secs_f32().min(0.05);
        self.last = Instant::now();
        let mut moving = false;
        for i in &mut self.items {
            moving |= approach(&mut i.appear, !i.dying as u8 as f32, dt * 11.0);
            if let Some((t, secs)) = i.bounce {
                // Se detiene al terminar un ciclo, no a media altura.
                if t.elapsed().as_secs_f32() > secs {
                    i.bounce = None;
                }
                moving = true;
            }
        }
        let n = self.items.len();
        self.items.retain(|i| !(i.dying && i.appear < 0.02));
        moving |= n != self.items.len();
        // Lo común cambia en todos los monitores; el ratón, solo en el suyo.
        let all = std::mem::take(&mut self.dirty) || moving;
        let mut active = true;
        self.each(|d| moving |= d.frame_view(dt, all, std::mem::take(&mut active)));
        moving
    }

    fn frame_view(&mut self, dt: f32, all: bool, active: bool) -> bool {
        let dragging = self.drag.as_ref().is_some_and(|d| d.active);
        let near = self.kbd.is_some() || (self.mouse.is_some() && !dragging);
        let mut moving = approach(&mut self.t, near as u8 as f32, dt * 14.0);
        let show = self.want_shown(active);
        moving |= approach(&mut self.shown, show as u8 as f32, dt * 11.0);
        if self.kbd.is_none() {
            if let Some((x, y)) = self.mouse {
                self.focus = self.axes(x, y).0;
            }
        }
        if moving || all || self.redraw {
            self.redraw = false;
            self.render();
        }
        moving
    }

    // ------------------------------------------------------ dibujo

    fn icon(&mut self, src: &str) -> Option<Rc<Image>> {
        if let Some(i) = self.icons.get(src) {
            return i.clone();
        }
        let im = match src.strip_prefix(OWN_ICON) {
            Some(f) => Image::from_file(&icons_dir().join(f)),
            None => Image::of_app(src),
        }
        .map(Rc::new);
        self.icons.insert(src.into(), im.clone());
        im
    }

    /// El icono elegido a mano para una app, si lo hay y se puede leer.
    fn own_icon(&mut self, id: &str) -> Option<Rc<Image>> {
        let f = format!("{OWN_ICON}{}", self.cfg.custom_icons.get(id)?);
        self.icon(&f)
    }

    fn icon_of(&mut self, kind: &Kind) -> Option<Rc<Image>> {
        let (id, src) = match kind {
            Kind::App(p) => (p.id(), p.icon_src().to_string()),
            Kind::Explorer => (Pin::builtin(PinKind::Explorer).id(), explorer_exe()),
            Kind::WinSettings => (String::new(), apps::settings_pin().target),
            _ => return None,
        };
        self.own_icon(&id).or_else(|| self.icon(&src))
    }

    /// Lleva una ventana minimizada al sitio de otra.
    pub fn move_mini(&mut self, h: isize, to: isize) {
        let pos = |w: isize| self.min_order.iter().position(|q| *q == w);
        if let (Some(i), Some(j)) = (pos(h), pos(to)) {
            if i != j {
                let w = self.min_order.remove(i);
                self.min_order.insert(j, w);
                self.refresh();
            }
        }
    }

    /// Las ventanas minimizadas, en su orden, con título e icono.
    pub fn minis(&mut self) -> Vec<crate::minis::Mini> {
        let title = |h: isize| self.items.iter().flat_map(|i| &i.wins).find(|w| w.hwnd == h).map(|w| (h, w.title.clone()));
        let v: Vec<(isize, String)> = self.min_order.iter().filter_map(|h| title(*h)).collect();
        v.into_iter().map(|(h, t)| (h, t, self.win_icon(h))).collect()
    }

    /// Icono de la app a la que pertenece una ventana.
    pub fn win_icon(&mut self, h: isize) -> Option<Rc<Image>> {
        let k = self.items.iter().find(|i| i.wins.iter().any(|w| w.hwnd == h))?.kind.clone();
        self.icon_of(&k)
    }

    fn draw_icon(&mut self, kind: &Kind, q: R) {
        let k = q.w / 100.0;
        match kind {
            Kind::Explorer | Kind::App(_) => {
                let im = self.icon_of(kind);
                self.draw_app(im, q);
            }
            Kind::Start => match self.own_icon("Start") {
                Some(im) => self.draw_app(Some(im), q),
                None => icons::start(&self.canvas, q),
            },
            Kind::Widgets => self.button(icons::WIDGETS, q, 62.0),
            Kind::TaskView => self.button(icons::TASK_VIEW, q, 62.0),
            Kind::TrayShown => self.button(icons::TRAY_SHOWN, q, 62.0),
            Kind::Tray => self.button(icons::TRAY, q, 56.0),
            Kind::Settings => self.button(icons::SETTINGS, q, 62.0),
            Kind::WinSettings => self.button(icons::WIN_SETTINGS, q, 62.0),
            Kind::Trash => {
                let key = if self.trash_full { "::papelera-llena" } else { "::papelera" };
                if !self.icons.contains_key(key) {
                    self.icons.insert(key.into(), Image::recycle_bin(self.trash_full).map(Rc::new));
                }
                match self.icon(key) {
                    Some(im) => self.canvas.image(&im, q.inset(4.0 * k), 0.0, 1.0),
                    None => self.canvas.glyph(icons::TRASH, q, 70.0 * k, self.ink(0.95)),
                }
            }
            Kind::Sep | Kind::Split | Kind::Wide => {}
            Kind::Folder(p) | Kind::File(p) => {
                let p = p.clone();
                if let Some(im) = self.icon(&p) {
                    self.canvas.image(&im, q.inset(2.0 * k), 0.0, 1.0);
                }
            }

            Kind::MinGroup => {
                // Dos ventanitas apiladas, con el icono de la última, y cuántas hay.
                icons::window(&self.canvas, r(q.x + 14.0 * k, q.y, 84.0 * k, 84.0 * k));
                let f = r(q.x, q.y + 14.0 * k, 86.0 * k, 86.0 * k);
                icons::window(&self.canvas, f);
                let z = f.w / 100.0;
                if let Some(im) = self.min_order.last().copied().and_then(|h| self.win_icon(h)) {
                    self.canvas.image(&im, r(f.x + 24.0 * z, f.y + 33.0 * z, 52.0 * z, 52.0 * z), 0.0, 1.0);
                }
                let n = self.min_order.len().min(99).to_string();
                let w = (40.0 + 16.0 * (n.len() as f32 - 1.0)) * k;
                let b = r(q.x + q.w - w + 3.0 * k, q.y + q.h - 38.0 * k, w, 40.0 * k);
                self.canvas.rr(b.inset(-2.5 * k), 22.5 * k, rgba(0xFFFFFF, 1.0));
                self.canvas.rr(b, 20.0 * k, rgba(0x0A55E0, 1.0));
                self.canvas.text(&n, b, 27.0 * k, true, Align::Center, rgba(0xFFFFFF, 1.0));
            }
            Kind::MinWin(h) => {
                icons::window(&self.canvas, q);
                if let Some(im) = self.win_icon(*h) {
                    self.canvas.image(&im, r(q.x + 24.0 * k, q.y + 33.0 * k, 52.0 * k, 52.0 * k), 0.0, 1.0);
                }
            }
        }
    }

    /// Icono de trazo, sobre una placa del tamaño de los iconos de las apps.
    fn button(&mut self, g: char, q: R, size: f32) {
        let k = q.w / 100.0;
        let rad = match self.cfg.tiles {
            Tiles::None => {
                let c = self.ink(0.95);
                return self.canvas.glyph(g, q, size * k, c);
            }
            Tiles::Square => 23.0 * k,
            Tiles::Circle => 46.0 * k,
        };
        let b = q.inset(4.0 * k);
        let (top, bottom, ink) = self.style.tile;
        self.canvas.rr(r(b.x, b.y + 1.5 * k, b.w, b.h), rad, rgba(0, 0.2));
        self.canvas.rr_grad(b, rad, rgba(top, 1.0), rgba(bottom, 1.0));
        self.canvas.rr_line(b.inset(0.5), rad - 0.5, rgba(0xFFFFFF, if ink == 0xFFFFFF { 0.22 } else { 0.7 }), 1.0);
        self.canvas.glyph(g, q, size * 0.84 * k, rgba(ink, 1.0));
    }

    fn draw_app(&mut self, im: Option<Rc<Image>>, q: R) {
        let k = q.w / 100.0;
        match im {
            Some(im) => self.canvas.image(&im, q.inset(3.0 * k), 0.0, 1.0),
            None => icons::window(&self.canvas, q),
        }
    }

    /// Color de los trazos sobre el fondo del dock.
    fn ink(&self, a: f32) -> Color {
        rgba(if self.dark { 0xFFFFFF } else { 0x1B1C20 }, a)
    }

    /// Extremos de cada módulo a lo largo del dock.
    fn modules(&self, slots: &[Slot], s: f32, e: f32) -> Vec<(f32, f32)> {
        let mut v = vec![];
        let mut from = s;
        for (i, sl) in self.items.iter().zip(slots) {
            if matches!(i.kind, Kind::Split | Kind::Wide) {
                // Mientras aparece o desaparece, el hueco crece desde cero.
                let half = (sl.width / 2.0 - PAD).max(0.0);
                v.push((from, sl.center - half));
                from = sl.center + half;
            }
        }
        v.push((from, e));
        // Una región sin nada (Widgets quitado) no se dibuja.
        v.retain(|(a, b)| b - a > 2.0 * PAD + 1.0);
        v
    }

    fn label(&mut self, text: &str, a: f32, c: f32) {
        let w = (self.canvas.text_width(text, 13.0, false) + 22.0).min(240.0);
        let h = 27.0;
        let q = match self.cfg.position {
            Pos::Bottom => {
                let x = (a - w / 2.0).clamp(4.0, (self.win.0 - w - 4.0).max(4.0));
                r(x, self.win.1 - c - h, w, h)
            }
            Pos::Left => r(c, a - h / 2.0, w, h),
            Pos::Right => r(self.win.0 - c - w, a - h / 2.0, w, h),
        };
        let (bg, fg) = if self.dark { (0x2C2C2C, 0xFFFFFF) } else { (0xF9F9F9, 0x1B1C20) };
        self.canvas.rr(r(q.x, q.y + 1.5, q.w, q.h), 5.0, rgba(0, 0.18));
        self.canvas.rr(q, 5.0, rgba(bg, 0.98));
        self.canvas.rr_line(q.inset(0.5), 4.5, rgba(0xFFFFFF, if self.dark { 0.16 } else { 0.7 }), 1.0);
        self.canvas.text(text, r(q.x + 9.0, q.y - 0.5, q.w - 18.0, q.h), 13.0, false, Align::Center, rgba(fg, 1.0));
    }

    pub fn render(&mut self) {
        let mut pieces: Vec<Piece> = vec![];
        let mut tint = 0.0;
        self.canvas.begin(rgba(0, 0.0));
        let (slots, s, e) = self.layout();
        let th = self.thickness();
        // Al ocultarse, todo se desliza hacia fuera de la pantalla.
        let off = MARGIN - (1.0 - self.shown) * (th + MARGIN + 60.0);
        if self.shown > 0.004 {
            // Casi invisible, pero hace que el borde de la pantalla también reciba clics.
            let mods = self.modules(&slots, s, e);
            let mut strips = mods.clone();
            if self.catches_gap() {
                let len = self.axis_len();
                self.canvas.rr(self.rect(len / 2.0, 0.0, len, th + 2.0 * MARGIN), 0.0, rgba(0, 0.012));
            }
            if self.cfg.hides() {
                strips = vec![if self.cfg.layout == Layout::Windows { (0.0, self.axis_len()) } else { (s, e) }];
            }
            for (a, b) in strips {
                self.canvas.rr(self.rect((a + b) / 2.0, 0.0, b - a, MARGIN + 2.0), 0.0, rgba(0, 0.012));
            }
            let rad = (th * 0.33).min(20.0);
            let st = self.style;
            let alpha = st.alpha;
            let under = st.glass && self.glass.is_some();
            for (a, b) in mods {
                let p = self.rect((a + b) / 2.0, off, b - a, th);
                if !st.glass {
                    self.canvas.rr(p, rad, rgba(st.fill, alpha));
                    self.canvas.rr_line(p.inset(0.5), rad - 0.5, if st.dark { rgba(0xFFFFFF, 0.15) } else { rgba(0, 0.12) }, 1.0);
                    continue;
                }
                if under {
                    let k = self.scale;
                    // Medio píxel hacia dentro: el borde lo suaviza esta ventana, no la de debajo.
                    let q = p.inset(0.5 / k);
                    pieces.push(Piece { x: q.x * k, y: q.y * k, w: q.w * k, h: q.h * k, radius: rad * k });
                } else {
                    self.canvas.rr(p, rad, rgba(st.fill, alpha.max(0.9)));
                }
                // Brillo del cristal. Nunca es del todo transparente: también recibe los clics.
                self.canvas.rr_grad(p, rad, rgba(0xFFFFFF, if st.dark { 0.13 } else { 0.34 }), rgba(0xFFFFFF, 0.03));
                self.canvas.rr_line(p.inset(0.5), rad - 0.5, rgba(0xFFFFFF, if st.dark { 0.24 } else { 0.62 }), 1.0);
                self.canvas.rr_line(p.inset(-0.5), rad + 0.5, rgba(0, 0.12), 1.0);
            }
            tint = alpha;

            let dragged = self.drag.as_ref().filter(|d| d.active).map(|d| d.id.clone());
            let hover = match (self.kbd, self.mouse) {
                (Some(k), _) => Some(k),
                (None, Some((x, y))) if !self.busy && dragged.is_none() => self.hit(x, y),
                _ => None,
            };
            let base = self.icon_size();
            for n in 0..self.items.len() {
                let it = self.items[n].clone();
                let sl = slots[n];
                if it.kind.gap().is_some() {
                    if it.kind == Kind::Sep {
                        let q = self.rect(sl.center, off + PAD + 5.0, 1.0, (base - 10.0) * it.appear);
                        self.canvas.rr(q, 0.5, self.ink(0.2));
                    }
                    continue;
                }
                if sl.size < 2.0 || dragged.as_deref() == Some(&it.id) {
                    continue;
                }
                let mut lift = 0.0;
                if let Some((t, _)) = it.bounce {
                    lift = (t.elapsed().as_secs_f32() * std::f32::consts::PI / 0.7).sin().abs() * base * 0.42;
                }
                let q = self.rect(sl.center, off + PAD + 1.5 + lift, sl.size, sl.size);
                if self.drop == DropHint::OnItem(it.id.clone()) || self.kbd == Some(n) {
                    self.canvas.rr(q.inset(-3.0), sl.size * 0.24, rgba(0xFFFFFF, 0.34));
                }
                self.draw_icon(&it.kind, q);
                if self.cfg.indicators && !it.dying && !it.wins.is_empty() {
                    // Como en Windows 11: raya corta, y larga con el color de énfasis si está delante.
                    let front = it.wins.iter().any(|w| w.hwnd == self.foreground && !w.minimized);
                    let (len, c) = if front { (15.0, rgba(self.accent, 1.0)) } else { (6.0, self.ink(0.6)) };
                    self.canvas.rr(self.rect(sl.center, off + 2.0, len, 2.6), 1.3, c);
                }
                // El de los ajustes avisa de una versión nueva: ese siempre se ve.
                if (it.badge > 0 || it.attention) && (self.cfg.badges || it.kind == Kind::Settings) {
                    let k = sl.size / 100.0;
                    let txt = match it.badge {
                        0 => "!".to_string(),
                        n if n > 99 => "99+".into(),
                        n => n.to_string(),
                    };
                    let w = (34.0 + 14.0 * (txt.len() as f32 - 1.0)) * k;
                    let b = r(q.x + q.w - w + 2.0 * k, q.y - 2.0 * k, w, 34.0 * k);
                    self.canvas.rr(b, 17.0 * k, rgba(0xC42B1C, 1.0));
                    self.canvas.text(&txt, b, 22.0 * k, true, Align::Center, rgba(0xFFFFFF, 1.0));
                }
            }
            match &self.drop {
                DropHint::PinAt(n) => {
                    if let Some(i) = self.items.iter().position(|i| i.pin == Some(*n)) {
                        let q = self.rect(slots[i].center - slots[i].size / 2.0 - GAP / 2.0, off + PAD, 2.5, base);
                        self.canvas.rr(q, 1.2, rgba(self.accent, 1.0));
                    }
                }
                DropHint::AddFolder => {
                    if let Some(i) = self.items.iter().position(|i| i.id == "sep2") {
                        let q = self.rect(slots[i].center, off + PAD, 2.5, base);
                        self.canvas.rr(q, 1.2, rgba(self.accent, 1.0));
                    }
                }
                _ => {}
            }
            // Con el teclado, el nombre dice dónde se está: ahí se ve siempre.
            if let Some(h) = hover.filter(|h| *h < self.items.len() && (self.cfg.labels || self.kbd.is_some())) {
                let it = &self.items[h];
                let text = it.name.clone();
                // Con su panel abierto, la etiqueta lo taparía.
                if !text.is_empty() && !crate::minis::shows(&it.id) {
                    self.label(&text, slots[h].center, off + PAD + slots[h].size + 12.0);
                }
            }
            if let (Some(id), Some((x, y))) = (dragged, self.mouse) {
                if let Some(it) = self.items.iter().find(|i| i.id == id).cloned() {
                    let z = base * 1.12;
                    let q = r(
                        (x - z / 2.0).clamp(0.0, (self.win.0 - z).max(0.0)),
                        (y - z / 2.0).clamp(0.0, (self.win.1 - z).max(0.0)),
                        z,
                        z,
                    );
                    self.draw_icon(&it.kind, q);
                    let fixed = matches!(it.kind, Kind::Settings | Kind::Widgets | Kind::TrayShown | Kind::TaskView | Kind::Trash | Kind::Tray | Kind::MinWin(_));
                    if self.dragged_out() && !fixed && (it.pin.is_some() || matches!(it.kind, Kind::Folder(_) | Kind::File(_))) {
                        let c = self.axes(q.x + q.w / 2.0, q.y + q.h / 2.0);
                        self.label("Desanclar", c.0, (c.1 + z / 2.0 + 4.0).min(self.win.1.max(self.win.0) - 30.0));
                    }
                }
            }
        }
        self.canvas.end();
        if let Some(g) = &mut self.glass {
            let [_, cr, cg, cb] = self.style.fill.to_be_bytes();
            let place = (self.origin.0, self.origin.1, self.canvas.w, self.canvas.h);
            if g.show(self.hwnd.0 as isize, place, &pieces, [cr, cg, cb, (tint * 255.0) as u8]).is_err() {
                self.glass = None;
                self.dirty = true;
            }
        }
        self.canvas.present_layered(self.hwnd, self.origin.0, self.origin.1);
    }

    /// Recalcula los colores: cambió el estilo elegido o algo de Windows.
    pub fn restyle(&mut self) {
        self.cfg.night_now = crate::night::active(&self.cfg);
        self.style = style::of(&self.cfg, crate::system_dark(), isla::glass::blurs());
        self.dark = self.style.dark;
        self.accent = self.style.accent.unwrap_or_else(|| crate::accent(self.dark));
        isla::set_look(self.cfg.match_island.then(|| self.style.island(self.accent)));
        self.dirty = true;
    }

    /// Pasa al estilo de noche o al de día cuando toca. `true`: ha cambiado.
    pub fn poll_night(&mut self) -> bool {
        if let Some(p) = isla::place().filter(|p| self.cfg.place != Some(*p)) {
            self.cfg.place = Some(p);
            self.cfg.save();
        }
        let turns = crate::night::active(&self.cfg) != self.cfg.night_now;
        if turns {
            self.restyle();
        }
        turns
    }

    // ------------------------------------------------------ ajustes

    /// Aplica cambios de configuración. `full` recoloca la ventana y la barra.
    pub fn apply(&mut self, full: bool) {
        if full {
            if self.cfg.hide_taskbar {
                taskbar::hide();
            } else {
                taskbar::restore();
            }
            self.place();
        }
        self.restyle();
        crate::vista::take_win_tab(self.cfg.win_tab);
        crate::update::set_auto(self.cfg.auto_update);
        crate::island::sync(self.cfg.island);
        self.refresh();
    }

    pub fn windows_of(&self, id: &str) -> Vec<Win> {
        self.item(id).map(|i| i.wins.clone()).unwrap_or_default()
    }

    pub fn topmost(&mut self) {
        self.each(|d| {
            if !d.fullscreen {
                d.topmost_view();
            }
        });
    }

    fn topmost_view(&self) {
        unsafe {
            let _ = SetWindowPos(self.hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        if let Some(g) = &self.glass {
            g.stack(self.hwnd.0 as isize);
        }
    }
}

/// Delante del nombre de un icono elegido a mano, para no confundirlo con una ruta.
const OWN_ICON: &str = "propio:";

/// Mayor tamaño de icono que cabe en `room`, contando lo que crece al ampliarse.
/// La suma de cos² sobre el alcance equivale a `REACH` iconos ampliados del todo.
fn fit_size(size: f32, magnified: Option<f32>, icons: f32, room: f32) -> f32 {
    let mut s = size.min(room / icons.max(1.0));
    if let Some(m) = magnified.filter(|m| *m > s && icons > REACH + 1.0) {
        s = s.min((room - REACH * m) / (icons - REACH));
    }
    s.max(14.0)
}

/// Dónde empieza cada región: la primera y la última, pegadas a los extremos salvo que
/// `wants` las lleve hacia dentro, y las demás donde pidan, sin pisarse.
/// Con `rest`, los extremos no se consultan. Una sola región va donde pida.
fn spread(widths: &[f32], wants: &[f32], len: f32, rest: bool) -> Vec<f32> {
    let n = widths.len();
    let mut v = wants.to_vec();
    if n < 2 {
        return v;
    }
    let end = len - EDGE - widths[n - 1];
    (v[0], v[n - 1]) = if rest { (EDGE, end) } else { (wants[0].max(EDGE), wants[n - 1].min(end)) };
    let hi = v[n - 1] - SPLIT;
    for i in 1..n - 1 {
        let lo = v[i - 1] + widths[i - 1] + SPLIT;
        v[i] = wants[i].min(hi - widths[i]).max(lo);
    }
    v
}

fn approach(v: &mut f32, to: f32, k: f32) -> bool {
    if *v == to {
        return false;
    }
    *v += (to - *v) * (1.0 - (-k).exp());
    if (*v - to).abs() < 0.004 {
        *v = to;
    }
    true
}

fn explorer_exe() -> String {
    format!("{}\\explorer.exe", std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()))
}

/// "(3) Bandeja de entrada" -> 3
fn title_count(t: &str) -> u32 {
    let t = t.trim_start();
    let Some(rest) = t.strip_prefix('(') else { return 0 };
    let Some((n, _)) = rest.split_once(')') else { return 0 };
    n.trim_end_matches('+').parse().unwrap_or(0)
}

unsafe fn is_fullscreen(h: HWND, mon: &RECT) -> bool {
    if h.is_invalid() || !IsWindowVisible(h).as_bool() {
        return false;
    }
    // El selector de capturas de la isla cubre la pantalla, pero es nuestro.
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if pid == std::process::id() {
        return false;
    }
    let mut b = [0u16; 64];
    let n = GetClassNameW(h, &mut b);
    let class = String::from_utf16_lossy(&b[..n as usize]);
    // Escritorio, Inicio, Alt+Tab... también cubren el monitor.
    if matches!(
        class.as_str(),
        "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow" | "Shell_TrayWnd"
    ) {
        return false;
    }
    let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
    let mut q = RECT::default();
    style & WS_CAPTION.0 != WS_CAPTION.0
        && GetWindowRect(h, &mut q).is_ok()
        && q.left <= mon.left
        && q.top <= mon.top
        && q.right >= mon.right
        && q.bottom >= mon.bottom
}

pub fn is_window(h: isize) -> bool {
    unsafe { IsWindow(hwnd(h)).as_bool() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuenta_de_avisos_en_el_titulo() {
        assert_eq!(title_count("(3) WhatsApp"), 3);
        assert_eq!(title_count("(99+) X"), 99);
        assert_eq!(title_count("Informe (2)"), 0);
        assert_eq!(title_count("(borrador) Carta"), 0);
    }

    #[test]
    fn ampliado_cabe_en_pantalla() {
        for n in [5.0, 12.0, 23.0, 30.0] {
            let s = fit_size(52.0, Some(84.0), n, 1300.0);
            assert!(n * s + REACH * (84.0 - s) <= 1300.5, "{n} iconos de {s}");
        }
        assert_eq!(fit_size(52.0, Some(84.0), 10.0, 1300.0), 52.0);
    }

    #[test]
    fn regiones_en_los_extremos() {
        // En reposo: extremos pegados y el centro, centrado.
        assert_eq!(spread(&[38.0, 600.0, 114.0], &[0.0, 660.0, 0.0], 1920.0, true), [EDGE, 660.0, 1920.0 - EDGE - 114.0]);
        // Una sola región no se mueve.
        assert_eq!(spread(&[600.0], &[660.0], 1920.0, true), [660.0]);
        // Un centro largo se aparta de la bandeja, y lo ampliado no se sale de la pantalla.
        let v = spread(&[38.0, 900.0, 200.0], &[-9.0, 190.0, 1100.0], 1280.0, false);
        assert_eq!((v[0], v[2]), (EDGE, 1280.0 - EDGE - 200.0));
        assert!(v[1] >= v[0] + 38.0 + SPLIT && v[1] + 900.0 + SPLIT <= v[2] + 0.01);
    }

    #[test]
    fn el_monitor_principal_va_primero() {
        let s = |l: i32, t: i32| Screen { rect: RECT { left: l, top: t, right: l + 100, bottom: t + 100 }, scale: 1.0 };
        let v = order(vec![(false, s(100, 0)), (false, s(-100, 0)), (true, s(0, 0))]);
        assert_eq!(v.iter().map(|s| s.rect.left).collect::<Vec<_>>(), [0, -100, 100]);
        // Dos ventanas que solo se tocan por el borde no se tapan.
        assert!(!overlap(&s(0, 0).rect, &s(100, 0).rect) && overlap(&s(0, 0).rect, &s(99, 50).rect));
    }

    #[test]
    fn approach_converge() {
        let mut v = 0.0;
        let mut n = 0;
        while approach(&mut v, 1.0, 0.2) {
            n += 1;
            assert!(n < 200);
        }
        assert_eq!(v, 1.0);
    }

    #[test]
    fn exe_sin_version() {
        assert_eq!(apps::norm_exe(r"C:\U\Discord\app-1.0.9\Discord.exe"), r"c:\u\discord\discord.exe");
        assert_eq!(apps::norm_exe(r"C:\app-tools\X.exe"), r"c:\app-tools\x.exe");
    }
}

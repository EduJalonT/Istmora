//! Panel "Ajustes del Dock".
use crate::config::*;
use crate::gfx::*;
use crate::update::{self, State};
use crate::{night, style, with_dock, Act};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("IstmoraSettings");
const W: f32 = 1240.0;
const ROW: f32 = 34.6;
const TOP: f32 = 12.0;
/// Tarjetas de estilo: cuatro por fila.
const CARDS: usize = 4;
const CARD_W: f32 = (W - 48.0 - 12.0 * (CARDS as f32 - 1.0)) / CARDS as f32;
const CARD_H: f32 = 98.0;
const STYLES_H: f32 = 34.0 + 2.0 * (CARD_H + 12.0) + 6.0;
/// Tres columnas de ajustes debajo, cada una con su título.
const GROUPS: [&str; 3] = ["Aspecto", "Comportamiento", "Botones y sistema"];
const HEAD: f32 = 32.0;
const ROWS_Y: f32 = TOP + STYLES_H + 12.0;
const COL_W: f32 = (W - 40.0) / 3.0;
const PER_COL: usize = 12;

#[derive(Clone, Copy, PartialEq, Debug)]
enum F {
    Position,
    Layout,
    Tiles,
    MatchIsland,
    Size,
    Magnify,
    Magnified,
    Opacity,
    Night,
    NightTheme,
    NightHours,
    AllMonitors,
    Autohide,
    Previews,
    ShowDesktop,
    Minimized,
    Recents,
    Indicators,
    Badges,
    Labels,
    Bounce,
    HideTaskbar,
    WinTab,
    Widgets,
    TrayShown,
    TrayHidden,
    Trash,
    TaskView,
    WinSettings,
    Island,
    IslandSettings,
    Startup,
    AutoUpdate,
    Update,
}

enum Ctl {
    Seg(&'static [&'static str]),
    Slider(f32, f32),
    Toggle,
    Button(&'static str),
    /// Lista desplegable.
    Pick(&'static [&'static str]),
    /// Dos listas de horas: desde y hasta.
    Hours,
}

const ROWS: &[(F, &str, Ctl)] = &[
    (F::Position, "Posición en pantalla", Ctl::Seg(&["Izquierda", "Abajo", "Derecha"])),
    (F::Layout, "Distribución", Ctl::Seg(&["Barra de Windows", "Agrupada"])),
    (F::Size, "Tamaño", Ctl::Slider(24.0, 96.0)),
    (F::Magnify, "Ampliar al pasar el cursor", Ctl::Toggle),
    (F::Magnified, "Ampliación", Ctl::Slider(40.0, 144.0)),
    (F::Opacity, "Opacidad del fondo", Ctl::Slider(0.05, 1.0)),
    (F::Tiles, "Fondo de los botones", Ctl::Seg(&["Ninguno", "Cuadrado", "Círculo"])),
    (F::Night, "Cambiar a oscuro", Ctl::Pick(&["Nunca", "Al atardecer", "A una hora fija"])),
    (F::NightTheme, "Estilo de noche", Ctl::Pick(&["Oscuro", "Brasa", "Lago nocturno"])),
    (F::NightHours, "Horario de noche", Ctl::Hours),
    (F::MatchIsland, "Isla con el mismo estilo", Ctl::Toggle),
    (F::AllMonitors, "Dock en todos los monitores", Ctl::Toggle),
    // Comportamiento
    (F::HideTaskbar, "Ocultar la barra de tareas de Windows", Ctl::Toggle),
    (F::Autohide, "Ocultar el dock", Ctl::Pick(&["Nunca", "Siempre", "Solo si lo tapan"])),
    (F::Minimized, "Ventanas minimizadas", Ctl::Pick(&["Agrupar desde 4", "Una por una", "En su app"])),
    (F::Recents, "Mostrar apps recientes", Ctl::Toggle),
    (F::Indicators, "Indicadores de apps abiertas", Ctl::Toggle),
    (F::Badges, "Globos de aviso en las apps", Ctl::Toggle),
    (F::Labels, "Mostrar el nombre al pasar el cursor", Ctl::Toggle),
    (F::Previews, "Miniaturas de ventanas al pasar el cursor", Ctl::Toggle),
    (F::Bounce, "Animar apps al abrirse", Ctl::Toggle),
    (F::WinTab, "Win + Tab abre la vista de Istmora", Ctl::Toggle),
    (F::Island, "Isla", Ctl::Toggle),
    (F::IslandSettings, "Ajustes de la isla", Ctl::Button("Abrir")),
    // Botones y sistema
    (F::Widgets, "Botón Widgets", Ctl::Toggle),
    (F::TaskView, "Botón Vista de tareas", Ctl::Toggle),
    (F::Trash, "Papelera", Ctl::Toggle),
    (F::TrayHidden, "Botón Iconos ocultos de la bandeja", Ctl::Toggle),
    (F::TrayShown, "Botón Apps visibles de la bandeja", Ctl::Toggle),
    (F::WinSettings, "Botón Configuración de Windows", Ctl::Toggle),
    (F::ShowDesktop, "Clic junto al dock: ver el escritorio", Ctl::Toggle),
    (F::Startup, "Abrir al iniciar sesión", Ctl::Toggle),
    (F::AutoUpdate, "Buscar versiones nuevas automáticamente", Ctl::Toggle),
    (F::Update, "", Ctl::Button("")),
];

/// Lo que dice la fila del actualizador, su botón y si se puede pulsar.
fn update_words() -> (String, &'static str, bool) {
    let v = update::VERSION;
    match update::state() {
        State::Idle => (format!("Versión {v}"), "Buscar", true),
        State::Checking => ("Buscando una versión nueva…".into(), "Buscar", false),
        State::Current => (format!("Versión {v}, la más reciente"), "Buscar", true),
        State::Ready(r) => (format!("Versión {} disponible", r.version), "Actualizar", true),
        State::Installing => ("Descargando la versión nueva…".into(), "Actualizar", false),
        State::Failed(why) => (why.into(), "Reintentar", true),
    }
}

const HEIGHT: f32 = ROWS_Y + HEAD + ROW * PER_COL as f32 + TOP;

/// Esquina de la fila `n`.
fn row_at(n: usize) -> (f32, f32) {
    (10.0 + (n / PER_COL) as f32 * (COL_W + 10.0), ROWS_Y + HEAD + ROW * (n % PER_COL) as f32)
}

fn card_rect(n: usize) -> R {
    r(24.0 + (n % CARDS) as f32 * (CARD_W + 12.0), TOP + 34.0 + (n / CARDS) as f32 * (CARD_H + 12.0), CARD_W, CARD_H)
}

fn get(c: &Config, f: F) -> f32 {
    let b = |v: bool| v as u8 as f32;
    match f {
        F::Position => [Pos::Left, Pos::Bottom, Pos::Right].iter().position(|p| *p == c.position).unwrap() as f32,
        F::Layout => b(c.layout == Layout::Compact),
        F::Tiles => [Tiles::None, Tiles::Square, Tiles::Circle].iter().position(|p| *p == c.tiles).unwrap() as f32,
        F::MatchIsland => b(c.match_island),
        F::Size => c.size,
        F::Magnify => b(c.magnify),
        F::Magnified => c.magnified,
        F::Opacity if c.shown().is_glass() => c.glass_opacity,
        F::Opacity => c.opacity,
        F::Night => [Night::Off, Night::Sunset, Night::Hours].iter().position(|p| *p == c.night).unwrap() as f32,
        F::NightTheme => NIGHT_THEMES.iter().position(|p| *p == c.night_theme).unwrap_or(0) as f32,
        F::NightHours => 0.0,
        F::Autohide if c.autohide => 1.0,
        F::Autohide => 2.0 * b(c.smart_hide),
        F::AllMonitors => b(c.all_monitors),
        F::Previews => b(c.previews),
        F::ShowDesktop => b(c.show_desktop),
        F::Minimized if c.minimize_to_icon => 2.0,
        F::Minimized => b(!c.group_minimized),
        F::Recents => b(c.show_recents),
        F::Indicators => b(c.indicators),
        F::Badges => b(c.badges),
        F::Labels => b(c.labels),
        F::Bounce => b(c.bounce),
        F::WinTab => b(c.win_tab),
        F::TrayHidden => b(c.tray_hidden),
        F::Trash => b(c.trash),
        F::Widgets => b(c.widgets),
        F::TrayShown => b(c.tray_shown),
        F::TaskView => b(c.task_view),
        F::WinSettings => b(c.win_settings),
        F::Island => b(c.island),
        F::IslandSettings | F::Update => 0.0,
        F::AutoUpdate => b(c.auto_update),
        F::HideTaskbar => b(c.hide_taskbar),
        F::Startup => b(startup()),
    }
}

fn set(c: &mut Config, f: F, v: f32) {
    let b = v > 0.5;
    match f {
        F::Position => c.position = [Pos::Left, Pos::Bottom, Pos::Right][(v as usize).min(2)],
        F::Layout => c.set_layout(if b { Layout::Compact } else { Layout::Windows }),
        F::Tiles => c.tiles = [Tiles::None, Tiles::Square, Tiles::Circle][(v as usize).min(2)],
        F::MatchIsland => c.match_island = b,
        F::Size => c.size = v.round(),
        F::Magnify => c.magnify = b,
        F::Magnified => c.magnified = v.round(),
        F::Opacity if c.shown().is_glass() => c.glass_opacity = v,
        F::Opacity => c.opacity = v,
        F::Night => c.night = [Night::Off, Night::Sunset, Night::Hours][(v as usize).min(2)],
        F::NightTheme => c.night_theme = NIGHT_THEMES[(v as usize).min(2)],
        F::NightHours => {}
        F::Autohide => {
            c.autohide = v == 1.0;
            c.smart_hide = v > 1.5;
        }
        F::AllMonitors => c.all_monitors = b,
        F::Previews => c.previews = b,
        F::ShowDesktop => c.show_desktop = b,
        F::Minimized => {
            c.minimize_to_icon = v > 1.5;
            c.group_minimized = v < 0.5;
        }
        F::Recents => c.show_recents = b,
        F::Indicators => c.indicators = b,
        F::Badges => c.badges = b,
        F::Labels => c.labels = b,
        F::Bounce => c.bounce = b,
        F::WinTab => c.win_tab = b,
        F::TrayHidden => c.tray_hidden = b,
        F::Trash => c.trash = b,
        F::Widgets => c.widgets = b,
        F::TrayShown => c.tray_shown = b,
        F::TaskView => c.task_view = b,
        F::WinSettings => c.win_settings = b,
        F::Island => c.island = b,
        F::IslandSettings | F::Update => {}
        F::AutoUpdate => c.auto_update = b,
        F::HideTaskbar => c.hide_taskbar = b,
        F::Startup => set_startup(b),
    }
}

/// Cambios que mueven la ventana, la reserva de pantalla o la barra de Windows.
fn heavy(f: F) -> bool {
    matches!(f, F::Position | F::Size | F::Magnified | F::Autohide | F::HideTaskbar | F::AllMonitors)
}

// ------------------------------------------------ inicio con Windows

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");

fn startup() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Istmora"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// La app se llamaba de otra forma: si se abría al iniciar sesión desde esta
/// carpeta, que lo siga haciendo con el nombre nuevo.
pub fn keep_startup() {
    const OLD: PCWSTR = w!("Mue\u{6c}le");
    if cfg!(feature = "sim") {
        return;
    }
    let mut b = [0u16; 1024];
    let mut n = std::mem::size_of_val(&b) as u32;
    unsafe {
        if RegGetValueW(HKEY_CURRENT_USER, RUN, OLD, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n)).is_err() {
            return;
        }
        let was = String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]).to_lowercase();
        if was.contains(&format!("{}\\", base_dir().display()).to_lowercase()) {
            set_startup(true);
            if startup() {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, OLD);
            }
        }
    }
}

/// Al desinstalar: que Windows no busque un programa que ya no está.
pub fn forget_startup() {
    if !cfg!(feature = "sim") {
        set_startup(false);
    }
}

fn set_startup(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Istmora"));
        } else if let Ok(exe) = std::env::current_exe() {
            let v: Vec<u16> = format!("\"{}\"", exe.display()).encode_utf16().chain([0]).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                w!("Istmora"),
                REG_SZ.0,
                Some(v.as_ptr() as *const _),
                (v.len() * 2) as u32,
            );
        }
    }
}

// ------------------------------------------------ ventana

struct Panel {
    hwnd: HWND,
    canvas: Canvas,
    drag: Option<F>,
}

thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

pub fn open() {
    if let Some(h) = with(|p| p.hwnd) {
        unsafe {
            let _ = ShowWindow(h, SW_RESTORE);
            let _ = SetForegroundWindow(h);
        }
        return;
    }
    let Some((dpi, mon)) = with_dock(|d| (d.scale, d.mon)) else { return };
    // En una pantalla pequeña se encoge para caber entera, con sitio para el título y el dock.
    let room = ((mon.right - mon.left) as f32 - 20.0 * dpi, (mon.bottom - mon.top) as f32 - 100.0 * dpi);
    let scale = dpi.min(room.0 / W).min(room.1 / HEIGHT);
    unsafe {
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let (cw, ch) = ((W * scale) as i32, (HEIGHT * scale) as i32);
        let mut q = RECT { left: 0, top: 0, right: cw, bottom: ch };
        let _ = AdjustWindowRectExForDpi(&mut q, style, false, WINDOW_EX_STYLE(0), (96.0 * dpi) as u32);
        let (w, h) = (q.right - q.left, q.bottom - q.top);
        let x = (mon.left + mon.right - w) / 2;
        let y = (mon.top + (mon.bottom - mon.top - h) / 3).max(mon.top);
        let Ok(hwnd) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            w!("Ajustes del Dock"),
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            crate::instance(),
            None,
        ) else {
            return;
        };
        if let Ok(m) = GetModuleHandleW(None) {
            for (which, x, y) in [(ICON_SMALL, SM_CXSMICON, SM_CYSMICON), (ICON_BIG, SM_CXICON, SM_CYICON)] {
                let (x, y) = (GetSystemMetricsForDpi(x, (96.0 * dpi) as u32), GetSystemMetricsForDpi(y, (96.0 * dpi) as u32));
                if let Ok(i) = LoadImageW(m, PCWSTR(1 as _), IMAGE_ICON, x, y, LR_SHARED) {
                    SendMessageW(hwnd, WM_SETICON, WPARAM(which as usize), LPARAM(i.0 as isize));
                }
            }
        }
        let Ok(mut canvas) = Canvas::new() else { return };
        canvas.resize(cw, ch, scale);
        PANEL.with(|p| *p.borrow_mut() = Some(Panel { hwnd, canvas, drag: None }));
        paint();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn ctl_rect(n: usize) -> R {
    let (x, y) = row_at(n);
    let e = x + COL_W;
    match ROWS[n].2 {
        Ctl::Seg(_) => r(e - 252.0, y + 3.3, 240.0, 28.0),
        Ctl::Slider(..) => r(e - 252.0, y + 3.3, 196.0, 28.0),
        Ctl::Toggle => r(e - 52.0, y + 7.3, 40.0, 20.0),
        Ctl::Button(_) => r(e - 102.0, y + 3.3, 90.0, 28.0),
        Ctl::Pick(_) => r(e - 172.0, y + 3.3, 160.0, 28.0),
        Ctl::Hours => r(e - 212.0, y + 3.3, 200.0, 28.0),
    }
}

/// Las dos casillas de `Ctl::Hours`.
fn hours_rects(q: R) -> [R; 2] {
    [r(q.x, q.y, 92.0, q.h), r(q.x + 108.0, q.y, 92.0, q.h)]
}

/// Horas que se ofrecen para empezar (15:00 a 23:30) y acabar (4:00 a 12:00) la noche.
fn hours(end: bool) -> Vec<u16> {
    if end { (8..=24).map(|n| n * 30).collect() } else { (30..=47).map(|n| n * 30).collect() }
}

/// Lista desplegable bajo `q`; devuelve lo elegido.
fn drop_down(options: &[String], chosen: Option<usize>, q: R) -> Option<usize> {
    let (h, k) = with(|p| (p.hwnd, p.canvas.scale))?;
    with_dock(|d| d.busy = true);
    let id = unsafe {
        let mut at = POINT { x: (q.x * k) as i32, y: ((q.y + q.h + 2.0) * k) as i32 };
        let _ = ClientToScreen(h, &mut at);
        CreatePopupMenu().map_or(0, |menu| {
            for (i, s) in options.iter().enumerate() {
                let f = if chosen == Some(i) { MF_STRING | MF_CHECKED } else { MF_STRING };
                let _ = AppendMenuW(menu, f, i + 1, &HSTRING::from(s.as_str()));
            }
            let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN | TPM_TOPALIGN, at.x, at.y, 0, h, None);
            let _ = DestroyMenu(menu);
            id.0 as usize
        })
    };
    with_dock(|d| {
        d.busy = false;
        d.dirty = true;
    });
    id.checked_sub(1)
}

fn pick_hour(end: bool, q: R) {
    let Some(c) = with_dock(|d| d.cfg.clone()) else { return };
    let all = hours(end);
    let names: Vec<String> = all.iter().map(|m| night::clock(*m)).collect();
    let now = if end { c.night_to } else { c.night_from };
    if let Some(i) = drop_down(&names, all.iter().position(|m| *m == now), q) {
        with_dock(|d| {
            *(if end { &mut d.cfg.night_to } else { &mut d.cfg.night_from }) = all[i];
            d.cfg.save();
            d.restyle();
        });
        paint();
    }
}

/// Qué estilo se ve ahora y cuándo cambia.
fn night_words(c: &Config) -> Option<String> {
    let (from, to) = night::plan(c)?;
    let night = style::name(c.night_theme);
    Some(if c.night_now {
        format!("Ahora se ve el de noche ({night}). A las {} vuelve el que elijas aquí.", night::clock(to))
    } else {
        format!("A las {} cambia a {night}", night::clock(from))
    })
}

fn paint() {
    let Some((cfg, dark, accent)) = with_dock(|d| (d.cfg.clone(), d.dark, d.accent)) else { return };
    with(|p| {
        let on: BOOL = dark.into();
        unsafe {
            let _ = DwmSetWindowAttribute(p.hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as *const _, 4);
        }
        let (bg, card, fg) = if dark { (0x202020, 0x2B2B2B, 0xFFFFFF) } else { (0xF3F3F3, 0xFBFBFB, 0x1B1C20) };
        let blue = rgba(accent, 1.0);
        // Sobre el énfasis aclarado del tema oscuro, Windows escribe en negro.
        let on_blue = rgba(if dark { 0 } else { 0xFFFFFF }, 1.0);
        let c = &mut p.canvas;
        c.begin(rgba(bg, 1.0));
        c.rr(r(10.0, TOP, W - 20.0, STYLES_H), 8.0, rgba(card, 1.0));
        c.text("Estilo", r(24.0, TOP + 4.0, 300.0, 28.0), 14.0, true, Align::Left, rgba(fg, 1.0));
        if let Some(s) = night_words(&cfg) {
            c.text(&s, r(W - 624.0, TOP + 4.0, 600.0, 28.0), 12.5, false, Align::Right, rgba(fg, 0.65));
        }
        let combo = |c: &mut Canvas, q: R, s: &str, a: f32| {
            c.rr(q, 4.0, rgba(fg, 0.06 * a));
            c.rr_line(q.inset(0.5), 3.5, rgba(fg, 0.16 * a), 1.0);
            c.text(s, r(q.x + 11.0, q.y, q.w - 34.0, q.h), 12.5, false, Align::Left, rgba(fg, a));
            c.glyph('\u{E70D}', r(q.x + q.w - 27.0, q.y, 20.0, q.h), 10.0, rgba(fg, 0.7 * a));
        };
        for (n, (t, name)) in style::ALL.iter().enumerate() {
            let q = card_rect(n);
            let face = if dark { 0x383838 } else { 0xEDEFF3 };
            c.rr(q, 14.0, rgba(face, 1.0));
            style::preview(c, *t, r(q.x + 7.0, q.y + 7.0, q.w - 14.0, q.h - 39.0), rgba(face, 1.0));
            c.text(name, r(q.x + 14.0, q.y + q.h - 31.0, q.w - 28.0, 28.0), 13.5, true, Align::Left, rgba(fg, 1.0));
            if *t == cfg.theme {
                c.rr_line(q.inset(-2.5), 16.5, blue, 2.5);
            } else {
                c.rr_line(q.inset(0.5), 13.5, rgba(fg, 0.1), 1.0);
            }
        }
        for (n, title) in GROUPS.iter().enumerate() {
            let (x, y) = row_at(n * PER_COL);
            c.rr(r(x, y - HEAD, COL_W, HEAD + ROW * PER_COL as f32), 8.0, rgba(card, 1.0));
            c.text(title, r(x + 14.0, y - HEAD + 3.0, 280.0, HEAD - 3.0), 14.0, true, Align::Left, rgba(fg, 1.0));
        }
        let (status, action, can) = update_words();
        for (n, (f, label, ctl)) in ROWS.iter().enumerate() {
            let label = if *f == F::Update { status.as_str() } else { *label };
            let (x, y) = row_at(n);
            if n % PER_COL > 0 {
                c.line(x + 14.0, y, x + COL_W - 14.0, y, rgba(fg, 0.08), 1.0);
            }
            let off = (*f == F::Magnified && !cfg.magnify) || (matches!(f, F::IslandSettings | F::MatchIsland) && !cfg.island)
                || (*f == F::NightTheme && cfg.night == Night::Off)
                || (*f == F::NightHours && cfg.night != Night::Hours)
                // Escondido, el hueco es de la ventana que haya debajo.
                || (*f == F::ShowDesktop && cfg.hides());
            let a = if off { 0.35 } else { 1.0 };
            c.text(label, r(x + 14.0, y, 280.0, ROW), 13.5, false, Align::Left, rgba(fg, a));
            let q = ctl_rect(n);
            let v = get(&cfg, *f);
            match ctl {
                Ctl::Toggle => {
                    let on = v > 0.5;
                    if on {
                        c.rr(q, 10.0, blue);
                        c.circle(q.x + q.w - 10.0, q.y + 10.0, 6.0, on_blue);
                    } else {
                        c.rr_line(q.inset(0.5), 9.5, rgba(fg, 0.6), 1.0);
                        c.circle(q.x + 10.0, q.y + 10.0, 6.0, rgba(fg, 0.7));
                    }
                }
                Ctl::Button(s) => {
                    let own = *f == F::Update;
                    let a = if own && !can { 0.35 } else { a };
                    if own && action == "Actualizar" && can {
                        c.rr(q, 4.0, blue);
                        c.text(action, q, 12.5, true, Align::Center, on_blue);
                        continue;
                    }
                    c.rr(q, 4.0, rgba(fg, 0.08 * a));
                    c.rr_line(q.inset(0.5), 3.5, rgba(fg, 0.12 * a), 1.0);
                    c.text(if own { action } else { s }, q, 12.5, false, Align::Center, rgba(fg, a));
                }
                Ctl::Slider(lo, hi) => {
                    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
                    let my = q.y + q.h / 2.0;
                    let x = q.x + 9.0 + (q.w - 18.0) * t;
                    c.rr(r(q.x, my - 2.0, q.w, 4.0), 2.0, rgba(fg, 0.18));
                    c.rr(r(q.x, my - 2.0, x - q.x, 4.0), 2.0, Color { a, ..blue });
                    c.circle(x, my + 0.5, 10.0, rgba(0, 0.2));
                    c.circle(x, my, 9.5, if dark { rgba(0x454545, 1.0) } else { rgba(0xFFFFFF, 1.0) });
                    c.circle(x, my, 5.0, if off { rgba(0x9A9DA6, 1.0) } else { blue });
                    let s = if *hi <= 1.0 { format!("{:.0} %", v * 100.0) } else { format!("{v:.0}") };
                    c.text(&s, r(q.x + q.w + 4.0, q.y, 42.0, q.h), 12.5, false, Align::Right, rgba(fg, 0.6 * a));
                }
                Ctl::Pick(o) => combo(c, q, o.get(v as usize).copied().unwrap_or(""), a),
                Ctl::Hours => {
                    // Al atardecer, las del sol de hoy: se ven, pero no se eligen.
                    let (from, to) = night::plan(&cfg).unwrap_or((cfg.night_from, cfg.night_to));
                    let a = if cfg.night == Night::Sunset { 0.6 } else { a };
                    let [b, e] = hours_rects(q);
                    combo(c, b, &night::clock(from), a);
                    c.text("a", r(b.x + b.w, q.y, 16.0, q.h), 12.5, false, Align::Center, rgba(fg, a));
                    combo(c, e, &night::clock(to), a);
                }
                Ctl::Seg(o) => {
                    c.rr(q, 5.0, rgba(fg, 0.08));
                    let w = q.w / o.len() as f32;
                    for (i, s) in o.iter().enumerate() {
                        let b = r(q.x + w * i as f32, q.y, w, q.h);
                        let sel = i as f32 == v;
                        if sel {
                            c.rr(b.inset(2.0), 4.0, blue);
                        }
                        c.text(s, b, 12.5, sel, Align::Center, if sel { on_blue } else { rgba(fg, 0.85) });
                    }
                }
            }
        }
        c.end();
        unsafe {
            let _ = InvalidateRect(p.hwnd, None, false);
        }
    });
}

/// Repinta si está abierto (la configuración cambió desde un menú).
pub fn refresh() {
    paint();
}

fn change(f: F, v: f32, done: bool) {
    with_dock(|d| {
        set(&mut d.cfg, f, v);
        if matches!(f, F::Opacity | F::Night | F::NightTheme) {
            d.restyle();
        }
        if done {
            d.cfg.save();
            // Fuera de este préstamo: mover la barra envía mensajes a otras ventanas.
            d.push(Act::Apply(heavy(f)));
        } else {
            d.dirty = true;
        }
    });
    paint();
}

fn mouse(x: f32, y: f32, down: bool) {
    let drag = with(|p| p.drag).flatten();
    if down {
        if let Some(n) = (0..style::ALL.len()).find(|n| card_rect(*n).has(x, y)) {
            with_dock(|d| {
                d.cfg.theme = style::ALL[n].0;
                d.cfg.save();
                d.restyle();
            });
            return paint();
        }
    }
    for (n, (f, _, ctl)) in ROWS.iter().enumerate() {
        let q = ctl_rect(n);
        match ctl {
            Ctl::Slider(lo, hi) => {
                if drag == Some(*f) || (down && q.has(x, y)) {
                    let t = ((x - q.x - 9.0) / (q.w - 18.0)).clamp(0.0, 1.0);
                    if down {
                        with(|p| {
                            p.drag = Some(*f);
                            unsafe { SetCapture(p.hwnd) };
                        });
                    }
                    change(*f, lo + (hi - lo) * t, false);
                    return;
                }
            }
            Ctl::Seg(o) if down && q.has(x, y) => {
                let i = ((x - q.x) / q.w * o.len() as f32) as usize;
                change(*f, i.min(o.len() - 1) as f32, true);
                return;
            }
            Ctl::Button(_) if *f == F::Update && down && q.has(x, y) => {
                match update::state() {
                    State::Ready(_) => update::install(),
                    _ => update::check(true),
                }
                return;
            }
            Ctl::Button(_) if down && q.has(x, y) => {
                if with_dock(|d| d.cfg.island) == Some(true) {
                    crate::island::settings();
                }
                return;
            }
            Ctl::Pick(o) if down && q.has(x, y) => {
                let Some(c) = with_dock(|d| d.cfg.clone()) else { return };
                if *f == F::NightTheme && c.night == Night::Off {
                    return;
                }
                let names: Vec<String> = o.iter().map(|s| s.to_string()).collect();
                if let Some(i) = drop_down(&names, Some(get(&c, *f) as usize), q) {
                    change(*f, i as f32, true);
                }
                return;
            }
            Ctl::Hours if down && q.has(x, y) => {
                if with_dock(|d| d.cfg.night) == Some(Night::Hours) {
                    if let Some(n) = hours_rects(q).iter().position(|b| b.has(x, y)) {
                        pick_hour(n == 1, hours_rects(q)[n]);
                    }
                }
                return;
            }
            // Toda la fila activa el interruptor.
            Ctl::Toggle if down && r(row_at(n).0, row_at(n).1, COL_W, ROW).has(x, y) => {
                let v = with_dock(|d| get(&d.cfg, *f)).unwrap_or(0.0);
                change(*f, 1.0 - v, true);
                return;
            }
            _ => {}
        }
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let xy = || {
        let k = with(|s| s.canvas.scale).unwrap_or(1.0);
        ((l.0 & 0xFFFF) as i16 as f32 / k, ((l.0 >> 16) & 0xFFFF) as i16 as f32 / k)
    };
    match m {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut ps);
            with(|p| p.canvas.blit(dc));
            let _ = EndPaint(h, &ps);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_LBUTTONDOWN => {
            let (x, y) = xy();
            mouse(x, y, true);
        }
        WM_MOUSEMOVE => {
            if with(|p| p.drag.is_some()) == Some(true) {
                let (x, y) = xy();
                mouse(x, y, false);
            }
        }
        WM_LBUTTONUP => {
            if let Some(Some(f)) = with(|p| p.drag.take()) {
                let _ = ReleaseCapture();
                let v = with_dock(|d| get(&d.cfg, f)).unwrap_or(0.0);
                change(f, v, true);
            }
        }
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => {
            let _ = DestroyWindow(h);
        }
        WM_DESTROY => {
            PANEL.with(|p| {
                if let Ok(mut p) = p.try_borrow_mut() {
                    *p = None;
                }
            });
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_grupo_empieza_en_su_columna() {
        for (n, f) in [(0, F::Position), (1, F::HideTaskbar), (2, F::Widgets)] {
            assert_eq!(ROWS[n * PER_COL].0, f);
        }
        assert!(ROWS.len() <= GROUPS.len() * PER_COL);
    }

    #[test]
    fn cada_ajuste_se_lee_como_se_escribe() {
        for (f, _, ctl) in ROWS.iter().filter(|r| r.0 != F::Startup) {
            let vals: Vec<f32> = match ctl {
                Ctl::Seg(o) | Ctl::Pick(o) => (0..o.len()).map(|i| i as f32).collect(),
                Ctl::Slider(lo, hi) => vec![*lo, *hi],
                Ctl::Toggle => vec![0.0, 1.0],
                Ctl::Button(_) | Ctl::Hours => vec![],
            };
            for v in vals {
                let mut c = Config::default();
                set(&mut c, *f, v);
                assert_eq!(get(&c, *f), v, "{f:?}");
            }
        }
    }
}

//! Istmora: dock e isla dinámica que sustituyen a la barra de tareas de Windows.
#![windows_subsystem = "windows"]

mod apps;
mod config;
mod dock;
mod drop;
mod gfx;
mod escritorios;
mod icons;
mod install;
mod island;
mod menus;
mod minis;
mod night;
mod settings;
mod stack;
mod style;
mod taskbar;
mod tray;
mod update;
mod vista;

use dock::{Dock, Drag, DropHint};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const DOCK_CLASS: PCWSTR = w!("IstmoraDock");
/// Los de los demás monitores. Las órdenes de fuera van siempre al principal.
pub const DOCK_CLASS_2: PCWSTR = w!("IstmoraDock2");
pub const WM_ACT: u32 = WM_APP + 1;
pub const WM_APPBAR: u32 = WM_APP + 2;
const WM_REFRESH: u32 = WM_APP + 3;
const WM_TRASH: u32 = WM_APP + 4;
const WM_OPEN_SETTINGS: u32 = WM_APP + 5;
const WM_OWN_THEME: u32 = WM_APP + 6;
/// Win + Tab, desde el proceso vigilante.
const WM_VISTA: u32 = WM_APP + 7;
/// Cambió lo que sabe el actualizador.
const WM_UPDATE: u32 = WM_APP + 8;


const T_POLL: usize = 1;
const T_FAST: usize = 2;
const T_REFRESH: usize = 3;

const HK_NAV: i32 = 1;
const HK_QUIT: i32 = 2;


#[derive(Clone)]
pub enum Act {
    Click(String),
    Menu(String),
    DockMenu(POINT),
    Settings,
    Apply(bool),
    Drop(DropHint, Vec<String>),
    QuitForeground,
    Desktop,
}

thread_local! {
    static DOCK: RefCell<Option<Dock>> = const { RefCell::new(None) };
}
static SHELLHOOK: AtomicU32 = AtomicU32::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
static MAIN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Acceso al dock. `None` si ya está prestado (mensaje reentrante): se ignora sin más.
pub fn with_dock<T>(f: impl FnOnce(&mut Dock) -> T) -> Option<T> {
    DOCK.with(|d| d.try_borrow_mut().ok().and_then(|mut d| d.as_mut().map(f)))
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).unwrap_or_default().into() }
}

fn reg_dword(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n))
            .is_ok()
            .then_some(v)
    }
}

/// Tema de la barra de tareas, no el de las apps.
pub fn system_dark() -> bool {
    reg_dword(w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("SystemUsesLightTheme")) == Some(0)
}

/// Color de énfasis de Windows (0xRRGGBB), aclarado sobre fondo oscuro para que se vea.
pub fn accent(dark: bool) -> u32 {
    let v = reg_dword(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor")).unwrap_or(0xFFD47800);
    // Windows lo guarda como 0xAABBGGRR.
    [v & 255, (v >> 8) & 255, (v >> 16) & 255].into_iter().fold(0, |c, x| c << 8 | if dark { x + (255 - x) * 2 / 5 } else { x })
}

/// Menús contextuales oscuros cuando el sistema lo está (función sin documentar de uxtheme).
fn allow_dark_menus() {
    unsafe {
        if let Ok(m) = LoadLibraryW(w!("uxtheme.dll")) {
            if let Some(f) = GetProcAddress(m, PCSTR(135 as *const u8)) {
                let f: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                f(1);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let post = |m: u32| unsafe {
        if let Ok(h) = FindWindowW(DOCK_CLASS, None) {
            let _ = PostMessageW(h, m, WPARAM(0), LPARAM(0));
        }
    };
    // La isla abre este mismo ejecutable para leer iconos de otras apps.
    if isla::helper(&std::env::args().collect::<Vec<_>>()) {
        return;
    }
    match args.first().map(|s| s.as_str()) {
        Some("--watchdog") => {
            if let Some(pid) = args.get(1).and_then(|p| p.parse().ok()) {
                taskbar::watchdog(pid);
            }
            return;
        }
        // Reinicio pedido desde la isla: esperar a que se cierre la copia anterior.
        Some("--relevo") => {
            if let Some(pid) = args.get(1).and_then(|p| p.parse().ok()) {
                taskbar::wait_exit(pid, 10_000);
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }
        Some("--restore") => {
            post(WM_CLOSE);
            std::thread::sleep(std::time::Duration::from_millis(700));
            return taskbar::force_restore();
        }
        Some("--quit") => return post(WM_CLOSE),
        // Con permiso de administrador, para las ventanas que lo necesitan.
        Some("--cerrar") => return apps::close_helper(&args[1..]),
        Some("--install") => return install::install(args.iter().any(|a| a == "--quiet")),
        Some("--uninstall") => return install::uninstall(args.iter().any(|a| a == "--quiet")),
        // Lo usa el actualizador para probar un ejecutable antes de instalarlo.
        Some("--version") => return println!("{}", update::VERSION),
        None if install::offer() => return,
        _ => {}
    }
    // Si ya está en marcha, abrirlo otra vez muestra los ajustes.
    if unsafe { FindWindowW(DOCK_CLASS, None) }.is_ok() {
        return post(WM_OPEN_SETTINGS);
    }
    if let Err(e) = run() {
        taskbar::restore();
        unsafe {
            MessageBoxW(None, &HSTRING::from(format!("No se pudo iniciar el dock:\n{e}")), w!("Istmora"), MB_ICONERROR);
        }
    }
    // Ya está todo guardado y la barra en su sitio. Salir de la forma normal deja el proceso
    // varios segundos esperando a las librerías de Windows, y retrasa la actualización.
    unsafe {
        let _ = TerminateProcess(GetCurrentProcess(), 0);
    }
}

fn run() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None)?;
        // Sin esto no hay cristal, pero el dock funciona igual.
        let queue = isla::glass::thread().ok();
        allow_dark_menus();
        let arrow = LoadCursorW(None, IDC_ARROW)?;
        let classes: [(PCWSTR, WNDPROC); 6] = [
            (DOCK_CLASS_2, Some(dock_proc)),
            (vista::CLASS, Some(vista::proc)),
            (DOCK_CLASS, Some(dock_proc)),
            (stack::CLASS, Some(stack::proc)),
            (minis::CLASS, Some(minis::proc)),
            (settings::CLASS, Some(settings::proc)),
        ];
        for (name, proc) in classes {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance(),
                hCursor: arrow,
                lpszClassName: name,
                ..Default::default()
            });
        }
        let hwnd = dock::window(DOCK_CLASS)?;
        MAIN_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
        SHELLHOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);

        settings::keep_startup();
        install::keep_registered();
        let cfg = config::Config::load();
        let dock = Dock::new(hwnd, cfg)?;
        DOCK.with(|d| *d.borrow_mut() = Some(dock));
        // El vigilante debe existir antes de tocar la barra.
        taskbar::spawn_watchdog();
        with_dock(|d| d.apply(true));

        drop::register(hwnd);
        let _ = RegisterShellHookWindow(hwnd);
        let _ = RegisterHotKey(hwnd, HK_NAV, MOD_WIN | MOD_NOREPEAT, VK_F3.0 as u32);
        let _ = RegisterHotKey(hwnd, HK_QUIT, MOD_WIN | MOD_SHIFT | MOD_NOREPEAT, VK_Q.0 as u32);
        let hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_MINIMIZEEND,
            None,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        SetTimer(hwnd, T_POLL, 1000, None);
        SetTimer(hwnd, T_FAST, 100, None);
        watch_trash();
        tray::start();
        update::start();

        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        message_loop();

        let _ = UnhookWinEvent(hook);
        let _ = RevokeDragDrop(hwnd);
        let t0 = std::time::Instant::now();
        // La barra primero: es lo que se nota si algo tarda en cerrarse.
        taskbar::restore();
        let t1 = t0.elapsed();
        island::finish();
        with_dock(|d| d.glass = None);
        std::mem::drop(queue);
        if cfg!(feature = "sim") {
            let _ = std::fs::write(config::base_dir().join("cierre.txt"), format!("barra {t1:?}, isla {:?}", t0.elapsed() - t1));
        }
        OleUninitialize();
    }
    Ok(())
}

unsafe fn message_loop() {
    let mut msg = MSG::default();
    loop {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_QUIT {
                return;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Animando: un fotograma por refresco de pantalla. En reposo: dormir.
        if with_dock(|d| d.frame()) == Some(true) {
            if DwmFlush().is_err() {
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        } else {
            let _ = WaitMessage();
        }
    }
}


/// La papelera se consulta en otro hilo: puede ser lento con muchos archivos.
fn watch_trash() {
    std::thread::spawn(|| {
        let mut last = None;
        loop {
            let mut i = SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
            if unsafe { SHQueryRecycleBinW(None, &mut i) }.is_ok() {
                let full = i.i64NumItems > 0;
                if last != Some(full) {
                    last = Some(full);
                    unsafe {
                        let h = apps::hwnd(MAIN_HWND.load(Ordering::Relaxed));
                        let _ = PostMessageW(h, WM_TRASH, WPARAM(full as usize), LPARAM(0));
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
    });
}

/// Relee las ventanas enseguida, sin esperar al repaso de cada segundo. Desde cualquier hilo.
pub fn poke() {
    unsafe {
        let _ = PostMessageW(apps::hwnd(MAIN_HWND.load(Ordering::Relaxed)), WM_REFRESH, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, ev: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    if matches!(ev, EVENT_SYSTEM_FOREGROUND | EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND) {
        let _ = PostMessageW(apps::hwnd(MAIN_HWND.load(Ordering::Relaxed)), WM_REFRESH, WPARAM(0), LPARAM(0));
    }
}

fn key(d: &mut Dock, vk: u16) {
    let Some(k) = d.kbd else { return };
    let n = d.items.len();
    let vertical = d.cfg.position != config::Pos::Bottom;
    let (next, prev, menu) =
        if vertical { (VK_DOWN, VK_UP, [VK_LEFT, VK_RIGHT]) } else { (VK_RIGHT, VK_LEFT, [VK_UP, VK_APPS]) };
    let step = |k: usize, s: usize| {
        let mut k = (k + s) % n;
        while d.items[k].kind.gap().is_some() {
            k = (k + s) % n;
        }
        k
    };
    let vk = VIRTUAL_KEY(vk);
    if vk == next || vk == VK_TAB {
        d.kbd = Some(step(k, 1));
    } else if vk == prev {
        d.kbd = Some(step(k, n - 1));
    } else if vk == VK_RETURN || vk == VK_SPACE || menu.contains(&vk) {
        let id = d.items[k].id.clone();
        d.kbd = None;
        d.push(if menu.contains(&vk) { Act::Menu(id) } else { Act::Click(id) });
    } else if vk == VK_ESCAPE {
        d.kbd = None;
        unsafe {
            let _ = SetForegroundWindow(apps::hwnd(d.foreground));
        }
    }
    d.dirty = true;
}

unsafe extern "system" fn dock_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let xy = || {
        let k = with_dock(|d| d.scale).unwrap_or(1.0);
        ((l.0 & 0xFFFF) as i16 as f32 / k, ((l.0 >> 16) & 0xFFFF) as i16 as f32 / k)
    };
    let main = h.0 as isize == MAIN_HWND.load(Ordering::Relaxed);
    // Lo que es de un monitor concreto pasa a ser asunto de su dock.
    let local = matches!(
        m,
        WM_MOUSEMOVE | WM_MOUSELEAVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_CAPTURECHANGED | WM_RBUTTONUP | WM_MBUTTONUP | WM_KEYDOWN | WM_KILLFOCUS | WM_HOTKEY
    ) || cfg!(feature = "sim") && m == WM_APP + 90;
    if local && with_dock(|d| d.select(h)) == Some(false) {
        return LRESULT(0);
    }
    match m {
        WM_MOUSEMOVE => {
            let p = xy();
            with_dock(|d| {
                if d.busy {
                    return;
                }
                d.mouse = Some(p);
                d.kbd = None;
                d.redraw = true;
                if d.drag.is_some() {
                    d.drag_move();
                }
            });
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            if !cfg!(feature = "sim") {
                let _ = TrackMouseEvent(&mut t);
            }
        }
        // Solo en pruebas: suelta los archivos de soltar.txt en el punto indicado.
        _ if cfg!(feature = "sim") && m == WM_APP + 90 => {
            let files: Vec<String> = std::fs::read_to_string(config::base_dir().join("soltar.txt"))
                .unwrap_or_default()
                .lines()
                .map(String::from)
                .collect();
            let (x, y) = xy();
            with_dock(|d| {
                d.update_drop(x, y, &files);
                let hint = std::mem::replace(&mut d.drop, DropHint::None);
                d.push(Act::Drop(hint, files));
            });
        }
        WM_MOUSELEAVE => {
            with_dock(|d| {
                if d.drag.is_none() && !d.dropping {
                    d.mouse = None;
                    d.dirty = true;
                }
            });
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN => {
            let p = xy();
            with_dock(|d| {
                d.mouse = Some(p);
                d.gap_press = d.on_gap(p.0, p.1);
            });
            minis::mute();
            let on = with_dock(|d| {
                let n = d.hit(p.0, p.1)?;
                d.drag = Some(Drag { id: d.items[n].id.clone(), start: p, active: false });
                Some(())
            });
            if on.flatten().is_some() {
                SetCapture(h);
            }
        }
        WM_LBUTTONUP => {
            let p = xy();
            with_dock(|d| {
                d.mouse = Some(p);
                if std::mem::take(&mut d.gap_press) && d.on_gap(p.0, p.1) {
                    d.push(Act::Desktop);
                }
                let id = d.drag.as_ref().map(|x| x.id.clone());
                if !d.drag_end() {
                    // Como en un botón: solo cuenta si se suelta sobre el mismo icono.
                    let over = d.hit(p.0, p.1).map(|n| d.items[n].id.clone());
                    if let Some(id) = id.filter(|i| over.as_ref() == Some(i)) {
                        d.push(if menus::ctrl_down() { Act::Menu(id) } else { Act::Click(id) });
                    }
                }
                d.dirty = true;
            });
            let _ = ReleaseCapture();
        }
        WM_CAPTURECHANGED => {
            with_dock(|d| {
                d.drag = None;
                d.dirty = true;
            });
        }
        WM_RBUTTONUP => {
            let p = xy();
            let mut c = POINT::default();
            let _ = GetCursorPos(&mut c);
            minis::mute();
            with_dock(|d| {
                let a = match d.hit(p.0, p.1) {
                    Some(n) => Act::Menu(d.items[n].id.clone()),
                    None => Act::DockMenu(c),
                };
                d.push(a);
            });
        }
        // Clic central en una ventana minimizada: cerrarla.
        WM_MBUTTONUP => {
            let p = xy();
            let hit = with_dock(|d| d.hit(p.0, p.1).map(|n| d.items[n].kind.clone()));
            if let Some(Some(dock::Kind::MinWin(w))) = hit {
                apps::close(w);
            }
        }
        WM_KEYDOWN => {
            with_dock(|d| key(d, w.0 as u16));
        }
        WM_KILLFOCUS => {
            with_dock(|d| {
                d.kbd = None;
                d.dirty = true;
            });
        }
        WM_HOTKEY if w.0 as i32 == HK_NAV => {
            with_dock(|d| {
                d.kbd = d.items.iter().position(|i| i.kind.gap().is_none());
                d.dirty = true;
            });
            let _ = SetForegroundWindow(h);
        }
        WM_HOTKEY if w.0 as i32 == HK_QUIT => {
            with_dock(|d| d.push(Act::QuitForeground));
        }
        WM_ACT => {
            let q = with_dock(|d| std::mem::take(&mut d.queue)).unwrap_or_default();
            q.into_iter().for_each(menus::run);
        }
        WM_REFRESH => {
            // Agrupa ráfagas de avisos en una sola lectura.
            SetTimer(h, T_REFRESH, 40, None);
        }
        WM_TIMER => match w.0 {
            T_REFRESH => {
                let _ = KillTimer(h, T_REFRESH);
                with_dock(|d| {
                    d.refresh();
                    if d.cfg.hide_taskbar {
                        taskbar::keep_hidden();
                    }
                });
            }
            T_POLL => {
                with_dock(|d| {
                    d.poll_screens();
                    d.refresh();
                    if !d.busy {
                        d.topmost();
                    }
                });
                if with_dock(|d| d.poll_night()) == Some(true) {
                    settings::refresh();
                }
            }
            _ => {
                with_dock(|d| {
                    d.each(|d| {
                        d.poll_cover();
                        d.poll_edge();
                        d.poll_leave();
                    });
                    if d.cfg.hide_taskbar {
                        taskbar::keep_hidden();
                    }
                    // Durante un menú el bucle principal no corre.
                    if d.busy {
                        d.frame();
                    }
                });
                minis::tick();
            }
        },
        WM_TRASH => {
            with_dock(|d| {
                d.trash_full = w.0 != 0;
                d.dirty = true;
            });
        }
        WM_UPDATE => {
            with_dock(|d| d.refresh());
            settings::refresh();
        }
        WM_VISTA => {
            let free = with_dock(|d| {
                d.refresh();
                !d.busy
            });
            if free == Some(true) {
                vista::toggle();
            }
        }
        WM_OPEN_SETTINGS => {
            with_dock(|d| d.push(Act::Settings));
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            with_dock(|d| d.place());
        }
        WM_SETTINGCHANGE => {
            with_dock(|d| {
                d.restyle();
            });
        }
        WM_OWN_THEME => {
            with_dock(|d| {
                d.cfg.match_island = false;
                d.cfg.save();
                d.restyle();
            });
            settings::refresh();
        }
        WM_APPBAR if w.0 as u32 == ABN_POSCHANGED => {
            with_dock(|d| {
                if !d.cfg.hide_taskbar {
                    d.bar_moved();
                }
            });
        }
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION => {
            if w.0 != 0 {
                with_dock(|d| d.unreserve());
                taskbar::restore();
            }
        }
        WM_CLOSE if !main => {
            let _ = PostMessageW(apps::hwnd(MAIN_HWND.load(Ordering::Relaxed)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        WM_CLOSE => {
            with_dock(|d| {
                d.unreserve();
                d.cfg.save();
                d.select(h);
                d.close_others();
            });
            let _ = DestroyWindow(h);
        }
        WM_DESTROY if main => PostQuitMessage(0),
        _ if m == SHELLHOOK.load(Ordering::Relaxed) && m != 0 => match w.0 as u32 {
            0x8006 => {
                with_dock(|d| d.flash(l.0));
            }
            1 | 2 | 4 | 0x8004 => {
                let _ = PostMessageW(h, WM_REFRESH, WPARAM(0), LPARAM(0));
            }
            _ => {}
        },
        // Explorer se ha reiniciado: su barra nueva aparece y nuestra reserva se pierde.
        _ if m == TASKBAR_CREATED.load(Ordering::Relaxed) && w.0 == tray::OWN_BROADCAST => {}
        _ if m == TASKBAR_CREATED.load(Ordering::Relaxed) && m != 0 => {
            with_dock(|d| {
                d.forget_appbar();
                d.apply(true);
            });
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

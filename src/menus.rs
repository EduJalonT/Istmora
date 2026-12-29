//! Menús contextuales y acciones. Todo se ejecuta sin tener prestado el `Dock`,
//! porque los menús y el shell bombean mensajes que vuelven a entrar en él.
use crate::apps::{self, Win};
use crate::config::*;
use crate::dock::{DropHint, Item, Kind};
use crate::{island, minis, settings, stack, tray, update, vista, with_dock, Act};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Win + W: Windows no ofrece otra forma de abrir su panel de widgets.
const WIDGETS: &[VIRTUAL_KEY] = &[VK_LWIN, VK_W];
/// Win + D: muestra el escritorio, y otra vez devuelve las ventanas a su sitio.
const DESKTOP: &[VIRTUAL_KEY] = &[VK_LWIN, VK_D];

#[derive(Clone)]
enum Do {
    Activate(isize),
    RestoreAll,
    CloseAll,
    Launch,
    Reveal,
    Unpin,
    Pin,
    HideApp,
    ShowApp,
    Quit,
    Kill,
    OpenPath(String),
    OpenFile(String),
    RemoveFolder(String),
    EmptyTrash,
    Settings,
    Cfg(fn(&mut Config), bool),
    AddApp,
    AddFile,
    AddFolder,
    AddBuiltin(PinKind),
    Island,
    IslandSettings,
    Chord(&'static [VIRTUAL_KEY]),
    TaskMgr,
    TraySettings,
    TaskView,
    Update,
    Tray(tray::Entry),
    Desktop,
    SetIcon,
    ResetIcon,
    Exit,
}

enum M {
    I(String, bool, Do),
    Sep,
    Sub(&'static str, Vec<M>),
    Tray(String, tray::Entry),
}

/// Icono como mapa de bits con transparencia para un menú.
unsafe fn icon_bitmap(h: isize, px: i32) -> Option<HBITMAP> {
    let mut bi = BITMAPINFO::default();
    bi.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: px,
        biHeight: -px,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    let mut bits = std::ptr::null_mut();
    let b = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok();
    if let Some(b) = b {
        let old = SelectObject(dc, b);
        let _ = DrawIconEx(dc, 0, 0, HICON(h as *mut _), px, px, 0, None, DI_NORMAL);
        SelectObject(dc, old);
    }
    let _ = DeleteDC(dc);
    b
}

fn i(s: &str, d: Do) -> M {
    M::I(s.into(), false, d)
}

fn build(menu: HMENU, items: Vec<M>, acts: &mut Vec<Do>, bmps: &mut Vec<HBITMAP>, px: i32) {
    unsafe {
        for it in items {
            let _ = match it {
                M::Sep => AppendMenuW(menu, MF_SEPARATOR, 0, None),
                M::I(s, chk, d) => {
                    acts.push(d);
                    // '&' marcaría una tecla de acceso.
                    let s: String = if s.chars().count() > 60 { s.chars().take(58).chain(['…']).collect() } else { s };
                    let f = if chk { MF_STRING | MF_CHECKED } else { MF_STRING };
                    AppendMenuW(menu, f, acts.len(), &HSTRING::from(s.replace('&', "&&")))
                }
                M::Tray(s, e) => {
                    let bmp = icon_bitmap(e.icon, px);
                    acts.push(Do::Tray(e));
                    let r = AppendMenuW(menu, MF_STRING, acts.len(), &HSTRING::from(s.replace('&', "&&")));
                    if let Some(b) = bmp {
                        bmps.push(b);
                        let mi = MENUITEMINFOW {
                            cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                            fMask: MIIM_BITMAP,
                            hbmpItem: b,
                            ..Default::default()
                        };
                        let _ = SetMenuItemInfoW(menu, acts.len() as u32, false, &mi);
                    }
                    r
                }
                M::Sub(s, v) => match CreatePopupMenu() {
                    Ok(sub) => {
                        build(sub, v, acts, bmps, px);
                        AppendMenuW(menu, MF_POPUP, sub.0 as usize, &HSTRING::from(s))
                    }
                    Err(e) => Err(e),
                },
            };
        }
    }
}

fn show(items: Vec<M>, at: POINT) -> Option<Do> {
    let (h, pos, prev, scale) = with_dock(|d| {
        d.busy = true;
        (d.hwnd, d.cfg.position, d.foreground, d.scale)
    })?;
    let mut acts = vec![];
    let mut bmps = vec![];
    let id = unsafe {
        let menu = CreatePopupMenu().ok()?;
        build(menu, items, &mut acts, &mut bmps, (16.0 * scale).round() as i32);
        let _ = SetForegroundWindow(h);
        let al = match pos {
            Pos::Bottom => TPM_CENTERALIGN | TPM_BOTTOMALIGN,
            Pos::Left => TPM_LEFTALIGN | TPM_VCENTERALIGN,
            Pos::Right => TPM_RIGHTALIGN | TPM_VCENTERALIGN,
        };
        let id = TrackPopupMenu(menu, al | TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0, h, None);
        let _ = DestroyMenu(menu);
        for b in bmps {
            let _ = DeleteObject(b);
        }
        if GetForegroundWindow() == h && crate::dock::is_window(prev) {
            let _ = SetForegroundWindow(apps::hwnd(prev));
        }
        id.0 as usize
    };
    with_dock(|d| {
        d.busy = false;
        d.mouse = None;
        d.dirty = true;
    });
    (id > 0).then(|| acts[id - 1].clone())
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}

pub fn win_down() -> bool {
    down(VK_LWIN) || down(VK_RWIN)
}

pub fn alt_down() -> bool {
    down(VK_MENU)
}

pub fn ctrl_down() -> bool {
    down(VK_CONTROL)
}

/// Evita que al soltar Win (o Alt) se abra Inicio o el menú de la ventana.
fn swallow_modifier() {
    apps::chord(&[VIRTUAL_KEY(0xE8)]);
}

pub fn run(a: Act) {
    match a {
        Act::Click(id) => click(&id),
        Act::Menu(id) => item_menu(&id),
        Act::DockMenu(p) => dock_menu(p),
        Act::Settings => settings::open(),
        Act::Apply(full) => {
            with_dock(|d| d.apply(full));
            settings::refresh();
        }
        Act::Drop(hint, files) => dropped(hint, files),
        Act::Desktop => show_desktop(),
        Act::QuitForeground => {
            let wins = with_dock(|d| {
                d.refresh();
                let f = d.foreground;
                d.items.iter().find(|i| i.wins.iter().any(|w| w.hwnd == f)).map(|i| i.wins.clone())
            });
            if let Some(Some(w)) = wins {
                w.iter().for_each(|w| apps::close(w.hwnd));
            }
        }
    }
}

fn path_of(it: &Item) -> Option<String> {
    match &it.kind {
        Kind::App(p) if !it.wins.is_empty() && !p.aumid.contains('!') => Some(it.wins[0].exe_raw.clone()),
        Kind::App(p) if !p.exe.is_empty() && !p.aumid.contains('!') => Some(p.exe.clone()),
        Kind::App(p) if !p.target.starts_with("shell:") => Some(p.target.clone()),
        Kind::Folder(p) | Kind::File(p) => Some(p.clone()),
        _ => None,
    }
}

fn show_desktop() {
    if cfg!(feature = "sim") {
        // En las pruebas no se tocan las ventanas de nadie.
        let _ = std::fs::write(base_dir().join("escritorio.txt"), "1");
    } else if !vista::is_open() {
        apps::chord(DESKTOP);
    }
}

/// Copia la imagen elegida, para que el icono siga aunque se borre la original.
fn set_icon(id: &str, file: &str) -> Option<()> {
    let from = std::path::Path::new(file);
    crate::gfx::Image::from_file(from)?;
    std::fs::create_dir_all(icons_dir()).ok()?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
    let name = format!("{now}.{}", from.extension()?.to_string_lossy().to_lowercase());
    std::fs::copy(from, icons_dir().join(&name)).ok()?;
    reset_icon(id);
    with_dock(|d| {
        d.cfg.custom_icons.insert(id.into(), name);
        d.cfg.save();
    });
    Some(())
}

fn reset_icon(id: &str) {
    let old = with_dock(|d| {
        let old = d.cfg.custom_icons.remove(id);
        d.cfg.save();
        d.dirty = true;
        old
    });
    if let Some(name) = old.flatten().as_deref().and_then(|n| std::path::Path::new(n).file_name()) {
        let _ = std::fs::remove_file(icons_dir().join(name));
    }
}

/// Las opciones de icono de una app.
fn icon_items(m: &mut Vec<M>, id: &str) {
    m.push(i("Cambiar icono…", Do::SetIcon));
    if with_dock(|d| d.cfg.custom_icons.contains_key(id)) == Some(true) {
        m.push(i("Restaurar icono original", Do::ResetIcon));
    }
}

fn open_explorer() {
    apps::shell("explorer.exe", "");
}

fn click(id: &str) {
    let Some(Some((it, fg, all))) = with_dock(|d| {
        d.refresh();
        let all: Vec<Win> = d.items.iter().flat_map(|i| i.wins.clone()).collect();
        d.item(id).cloned().map(|i| (i, d.foreground, all))
    }) else {
        return;
    };
    let (win, alt) = (win_down(), alt_down());
    if win || alt {
        swallow_modifier();
    }
    if win && alt {
        // Alt+Win+clic: minimizar el resto.
        for w in all.iter().filter(|w| !w.minimized && !it.wins.iter().any(|o| o.hwnd == w.hwnd)) {
            apps::minimize(w.hwnd);
        }
    } else if win {
        if let Some(p) = path_of(&it) {
            apps::reveal(&p);
        }
        return;
    } else if alt {
        // Alt+clic: minimizar la app actual y pasar a esta.
        if let Some(cur) = all.iter().find(|w| w.hwnd == fg) {
            let same = |w: &&Win| w.pid == cur.pid && !it.wins.iter().any(|o| o.hwnd == w.hwnd);
            all.iter().filter(same).for_each(|w| apps::minimize(w.hwnd));
        }
    }
    match &it.kind {
        Kind::Start => apps::chord(&[VK_LWIN]),
        Kind::Widgets => apps::chord(WIDGETS),
        Kind::TaskView => vista::toggle(),
        Kind::Tray | Kind::TrayShown => tray_menu(id),
        Kind::Settings => settings::open(),
        Kind::WinSettings if !it.wins.is_empty() => switch(&it, fg),
        Kind::WinSettings => apps::shell("ms-settings:", ""),
        Kind::MinWin(h) => apps::activate(*h),
        Kind::MinGroup => {
            if let Some((at, pos, scale, mon, dark)) =
                with_dock(|d| (d.anchor(id), d.cfg.position, d.scale, d.mon, d.dark))
            {
                minis::toggle(at, pos, scale, mon, dark);
            }
        }
        Kind::Trash => apps::shell("explorer.exe", "shell:RecycleBinFolder"),
        Kind::Folder(p) => open_stack(&it.id, p, &it.name),
        Kind::File(p) => apps::shell(p, ""),
        Kind::Explorer | Kind::App(_) if !it.wins.is_empty() => switch(&it, fg),
        Kind::Explorer => {
            with_dock(|d| d.launched(id));
            open_explorer();
        }
        Kind::App(p) => {
            with_dock(|d| d.launched(id));
            apps::launch(p);
        }
        Kind::Sep | Kind::Split | Kind::Wide => {}
    }
}

/// Trae la app al frente; si ya lo está, pasa a su siguiente ventana o la minimiza.
fn switch(it: &Item, fg: isize) {
    let open: Vec<&Win> = it.wins.iter().filter(|w| !w.minimized).collect();
    if !it.wins.iter().any(|w| w.hwnd == fg) {
        apps::activate(open.first().unwrap_or(&&it.wins[0]).hwnd);
    } else if open.len() > 1 {
        // EnumWindows va por orden de apilado: la última es la menos reciente.
        apps::activate(open.last().unwrap().hwnd);
    } else {
        apps::minimize(fg);
    }
}

fn open_stack(id: &str, path: &str, title: &str) {
    if let Some((at, pos, scale, mon, dark)) =
        with_dock(|d| (d.anchor(id), d.cfg.position, d.scale, d.mon, d.dark))
    {
        stack::open(path, title, at, pos, scale, mon, dark);
    }
}

/// Iconos de la bandeja con su nombre. Elegir uno equivale a su clic derecho nativo.
fn tray_menu(id: &str) {
    let Some(at) = with_dock(|d| d.anchor(id)) else { return };
    let all = tray::list();
    // Con los dos botones, cada uno lleva lo suyo; con uno solo, ahí están todos.
    let (shown, split) = (id == "trayshown", with_dock(|d| d.cfg.tray_shown && d.cfg.tray_hidden) == Some(true));
    let which = if split { tray::which_shown(&all) } else { vec![shown; all.len()] };
    let mut m: Vec<(String, tray::Entry)> = all
        .iter()
        .zip(which)
        .filter(|(_, s)| *s == shown)
        .map(|(e, _)| {
            let tip = e.tip.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" · ");
            let t = if tip.is_empty() { apps::name_of_window(e.hwnd) } else { tip };
            let t = if t.chars().count() > 60 { t.chars().take(58).chain(['…']).collect() } else { t };
            (t, e.clone())
        })
        .filter(|(t, _)| !t.is_empty())
        .collect();
    m.sort_by_key(|(t, _)| t.to_lowercase());
    if cfg!(feature = "sim") {
        let s: String = m.iter().map(|(t, e)| format!("{}\t{}\t{t}\n", e.hwnd, e.uid)).collect();
        let _ = std::fs::write(base_dir().join(format!("lista-{id}.txt")), s);
    }
    let mut m: Vec<M> = m.into_iter().map(|(t, e)| M::Tray(t, e)).collect();
    if !m.is_empty() {
        m.push(M::Sep);
    }
    if shown {
        m.push(i("Elegir qué apps son visibles…", Do::TraySettings));
        m.push(i("Quitar de la barra", Do::Cfg(|c| c.tray_shown = false, false)));
    } else {
        m.push(i("Wi-Fi, sonido y batería", Do::Chord(&[VK_LWIN, VK_A])));
        m.push(i("Notificaciones", Do::Chord(&[VK_LWIN, VK_N])));
        m.push(i("Quitar de la barra", Do::Cfg(|c| c.tray_hidden = false, false)));
    }
    let d = show(m, at);
    tray::free(&all);
    if let Some(d) = d {
        exec(d, None);
    }
}

fn item_menu(id: &str) {
    let Some(Some((it, at, fg))) = with_dock(|d| {
        d.refresh();
        d.item(id).cloned().map(|i| (i, d.anchor(id), d.foreground))
    }) else {
        return;
    };
    let force = alt_down();
    let mut m: Vec<M> = vec![];
    for w in &it.wins {
        let t = if w.minimized { format!("◇ {}", w.title) } else { w.title.clone() };
        m.push(M::I(t, w.hwnd == fg, Do::Activate(w.hwnd)));
    }
    if !m.is_empty() {
        m.push(M::Sep);
    }
    let visible = it.wins.iter().any(|w| !w.minimized);
    match &it.kind {
        Kind::Explorer => {
            m.push(i("Nueva ventana del Explorador", Do::Launch));
            if !it.wins.is_empty() {
                m.push(if visible { i("Minimizar", Do::HideApp) } else { i("Restaurar", Do::ShowApp) });
                m.push(i("Cerrar ventanas", Do::Quit));
            }
            icon_items(&mut m, id);
            if it.pin.is_some() {
                m.push(i("Desanclar de la barra", Do::Unpin));
            }
        }
        Kind::App(_) => {
            m.push(i(if it.wins.is_empty() { "Abrir" } else { "Nueva ventana" }, Do::Launch));
            m.push(if it.pin.is_some() {
                i("Desanclar de la barra", Do::Unpin)
            } else {
                i("Anclar a la barra", Do::Pin)
            });
            icon_items(&mut m, id);
            if path_of(&it).is_some() {
                m.push(i("Mostrar en el Explorador", Do::Reveal));
            }
            if !it.wins.is_empty() {
                m.push(M::Sep);
                m.push(if visible { i("Minimizar", Do::HideApp) } else { i("Restaurar", Do::ShowApp) });
                m.push(if force { i("Finalizar tarea", Do::Kill) } else { i(if it.wins.len() > 1 { "Cerrar todas las ventanas" } else { "Cerrar ventana" }, Do::Quit) });
            }
        }
        Kind::Folder(p) => {
            m.push(i("Abrir en el Explorador", Do::OpenPath(p.clone())));
            m.push(i("Quitar de la barra", Do::RemoveFolder(p.clone())));
        }
        Kind::File(p) => {
            m.push(i("Abrir", Do::OpenFile(p.clone())));
            m.push(i("Mostrar en el Explorador", Do::Reveal));
            m.push(i("Quitar de la barra", Do::RemoveFolder(p.clone())));
        }
        Kind::Trash => {
            m.push(i("Abrir", Do::OpenPath("shell:RecycleBinFolder".into())));
            m.push(i("Vaciar Papelera…", Do::EmptyTrash));
            m.push(M::Sep);
            m.push(i("Quitar de la barra", Do::Cfg(|c| c.trash = false, false)));
        }
        Kind::MinGroup => {
            for (h, t, _) in with_dock(|d| d.minis()).unwrap_or_default() {
                m.push(i(&t, Do::Activate(h)));
            }
            m.push(M::Sep);
            m.push(i("Restaurar todas", Do::RestoreAll));
            m.push(i("Cerrar todas", Do::CloseAll));
            m.push(M::Sep);
            m.push(i("No agrupar", Do::Cfg(|c| c.group_minimized = false, false)));
        }
        Kind::MinWin(h) => {
            m.push(i("Restaurar", Do::Activate(*h)));
            m.push(i("Cerrar", Do::Quit));
        }
        Kind::Tray | Kind::TrayShown => return tray_menu(id),
        Kind::Widgets => {
            m.push(i("Abrir widgets", Do::Chord(WIDGETS)));
            m.push(M::Sep);
            m.push(i("Quitar de la barra", Do::Cfg(|c| c.widgets = false, false)));
        }
        Kind::TaskView => {
            m.push(i("Vista de tareas", Do::TaskView));
            m.push(i("Vista de tareas de Windows", Do::Chord(&[VK_LWIN, VK_TAB])));
            m.push(M::Sep);
            m.push(i("Escritorio anterior", Do::Chord(&[VK_LWIN, VK_CONTROL, VK_LEFT])));
            m.push(i("Escritorio siguiente", Do::Chord(&[VK_LWIN, VK_CONTROL, VK_RIGHT])));
            m.push(M::Sep);
            m.push(i("Escritorio nuevo", Do::Chord(&[VK_LWIN, VK_CONTROL, VK_D])));
            let on = with_dock(|d| d.cfg.win_tab) == Some(true);
            m.push(M::I("Win + Tab abre esta vista".into(), on, Do::Cfg(|c| c.win_tab = !c.win_tab, false)));
            m.push(i("Quitar de la barra", Do::Cfg(|c| c.task_view = false, false)));
        }
        Kind::Start => {
            icon_items(&mut m, id);
            m.push(i("Desanclar de la barra", Do::Unpin));
        }
        Kind::WinSettings => {
            m.push(i("Abrir Configuración de Windows", Do::OpenFile("ms-settings:".into())));
            m.push(i("Pantalla", Do::OpenFile("ms-settings:display".into())));
            m.push(i("Red e Internet", Do::OpenFile("ms-settings:network-status".into())));
            m.push(i("Bluetooth y dispositivos", Do::OpenFile("ms-settings:connecteddevices".into())));
            m.push(i("Aplicaciones instaladas", Do::OpenFile("ms-settings:appsfeatures".into())));
            m.push(M::Sep);
            if !it.wins.is_empty() {
                m.push(i("Cerrar ventana", Do::Quit));
            }
            m.push(i("Quitar de la barra", Do::Cfg(|c| c.win_settings = false, false)));
        }
        Kind::Settings => return dock_menu(at),
        Kind::Sep | Kind::Split | Kind::Wide => return,
    }
    if let Some(d) = show(m, at) {
        exec(d, Some(&it));
    }
}

fn dock_menu(at: POINT) {
    let Some((c, pos)) = with_dock(|d| {
        // Junto al dock, no encima.
        let edge = d.anchor("");
        let p = match d.cfg.position {
            Pos::Bottom => POINT { x: at.x, y: edge.y },
            _ => POINT { x: edge.x, y: at.y },
        };
        (d.cfg.clone(), p)
    }) else {
        return;
    };
    let has = |k: PinKind| c.pins.iter().any(|p| p.kind == k);
    let mut add = vec![i("App…", Do::AddApp), i("Archivo…", Do::AddFile), i("Carpeta…", Do::AddFolder)];
    for k in [PinKind::Start, PinKind::Explorer] {
        if !has(k) {
            add.push(i(&Pin::builtin(k).name, Do::AddBuiltin(k)));
        }
    }
    if !c.widgets {
        add.push(i("Widgets", Do::Cfg(|c| c.widgets = true, false)));
    }
    if !c.task_view {
        add.push(i("Vista de tareas", Do::Cfg(|c| c.task_view = true, false)));
    }
    if !c.win_settings {
        add.push(i("Configuración de Windows", Do::Cfg(|c| c.win_settings = true, false)));
    }
    if !c.tray_shown {
        add.push(i("Apps visibles de la bandeja", Do::Cfg(|c| c.tray_shown = true, false)));
    }
    let mut m = vec![
        M::Sub(
            "Ocultar el dock",
            vec![
                M::I("Nunca".into(), !c.hides(), Do::Cfg(|c| (c.autohide, c.smart_hide) = (false, false), true)),
                M::I("Siempre".into(), c.autohide, Do::Cfg(|c| (c.autohide, c.smart_hide) = (true, false), true)),
                M::I("Solo si lo tapan".into(), c.smart_hide, Do::Cfg(|c| (c.autohide, c.smart_hide) = (false, true), true)),
            ],
        ),
        M::I("Ampliación".into(), c.magnify, Do::Cfg(|c| c.magnify = !c.magnify, false)),
        M::Sub(
            "Posición en pantalla",
            vec![
                M::I("Izquierda".into(), c.position == Pos::Left, Do::Cfg(|c| c.position = Pos::Left, true)),
                M::I("Abajo".into(), c.position == Pos::Bottom, Do::Cfg(|c| c.position = Pos::Bottom, true)),
                M::I("Derecha".into(), c.position == Pos::Right, Do::Cfg(|c| c.position = Pos::Right, true)),
            ],
        ),
        M::Sub(
            "Estilo",
            vec![
                M::I("Cristal".into(), c.theme == Theme::Glass, Do::Cfg(|c| c.theme = Theme::Glass, false)),
                M::I("Oscuro".into(), c.theme == Theme::Dark, Do::Cfg(|c| c.theme = Theme::Dark, false)),
                M::I("Claro".into(), c.theme == Theme::Light, Do::Cfg(|c| c.theme = Theme::Light, false)),
                M::I("Según Windows".into(), c.theme == Theme::Auto, Do::Cfg(|c| c.theme = Theme::Auto, false)),
                M::Sep,
                M::I("Orilla".into(), c.theme == Theme::Shoreline, Do::Cfg(|c| c.theme = Theme::Shoreline, false)),
                M::I("Brasa".into(), c.theme == Theme::Ember, Do::Cfg(|c| c.theme = Theme::Ember, false)),
                M::I("Pradera".into(), c.theme == Theme::Meadow, Do::Cfg(|c| c.theme = Theme::Meadow, false)),
                M::I("Lago nocturno".into(), c.theme == Theme::NightLake, Do::Cfg(|c| c.theme = Theme::NightLake, false)),
                M::Sep,
                M::I(
                    "Oscuro al atardecer".into(),
                    c.night == Night::Sunset,
                    Do::Cfg(|c| c.night = if c.night == Night::Sunset { Night::Off } else { Night::Sunset }, false),
                ),
            ],
        ),
        M::Sub("Añadir a la barra", add),
        M::Sep,
        i("Mostrar escritorio", Do::Desktop),
        i("Wi-Fi, sonido y batería", Do::Chord(&[VK_LWIN, VK_A])),
        i("Notificaciones", Do::Chord(&[VK_LWIN, VK_N])),
        i("Administrador de tareas", Do::TaskMgr),
        M::Sep,
        M::I("Isla".into(), c.island, Do::Cfg(|c| c.island = !c.island, false)),
    ];
    if c.island {
        m.push(i("Abrir la isla", Do::Island));
        m.push(i("Ajustes de la isla…", Do::IslandSettings));
    }
    if let Some(v) = update::ready() {
        m.splice(0..0, [i(&format!("Actualizar a la versión {v} y reiniciar"), Do::Update), M::Sep]);
    }
    m.extend([
        M::Sep,
        i("Ajustes del Dock…", Do::Settings),
        i("Salir y restaurar la barra de Windows", Do::Exit),
    ]);
    if let Some(d) = show(m, pos) {
        exec(d, None);
    }
}

fn exec(d: Do, it: Option<&Item>) {
    let id = it.map(|i| i.id.clone()).unwrap_or_default();
    let wins = it.map(|i| i.wins.clone()).unwrap_or_default();
    match d {
        Do::Activate(h) => apps::activate(h),
        Do::RestoreAll | Do::CloseAll => {
            let f = if matches!(d, Do::CloseAll) { apps::close } else { apps::activate };
            with_dock(|d| d.minis()).unwrap_or_default().into_iter().for_each(|m| f(m.0));
        }
        Do::Launch => match it.map(|i| &i.kind) {
            Some(Kind::App(p)) => {
                if wins.is_empty() {
                    with_dock(|d| d.launched(&id));
                }
                apps::launch(p)
            }
            _ => open_explorer(),
        },
        Do::Reveal => {
            if let Some(p) = it.and_then(path_of) {
                apps::reveal(&p);
            }
        }
        Do::Pin => {
            if let Some(Kind::App(p)) = it.map(|i| i.kind.clone()) {
                with_dock(|d| d.pin(p, None));
            }
        }
        Do::Unpin => {
            with_dock(|d| {
                d.unpin(&id);
                d.cfg.save();
                d.refresh();
            });
        }
        Do::HideApp => wins.iter().for_each(|w| apps::minimize(w.hwnd)),
        Do::ShowApp => wins.iter().rev().for_each(|w| apps::activate(w.hwnd)),
        Do::Quit => match it.map(|i| &i.kind) {
            Some(Kind::MinWin(h)) => apps::close(*h),
            _ => wins.iter().for_each(|w| apps::close(w.hwnd)),
        },
        Do::Kill => {
            let mut pids: Vec<u32> = wins.iter().map(|w| w.pid).collect();
            pids.sort();
            pids.dedup();
            pids.into_iter().for_each(apps::kill);
        }
        Do::OpenPath(p) => apps::shell("explorer.exe", &format!("\"{p}\"")),
        Do::OpenFile(p) => apps::shell(&p, ""),
        Do::RemoveFolder(p) => {
            with_dock(|d| {
                d.cfg.files.retain(|x| *x != p);
                d.cfg.folders.retain(|x| *x != p);
                d.cfg.save();
                d.refresh();
            });
        }
        Do::EmptyTrash => {
            // Sin banderas: Windows pide confirmación antes de borrar.
            std::thread::spawn(|| unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let _ = SHEmptyRecycleBinW(HWND::default(), None, 0);
                CoUninitialize();
            });
        }
        Do::Desktop => show_desktop(),
        Do::SetIcon => {
            if let Some(p) = pick(Pick::Image) {
                if set_icon(&id, &p).is_none() {
                    unsafe {
                        MessageBoxW(None, w!("No se pudo usar esa imagen. Prueba con un archivo PNG o ICO."), w!("Istmora"), MB_ICONWARNING);
                    }
                }
            }
        }
        Do::ResetIcon => reset_icon(&id),
        Do::Settings => settings::open(),
        Do::Cfg(f, full) => {
            with_dock(|d| {
                f(&mut d.cfg);
                d.cfg.save();
            });
            with_dock(|d| d.apply(full));
            settings::refresh();
        }
        Do::AddApp => {
            if let Some(p) = pick(Pick::App).and_then(|p| apps::pin_from_path(&p)) {
                with_dock(|d| d.pin(p, None));
            }
        }
        Do::AddFile | Do::AddFolder => {
            if let Some(p) = pick(if matches!(d, Do::AddFile) { Pick::File } else { Pick::Folder }) {
                add_places(&[p]);
            }
        }
        Do::AddBuiltin(k) => {
            with_dock(|d| d.pin(Pin::builtin(k), None));
        }
        Do::Island => island::toggle(),
        Do::IslandSettings => island::settings(),
        Do::Chord(k) => apps::chord(k),
        Do::TaskView => vista::toggle(),
        Do::Update => update::install(),
        Do::Tray(e) => tray::right_click(&e),
        Do::TraySettings => apps::shell("ms-settings:taskbar", ""),
        Do::TaskMgr => apps::shell("taskmgr.exe", ""),
        Do::Exit => {
            if let Some(h) = with_dock(|d| d.hwnd) {
                unsafe {
                    let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

/// Ancla carpetas y archivos en la región derecha.
fn add_places(files: &[String]) {
    with_dock(|d| {
        for f in files {
            let p = std::path::Path::new(f);
            let list = match () {
                _ if p.is_dir() => &mut d.cfg.folders,
                _ if p.is_file() => &mut d.cfg.files,
                _ => continue,
            };
            if !list.iter().any(|x| x.eq_ignore_ascii_case(f)) {
                list.push(f.clone());
            }
        }
        d.cfg.save();
        d.refresh();
    });
}

#[derive(PartialEq)]
enum Pick {
    App,
    File,
    Folder,
    Image,
}

fn pick(what: Pick) -> Option<String> {
    unsafe {
        let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        // No seguir accesos directos: conservan argumentos e icono.
        let o = dlg.GetOptions().ok()? | FOS_NODEREFERENCELINKS | FOS_FORCEFILESYSTEM;
        dlg.SetOptions(if what == Pick::Folder { o | FOS_PICKFOLDERS } else { o }).ok()?;
        if what == Pick::Image {
            use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
            let _ = dlg.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Imágenes"), pszSpec: w!("*.png;*.ico;*.jpg;*.jpeg;*.bmp;*.webp") }]);
        }
        if what == Pick::App {
            if let Ok(d) = SHGetKnownFolderItem::<_, IShellItem>(&FOLDERID_CommonPrograms, KF_FLAG_DEFAULT, None) {
                let _ = dlg.SetDefaultFolder(&d);
            }
        }
        dlg.Show(HWND::default()).ok()?;
        let p = dlg.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

fn dropped(hint: DropHint, files: Vec<String>) {
    match hint {
        DropHint::None => {}
        DropHint::AddFolder => add_places(&files),
        DropHint::PinAt(n) => {
            for p in files.iter().rev().filter_map(|f| apps::pin_from_path(f)) {
                with_dock(|d| d.pin(p, Some(n)));
            }
        }
        DropHint::OnItem(id) => {
            let Some(Some(it)) = with_dock(|d| d.item(&id).cloned()) else { return };
            match &it.kind {
                Kind::Trash => apps::file_op(&files, None),
                Kind::Folder(p) => apps::file_op(&files, Some(p)),
                Kind::App(p) => {
                    // Las ancladas tienen su propio lanzador; las demás, su ejecutable.
                    apps::open_with(p, &files);
                    if it.wins.is_empty() {
                        with_dock(|d| d.launched(&id));
                    }
                }
                _ => {}
            }
        }
    }
}

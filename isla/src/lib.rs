//! La isla dinámica de Istmora, en un hilo propio de su mismo proceso, y el
//! cristal que usa el dock. Licencias: `LICENSE` y `..\LICENCIAS.txt`.
#![allow(dead_code, unused_imports)]
#[macro_use]
mod i18n;
mod ai;
mod app;

mod backup;
mod calendar;
mod clipboard;
mod controls;
mod notes;
mod notifications;
mod config;
mod events;
pub mod glass;
mod kept;
mod launch;
mod layout;
mod log;
mod monitors;
mod music;
mod net;
mod panels;
mod settings;
mod shelf;
mod setup;
mod store;
mod support;
mod switcher;
mod taskbar;
mod popups;
mod presence;
mod preview;

mod render;
mod screentime;
mod search;
mod taskmgr;
mod todo;
mod tools;
mod ui;
mod update;
mod wallpaper;
mod widgets;
mod window;
mod winver;

use std::sync::OnceLock;

use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, FindWindowW, GetMessageW, MSG, PostMessageW, TranslateMessage, WM_APP};
use windows::core::{Result, w};

/// Cómo hablar con la barra de Windows: Istmora tiene que apartar su ventana antes.
pub type AppBar = fn(u32, *mut core::ffi::c_void) -> usize;
static APPBAR: OnceLock<AppBar> = OnceLock::new();

pub fn set_appbar(f: AppBar) {
    let _ = APPBAR.set(f);
}

pub(crate) fn appbar(msg: u32, d: &mut windows::Win32::UI::Shell::APPBARDATA) -> usize {
    match APPBAR.get() {
        Some(f) => f(msg, d as *mut _ as *mut _),
        None => unsafe { windows::Win32::UI::Shell::SHAppBarMessage(msg, d) },
    }
}

/// Lo que la isla pide al programa que la contiene.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    Quit,
    Restart,
    DockSettings,
    /// Se ha elegido un tema propio para la isla: que deje de seguir al dock.
    OwnTheme,
}

/// El estilo del dock, para que la isla lleve el mismo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look {
    pub tint: [u8; 4],
    pub light_text: bool,
    pub accent: [u8; 3],
    pub glass: bool,
}

/// `None`: la isla usa el tema elegido en sus propios ajustes.
pub fn set_look(l: Option<Look>) {
    use config::{Backdrop, Rgba, Theme};
    let theme = l.map(|l| {
        let ink = |a| if l.light_text { Rgba(0xFF, 0xFF, 0xFF, a) } else { Rgba(0x1C, 0x1C, 0x1E, a) };
        let [r, g, b, a] = l.tint;
        Theme {
            backdrop: if l.glass || a < 0xFF { Backdrop::Glass } else { Backdrop::Solid },
            tint: Rgba(r, g, b, a),
            text: ink(0xFF),
            subtext: ink(0xA6),
            accent: Rgba(l.accent[0], l.accent[1], l.accent[2], 0xFF),
            // Un fondo liso conserva su opacidad aunque no haya desenfoque.
            chosen: !l.glass,
        }
    });
    if config::set_host_look(theme) {
        post(WM_HOST, HOST_LOOK);
    }
}

static PLACE: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);

/// Latitud y longitud del lugar del tiempo, cuando la isla ya lo ha buscado.
pub fn place() -> Option<(f64, f64)> {
    PLACE.lock().ok().and_then(|p| *p)
}

pub(crate) fn set_place(at: (f64, f64)) {
    if let Ok(mut p) = PLACE.lock() {
        *p = Some(at);
    }
}

static HOST: OnceLock<fn(Ask)> = OnceLock::new();

pub(crate) const WM_HOST: u32 = WM_APP + 900;
const HOST_TOGGLE: usize = 1;
pub(crate) const HOST_CONTROLS: usize = 2;
pub(crate) const HOST_LOOK: usize = 3;

pub(crate) fn ask_host(a: Ask) -> bool {
    HOST.get().map(|f| f(a)).is_some()
}

fn post(msg: u32, what: usize) -> bool {
    unsafe { FindWindowW(window::overlay::CLASS_NAME, None).is_ok_and(|h| PostMessageW(Some(h), msg, WPARAM(what), LPARAM(0)).is_ok()) }
}

pub fn is_open() -> bool {
    unsafe { FindWindowW(window::overlay::CLASS_NAME, None).is_ok() }
}

/// Abre o cierra la isla.
pub fn toggle() -> bool {
    post(WM_HOST, HOST_TOGGLE)
}

/// Abre la isla en los controles rápidos (sonido, Wi-Fi, Bluetooth, brillo).
pub fn open_controls() -> bool {
    post(WM_HOST, HOST_CONTROLS)
}

pub fn open_settings() -> bool {
    post(events::WM_APP_SHOW, 1)
}

pub fn stop() -> bool {
    post(events::WM_APP_QUIT, 0)
}

/// El programa se vuelve a abrir a sí mismo para leer iconos. `true`: era eso.
pub fn helper(args: &[String]) -> bool {
    let is = taskbar::icon_helper::is_helper(args);
    if is {
        taskbar::icon_helper::run();
    }
    is
}

/// Logo sin placa de una app empaquetada (ancho, alto, BGRA premultiplicado),
/// como lo muestra la barra de Windows. Requiere COM en el hilo que llama.
pub fn unplated_logo(source: &str, px: i32) -> Option<(u32, u32, Vec<u8>)> {
    taskbar::icons::unplated(source, px)
}

/// Lo que responde esa dirección, si contesta bien y no pasa de `most` bytes.
/// Bloquea: para un hilo aparte.
pub fn fetch(url: &str, most: u32) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    net::Net::new().and_then(|n| n.bytes_up_to(url, most)).ok().flatten()
}

const MUTEX: windows::core::PCWSTR = w!("Local\\Istmora.Isla");

/// Ejecuta la isla hasta que se cierre. Necesita un hilo para ella sola.
/// `alone`: no empezar si ya hay otra.
pub fn run(host: fn(Ask), alone: bool) -> std::result::Result<(), String> {
    let _ = HOST.set(host);
    run_here(alone).map_err(|e| e.to_string())
}

/// What windows with glass need on their thread. Keep it while they are there.
pub fn ui_thread() -> Result<DispatcherQueueController> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        // Drag-out of clipboard items needs OLE on the UI thread.
        windows::Win32::System::Ole::OleInitialize(None)?;
        // The compositor needs a DispatcherQueue on this (UI) thread.
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            apartmentType: DQTAT_COM_STA,
        })
    }
}

fn run_here(alone: bool) -> Result<()> {
    unsafe {
        let mutex = CreateMutexW(None, true, MUTEX)?;
        if alone && GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = windows::Win32::Foundation::CloseHandle(mutex);
            return Err(windows::core::Error::new(windows::core::HRESULT(-1), "La isla ya está abierta"));
        }
        // Before anything reads the files it brings.
        backup::finish();
        let (cfg, cfg_text, cfg_err) = app::load_startup_config();
        i18n::apply(&cfg.general.language);
        let queue = ui_thread()?;

        let hwnd = window::overlay::create()?;
        let (tx, rx) = events::EventSender::new(hwnd);
        if let Some(e) = cfg_err {
            log::debug(&e.to_string());
        }
        let app = app::App::new(cfg, cfg_text, tx, rx, mutex)?;
        window::overlay::attach(hwnd, Box::new(app));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(queue);
        Ok(())
    }
}
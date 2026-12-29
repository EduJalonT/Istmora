//! La isla dinámica (biblioteca `isla`), en su propio hilo de este proceso.
use crate::{apps::hwnd, MAIN_HWND, WM_OPEN_SETTINGS, WM_OWN_THEME};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);
static WANTED: AtomicBool = AtomicBool::new(false);

/// Lo que se elige en el menú de la isla y afecta a toda la app. Llega desde su hilo.
fn asked(a: isla::Ask) {
    let msg = match a {
        isla::Ask::Quit => WM_CLOSE,
        isla::Ask::DockSettings => WM_OPEN_SETTINGS,
        isla::Ask::OwnTheme => WM_OWN_THEME,
        isla::Ask::Restart => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).args(["--relevo", &std::process::id().to_string()]).spawn();
            }
            WM_CLOSE
        }
    };
    unsafe {
        let _ = PostMessageW(hwnd(MAIN_HWND.load(Ordering::Relaxed)), msg, WPARAM(0), LPARAM(0));
    }
}

/// Enciende o apaga la isla según los ajustes. No espera a que termine.
pub fn sync(on: bool) {
    WANTED.store(on, Ordering::SeqCst);
    // La estructura es la misma de Win32 en las dos versiones de `windows`.
    isla::set_appbar(|m, d| crate::tray::appbar(m, unsafe { &mut *(d as *mut windows::Win32::UI::Shell::APPBARDATA) }));
    let Ok(mut t) = THREAD.lock() else { return };
    let alive = t.as_ref().is_some_and(|t| !t.is_finished());
    if !on {
        if alive {
            isla::stop();
        }
        return;
    }
    if alive {
        return;
    }
    *t = std::thread::Builder::new()
        .name("isla".into())
        .spawn(|| {
            // Si se vuelve a encender mientras se cerraba, empieza otra vez.
            while WANTED.load(Ordering::SeqCst) {
                if let Err(e) = isla::run(asked, !cfg!(feature = "sim")) {
                    let _ = std::fs::write(crate::config::base_dir().join("isla-error.txt"), e);
                    break;
                }
            }
        })
        .ok();
}


pub fn toggle() {
    isla::toggle();
}

pub fn settings() {
    isla::open_settings();
}

/// Al salir: que guarde lo suyo, sin dejar la app colgada si no responde.
pub fn finish() {
    sync(false);
    let Some(t) = THREAD.lock().ok().and_then(|mut t| t.take()) else { return };
    let since = Instant::now();
    while !t.is_finished() && since.elapsed() < Duration::from_secs(3) {
        // Pudo pedirse el cierre antes de que creara su ventana.
        isla::stop();
        std::thread::sleep(Duration::from_millis(30));
    }
}
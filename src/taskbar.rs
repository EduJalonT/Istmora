//! Oculta la barra de tareas de Windows y garantiza que vuelva.
//!
//! El estado original se guarda en `istmora.state`. Un segundo proceso
//! (`--watchdog PID`) espera a que el dock termine, sea como sea, y restaura.
use crate::config::base_dir;
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn state_file() -> PathBuf {
    // De una versión con el nombre anterior que no llegó a cerrarse bien.
    let (old, new) = (base_dir().join("mue\u{6c}le.state"), base_dir().join("istmora.state"));
    if old.exists() && !new.exists() {
        let _ = std::fs::rename(old, new);
    }
    base_dir().join("istmora.state")
}

/// La barra de Explorer, no la ventana intermediaria de `tray`.
pub fn real_tray() -> Option<HWND> {
    let mut prev = HWND::default();
    unsafe {
        while let Ok(h) = FindWindowExW(HWND::default(), prev, w!("Shell_TrayWnd"), None) {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != std::process::id() {
                return Some(h);
            }
            prev = h;
        }
    }
    None
}

fn bars() -> Vec<HWND> {
    let mut v = vec![];
    unsafe {
        v.extend(real_tray());
        let mut prev = HWND::default();
        while let Ok(h) = FindWindowExW(HWND::default(), prev, w!("Shell_SecondaryTrayWnd"), None) {
            v.push(h);
            prev = h;
        }
    }
    v
}

fn abd() -> APPBARDATA {
    APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() }
}

fn get_state() -> u32 {
    crate::tray::appbar(ABM_GETSTATE, &mut abd()) as u32
}

fn set_state(s: u32) {
    let mut d = abd();
    d.hWnd = real_tray().unwrap_or_default();
    d.lParam = LPARAM(s as isize);
    crate::tray::appbar(ABM_SETSTATE, &mut d);
}

pub fn hide() {
    if !state_file().exists() && std::fs::write(state_file(), get_state().to_string()).is_err() {
        return; // sin copia del estado original no tocamos nada
    }
    // Autoocultar libera el área de trabajo que reservaba la barra.
    if get_state() & ABS_AUTOHIDE == 0 {
        set_state(ABS_AUTOHIDE);
    }
    keep_hidden();
}

/// Explorer la vuelve a mostrar a veces (menú Inicio, avisos).
pub fn keep_hidden() {
    for h in bars() {
        unsafe {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_HIDE);
            }
        }
    }
}

pub fn restore() {
    let Ok(s) = std::fs::read_to_string(state_file()) else { return };
    for h in bars() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    set_state(s.trim().parse().unwrap_or(0));
    let _ = std::fs::remove_file(state_file());
}

/// `--restore`: muestra la barra aunque no quede archivo de estado.
pub fn force_restore() {
    if state_file().exists() {
        restore();
    } else {
        for h in bars() {
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNA);
            }
        }
    }
}

pub fn spawn_watchdog() {
    use std::os::windows::process::CommandExt;
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args(["--watchdog", &std::process::id().to_string()])
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn();
    }
}

pub fn wait_exit(pid: u32, ms: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, ms);
            let _ = CloseHandle(h);
        }
    }
}

pub fn watchdog(pid: u32) {
    crate::vista::watch_keys();
    wait_exit(pid, INFINITE);
    unsafe {
        // Si ya hay otro dock en marcha, la barra es asunto suyo.
        if FindWindowW(crate::DOCK_CLASS, None).is_err() {
            restore();
        }
    }
}

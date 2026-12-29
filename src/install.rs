//! Instalar y desinstalar la app para el usuario actual, sin permisos de administrador.
//!
//! El mismo ejecutable se copia a `%LOCALAPPDATA%\Programs\Istmora`, se añade al menú Inicio y
//! se apunta en «Aplicaciones instaladas» de Windows, con su autor como editor.
use crate::config::base_dir;
use crate::{update, DOCK_CLASS};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PUBLISHER: &str = "Eduardo Jalón";
const SITE: &str = "https://github.com/EduJalonT/Istmora";
const EXE: &str = "istmora.exe";
/// En las pruebas, otro nombre: no toca la instalación real.
const NAME: &str = if cfg!(feature = "sim") { "Istmora prueba" } else { "Istmora" };
const NO_WINDOW: u32 = 0x0800_0000;

fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}

fn dir() -> Option<PathBuf> {
    known(&FOLDERID_LocalAppData).map(|d| d.join("Programs").join(NAME))
}

fn shortcut() -> Option<PathBuf> {
    known(&FOLDERID_Programs).map(|d| d.join(format!("{NAME}.lnk")))
}

fn key() -> HSTRING {
    HSTRING::from(format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{NAME}"))
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

/// Si este ejecutable es el instalado.
fn installed_here() -> bool {
    dir().is_some_and(|d| same(&d, &base_dir()))
}

fn ask(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        MessageBoxW(None, &HSTRING::from(text), w!("Istmora"), style | MB_SETFOREGROUND)
    }
}

/// Al abrir un ejecutable recién descargado: ofrece instalarlo. `true`: no hay que seguir aquí.
pub fn offer() -> bool {
    if cfg!(feature = "sim") || installed_here() || base_dir().join("istmora.json").exists() {
        return false;
    }
    let text = format!(
        "¿Instalar Istmora {} en este PC?\n\nCreado por {PUBLISHER}.\n\n\
         Sí: se instala para tu usuario, con acceso en el menú Inicio.\n\
         No: se abre desde esta carpeta, y guarda aquí sus ajustes.",
        update::VERSION
    );
    match ask(&text, MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => {
            install(false);
            true
        }
        IDNO => false,
        _ => true,
    }
}

pub fn install(quiet: bool) {
    if let Err(e) = put_in_place() {
        if !quiet {
            ask(&format!("No se pudo instalar Istmora:\n{e}"), MB_OK | MB_ICONERROR);
        }
        std::process::exit(1);
    }
}

fn put_in_place() -> std::io::Result<()> {
    let dir = dir().ok_or_else(|| std::io::Error::other("no se encuentra tu carpeta de programas"))?;
    let (me, exe) = (std::env::current_exe()?, dir.join(EXE));
    let mut old = 0;
    if !same(&me, &exe) {
        std::fs::create_dir_all(&dir)?;
        let new = dir.join("istmora-nueva.exe");
        std::fs::copy(&me, &new)?;
        old = close_running();
        if exe.exists() {
            // Con este nombre, la versión nueva lo retira al arrancar.
            let was = dir.join("istmora-anterior-instalar.exe");
            let _ = std::fs::remove_file(&was);
            std::fs::rename(&exe, &was)?;
            std::fs::rename(&new, &exe).inspect_err(|_| {
                let _ = std::fs::rename(&was, &exe);
            })?;
        } else {
            std::fs::rename(&new, &exe)?;
        }
        std::fs::write(dir.join("LICENCIAS.txt"), include_bytes!("../LICENCIAS.txt"))?;
    }
    register(&exe);
    link(&exe);
    if !same(&me, &exe) {
        Command::new(&exe).current_dir(&dir).args(["--relevo", &old.to_string()]).spawn()?;
    }
    Ok(())
}

/// Cierra la copia que esté en marcha y devuelve su proceso (0 si no había).
fn close_running() -> u32 {
    unsafe {
        let Ok(h) = FindWindowW(DOCK_CLASS, None) else { return 0 };
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        let since = Instant::now();
        while FindWindowW(DOCK_CLASS, None).is_ok() && since.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(50));
        }
        pid
    }
}

/// Al arrancar la copia instalada: su ficha en Windows lleva siempre la versión que hay.
pub fn keep_registered() {
    if !installed_here() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let new = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key(), w!("DisplayName"), RRF_RT_REG_SZ, None, None, None) }.is_err();
    register(&exe);
    // Solo la primera vez: si después se quita el acceso de Inicio, se respeta.
    if new {
        link(&exe);
    }
}

fn register(exe: &Path) {
    let text = |name: &str, v: String| unsafe {
        let v: Vec<u16> = v.encode_utf16().chain([0]).collect();
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key(), &HSTRING::from(name), REG_SZ.0, Some(v.as_ptr() as *const _), (v.len() * 2) as u32);
    };
    let number = |name: &str, v: u32| unsafe {
        let _ = RegSetKeyValueW(HKEY_CURRENT_USER, &key(), &HSTRING::from(name), REG_DWORD.0, Some(&v as *const u32 as *const _), 4);
    };
    text("DisplayName", NAME.into());
    text("DisplayVersion", update::VERSION.into());
    text("Publisher", PUBLISHER.into());
    text("DisplayIcon", format!("{},0", exe.display()));
    text("InstallLocation", exe.parent().map(|d| d.display().to_string()).unwrap_or_default());
    text("UninstallString", format!("\"{}\" --uninstall", exe.display()));
    text("QuietUninstallString", format!("\"{}\" --uninstall --quiet", exe.display()));
    text("URLInfoAbout", SITE.into());
    text("HelpLink", format!("{SITE}/issues"));
    number("EstimatedSize", std::fs::metadata(exe).map_or(0, |m| (m.len() / 1024) as u32));
    number("NoModify", 1);
    number("NoRepair", 1);
}

fn link(exe: &Path) {
    let Some(file) = shortcut() else { return };
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let _ = (|| -> Result<()> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(exe.as_os_str()))?;
            if let Some(d) = exe.parent() {
                l.SetWorkingDirectory(&HSTRING::from(d.as_os_str()))?;
            }
            l.SetDescription(w!("Dock e isla para Windows 11"))?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_os_str()), true)
        })();
        if started {
            CoUninitialize();
        }
    }
}

pub fn uninstall(quiet: bool) {
    if !installed_here() {
        if !quiet {
            ask("Esta copia de Istmora no está instalada. Para quitarla, ciérrala y borra su carpeta.", MB_OK | MB_ICONINFORMATION);
        }
        return;
    }
    let mut data = false;
    if !quiet {
        if ask("¿Desinstalar Istmora?\n\nLa barra de tareas de Windows vuelve a su sitio.", MB_OKCANCEL | MB_ICONQUESTION) != IDOK {
            return;
        }
        data = ask("¿Borrar también tus ajustes, notas y tareas de Istmora?\n\nNo se pueden recuperar.", MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) == IDYES;
    }
    let pid = close_running();
    if pid != 0 {
        crate::taskbar::wait_exit(pid, 10_000);
        // El vigilante también tiene que soltar el ejecutable.
        std::thread::sleep(Duration::from_millis(800));
    }
    let dir = base_dir();
    crate::settings::forget_startup();
    if let Some(l) = shortcut() {
        let _ = std::fs::remove_file(l);
    }
    unsafe {
        let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &key());
    }
    clean(&dir, data);
    // Un programa no puede borrarse a sí mismo: lo hace otro en cuanto este termina.
    // La carpeta solo se va si queda vacía.
    let script = format!("/d /c ping -n 3 127.0.0.1 >nul & del /q \"{0}\\{EXE}\" & rmdir \"{0}\"", dir.display());
    let _ = Command::new("cmd.exe").raw_arg(script).current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn();
}

/// Quita solo lo que la app crea; los datos del usuario, únicamente si lo ha pedido.
fn clean(dir: &Path, data: bool) {
    for f in ["LICENCIAS.txt", "istmora.state", "istmora.json.tmp", "istmora-nueva.exe", "istmora-anterior-instalar.exe"] {
        let _ = std::fs::remove_file(dir.join(f));
    }
    if data {
        for f in ["istmora.json", "istmora.json.bak"] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        for d in ["pins", "iconos", "isla"] {
            let _ = std::fs::remove_dir_all(dir.join(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_datos_solo_se_borran_si_se_pide() {
        let d = std::env::temp_dir().join(format!("istmora-quitar-{}", std::process::id()));
        std::fs::create_dir_all(d.join("isla")).unwrap();
        for f in ["istmora.json", "LICENCIAS.txt", "ajeno.txt", "isla/notas.json"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        clean(&d, false);
        assert!(!d.join("LICENCIAS.txt").exists() && d.join("istmora.json").exists() && d.join("isla/notas.json").exists());
        clean(&d, true);
        assert!(!d.join("istmora.json").exists() && !d.join("isla").exists());
        assert!(d.join("ajeno.txt").exists(), "lo que no es de la app no se toca");
        std::fs::remove_dir_all(d).unwrap();
    }
}

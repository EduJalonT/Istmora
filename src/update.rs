//! Actualizador: mira la última release de GitHub y, si se le pide, la instala.
//!
//! Nunca instala por su cuenta. Lo descargado se comprueba (origen, tamaño, SHA-256 y que
//! arranque) antes de cambiar el ejecutable, y el anterior se guarda hasta que el nuevo funciona.
use crate::apps::hwnd;
use crate::config::base_dir;
use crate::{MAIN_HWND, WM_UPDATE};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/EduJalonT/Istmora/releases/latest";
/// De dónde puede venir el ejecutable.
const FILES: &str = "https://github.com/EduJalonT/Istmora/releases/download/";
const ASSET: &str = "istmora.exe";
const MAX_EXE: u32 = 40 * 1024 * 1024;
const NEW: &str = "istmora-nueva.exe";
const OLD: &str = "istmora-anterior";
const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: String,
    size: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Idle,
    Checking,
    /// Ya es la última.
    Current,
    Ready(Release),
    Installing,
    Failed(&'static str),
}

static STATE: Mutex<State> = Mutex::new(State::Idle);
static AUTO: AtomicBool = AtomicBool::new(false);

pub fn state() -> State {
    STATE.lock().map(|s| s.clone()).unwrap_or(State::Idle)
}

/// La versión nueva que se puede instalar, si hay.
pub fn ready() -> Option<String> {
    match state() {
        State::Ready(r) => Some(r.version),
        _ => None,
    }
}

fn set(s: State) {
    if let Ok(mut g) = STATE.lock() {
        *g = s;
    }
    post(WM_UPDATE);
}

fn post(m: u32) {
    unsafe {
        let _ = PostMessageW(hwnd(MAIN_HWND.load(Ordering::Relaxed)), m, WPARAM(0), LPARAM(0));
    }
}

/// Si se busca de vez en cuando sin pedirlo.
pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
}

/// (dirección de la consulta, comienzo obligatorio de la descarga). En las pruebas, un servidor local.
fn source() -> Option<(String, String)> {
    if cfg!(feature = "sim") {
        let s = std::fs::read_to_string(base_dir().join("novedades.txt")).ok()?;
        return Some((format!("{}latest", s.trim()), s.trim().to_string()));
    }
    Some((API.into(), FILES.into()))
}

fn numbers(v: &str) -> Option<[u32; 3]> {
    let mut p = v.trim().trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let out = [p.next()??, p.next()??, p.next()??];
    p.next().is_none().then_some(out)
}

fn newer(v: &str, than: &str) -> bool {
    matches!((numbers(v), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// La release descrita por la respuesta de GitHub, si trae un ejecutable del que fiarse.
fn parse(body: &[u8], files: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    if v["draft"] == true || v["prerelease"] == true {
        return None;
    }
    let version = v["tag_name"].as_str()?.trim_start_matches('v').to_string();
    numbers(&version)?;
    let a = v["assets"].as_array()?.iter().find(|a| a["name"] == ASSET)?;
    let url = a["browser_download_url"].as_str().filter(|u| u.starts_with(files))?.to_string();
    let sha256 = a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase();
    let size = a["size"].as_u64().filter(|n| (1..=MAX_EXE as u64).contains(n))? as u32;
    (sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit())).then_some(Release { version, url, sha256, size })
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) }.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Busca una versión nueva. `asked`: lo pidió el usuario, y los fallos se cuentan.
pub fn check(asked: bool) {
    if matches!(state(), State::Checking | State::Installing) {
        return;
    }
    let before = state();
    if asked {
        set(State::Checking);
    }
    std::thread::spawn(move || {
        let found = source().and_then(|(api, files)| isla::fetch(&api, 1024 * 1024).and_then(|b| parse(&b, &files)));
        let next = match found {
            Some(r) if newer(&r.version, VERSION) => State::Ready(r),
            Some(_) => State::Current,
            None if asked => State::Failed("No se pudo comprobar. Revisa la conexión."),
            None => before.clone(),
        };
        // Si entretanto se empezó a instalar, eso manda.
        if state() != State::Installing && next != state() {
            set(next);
        }
    });
}

/// Descarga e instala la versión encontrada, y reinicia la app.
pub fn install() {
    let State::Ready(r) = state() else { return };
    set(State::Installing);
    std::thread::spawn(move || match download(&r).and_then(|()| swap(&base_dir())) {
        Ok(()) => {
            if let Ok(exe) = std::env::current_exe() {
                let _ = Command::new(exe).args(["--relevo", &std::process::id().to_string()]).spawn();
            }
            post(WM_CLOSE);
        }
        Err(e) => {
            let _ = std::fs::remove_file(base_dir().join(NEW));
            set(State::Failed(e));
        }
    });
}

fn download(r: &Release) -> Result<(), &'static str> {
    let data = isla::fetch(&r.url, MAX_EXE).ok_or("No se pudo descargar. Revisa la conexión.")?;
    if data.len() != r.size as usize || sha256(&data).as_deref() != Some(&r.sha256) {
        return Err("La descarga no es correcta. No se ha instalado.");
    }
    let file = base_dir().join(NEW);
    std::fs::write(&file, &data).map_err(|_| "No se puede escribir en la carpeta de la app.")?;
    if says_version(&file).as_deref() != Some(&r.version) {
        return Err("La versión nueva no arranca en este PC.");
    }
    Ok(())
}

/// Lo que responde ese ejecutable a `--version`, si responde pronto.
fn says_version(exe: &Path) -> Option<String> {
    let mut p = Command::new(exe).arg("--version").stdout(Stdio::piped()).creation_flags(0x0800_0000).spawn().ok()?;
    let since = Instant::now();
    while p.try_wait().ok()?.is_none() {
        if since.elapsed() > Duration::from_secs(15) {
            let _ = p.kill();
            return None;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = p.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Pone el ejecutable nuevo en el sitio del actual. Windows deja cambiar de nombre uno en marcha.
fn swap(dir: &Path) -> Result<(), &'static str> {
    const FAIL: &str = "No se pudo cambiar el ejecutable. Sigue la versión actual.";
    let exe = std::env::current_exe().map_err(|_| FAIL)?;
    replace(&exe, &dir.join(NEW), &dir.join(format!("{OLD}-{VERSION}.exe"))).map_err(|_| FAIL)
}

fn replace(exe: &Path, new: &Path, old: &Path) -> std::io::Result<()> {
    std::fs::rename(exe, old)?;
    std::fs::rename(new, exe).inspect_err(|_| {
        let _ = std::fs::rename(old, exe);
    })
}

/// Al arrancar: retira la versión anterior cuando esta ya funciona, y busca de vez en cuando.
pub fn start() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(if cfg!(feature = "sim") { 3 } else { 20 }));
        tidy(&base_dir());
        loop {
            if AUTO.load(Ordering::Relaxed) {
                check(false);
            }
            std::thread::sleep(EVERY);
        }
    });
}

fn tidy(dir: &Path) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let n = f.file_name().to_string_lossy().to_lowercase();
        if n == NEW || (n.starts_with(OLD) && n.ends_with(".exe")) {
            let _ = std::fs::remove_file(f.path());
        }
    }
    // Los avisos de licencia acompañan siempre al ejecutable, también al actualizar.
    let all = include_bytes!("../LICENCIAS.txt");
    let file = dir.join("LICENCIAS.txt");
    if std::fs::read(&file).ok().as_deref() != Some(all) {
        let _ = std::fs::write(file, all);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(tag: &str, url: &str, digest: &str) -> Vec<u8> {
        format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[{{"name":"otro.zip"}},{{"name":"istmora.exe","size":5,"digest":"{digest}","browser_download_url":"{url}"}}]}}"#).into_bytes()
    }

    #[test]
    fn solo_es_nueva_una_version_mayor() {
        assert!(newer("0.10.0", "0.9.9") && newer("v1.0.0", "0.6.0"));
        assert!(!newer("0.6.0", "0.6.0") && !newer("0.5.9", "0.6.0"));
        assert!(!newer("1.0", "0.6.0") && !newer("1.0.0-beta", "0.6.0") && !newer("", "0.6.0"));
    }

    #[test]
    fn solo_se_fia_de_sus_propias_descargas() {
        let good = format!("{FILES}v0.7.0/istmora.exe");
        let sum = format!("sha256:{}", "a".repeat(64));
        assert_eq!(parse(&answer("v0.7.0", &good, &sum), FILES).unwrap().version, "0.7.0");
        assert_eq!(parse(&answer("v0.7.0", "https://example.com/istmora.exe", &sum), FILES), None);
        assert_eq!(parse(&answer("v0.7.0", &good, "sha256:zz"), FILES), None);
        assert_eq!(parse(&answer("raro", &good, &sum), FILES), None);
        assert_eq!(parse(b"no es json", FILES), None);
        let beta = String::from_utf8(answer("v0.7.0", &good, &sum)).unwrap().replace("\"prerelease\":false", "\"prerelease\":true");
        assert_eq!(parse(beta.as_bytes(), FILES), None);
    }

    #[test]
    fn la_huella_es_sha256() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn si_falla_el_cambio_vuelve_el_de_antes() {
        let d = std::env::temp_dir().join(format!("istmora-prueba-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (exe, new, old) = (d.join("a.exe"), d.join("n.exe"), d.join("o.exe"));
        std::fs::write(&exe, "vieja").unwrap();
        assert!(replace(&exe, &new, &old).is_err());
        assert_eq!(std::fs::read_to_string(&exe).unwrap(), "vieja");
        std::fs::write(&new, "nueva").unwrap();
        replace(&exe, &new, &old).unwrap();
        assert_eq!((std::fs::read_to_string(&exe).unwrap(), std::fs::read_to_string(&old).unwrap()), ("nueva".into(), "vieja".into()));
        let _ = std::fs::remove_dir_all(d);
    }
}

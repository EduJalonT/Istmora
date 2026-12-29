//! Bandeja del sistema.
//!
//! Windows 11 no permite consultar los iconos de la bandeja. Las apps los registran
//! enviando WM_COPYDATA a la primera ventana de clase `Shell_TrayWnd`, así que ponemos
//! una propia por delante: anota cada icono y reenvía todo, intacto, a la barra real.
//! Al cerrar el dock, la barra de Windows conserva todos los iconos.
use crate::taskbar::real_tray;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{SHAppBarMessage, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Distingue nuestro aviso TaskbarCreated del que envía Explorer al reiniciarse.
pub const OWN_BROADCAST: usize = 0x4D55;

const SIGNATURE: u32 = 0x3475_3423;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub hwnd: isize,
    pub uid: u32,
    guid: Option<[u8; 16]>,
    callback: u32,
    version: u32,
    pub tip: String,
    /// Copia propia del HICON (0 = ninguno).
    pub icon: isize,
    pub hidden: bool,
}

/// Mensaje de Shell_NotifyIcon ya decodificado (estructura de 32 bits en cualquier plataforma).
#[derive(Debug, PartialEq)]
struct Notify {
    op: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback: u32,
    icon: isize,
    tip: String,
    state: u32,
    mask: u32,
    version: u32,
    guid: Option<[u8; 16]>,
}

fn parse(b: &[u8]) -> Option<Notify> {
    // Los campos que falten (versiones antiguas de la estructura) se leen como cero.
    let u = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).unwrap_or(0);
    if b.len() < 32 || u(0) != SIGNATURE {
        return None;
    }
    let flags = u(20);
    let tip: Vec<u16> = b
        .get(32..288.min(b.len()))?
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|c| *c != 0)
        .collect();
    let guid = (flags & NIF_GUID != 0).then(|| b.get(944..960).and_then(|s| s.try_into().ok())).flatten();
    Some(Notify {
        op: u(4),
        hwnd: u(12) as i32 as isize,
        uid: u(16),
        flags,
        callback: u(24),
        icon: u(28) as i32 as isize,
        tip: String::from_utf16_lossy(&tip),
        state: u(288),
        mask: u(292),
        version: u(808),
        guid,
    })
}

static ICONS: Mutex<Vec<Entry>> = Mutex::new(vec![]);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
/// Ventanas que hablaron de un icono que no tenemos: (ventana, desde cuándo, avisos enviados).
static MISSED: Mutex<Vec<(isize, Instant, u32)>> = Mutex::new(vec![]);
static FAKE: AtomicIsize = AtomicIsize::new(0);

fn drop_icon(h: isize) {
    if h != 0 {
        unsafe {
            let _ = DestroyIcon(HICON(h as *mut _));
        }
    }
}

/// Aplica el mensaje a la lista. `copy` duplica el icono de la otra app.
fn apply(list: &mut Vec<Entry>, n: &Notify, copy: impl Fn(isize) -> isize) {
    let at = list.iter().position(|e| match (&n.guid, &e.guid) {
        (Some(a), Some(b)) => a == b,
        _ => e.hwnd == n.hwnd && e.uid == n.uid,
    });
    if n.op == NIM_DELETE {
        if let Some(i) = at {
            drop_icon(list.remove(i).icon);
        }
        return;
    }
    if !matches!(n.op, NIM_ADD | NIM_MODIFY | NIM_SETVERSION) {
        return;
    }
    let i = match at {
        Some(i) => i,
        None if n.op == NIM_SETVERSION => return,
        None => {
            list.push(Entry { hwnd: n.hwnd, uid: n.uid, guid: n.guid, ..Default::default() });
            list.len() - 1
        }
    };
    let e = &mut list[i];
    if n.op == NIM_SETVERSION {
        e.version = n.version;
        return;
    }
    if n.op == NIM_ADD {
        e.version = 0;
    }
    if n.hwnd != 0 {
        e.hwnd = n.hwnd;
        e.uid = n.uid;
    }
    if n.flags & NIF_MESSAGE != 0 {
        e.callback = n.callback;
    }
    if n.flags & NIF_TIP != 0 {
        e.tip = n.tip.clone();
    }
    if n.flags & NIF_ICON != 0 {
        drop_icon(e.icon);
        e.icon = copy(n.icon);
    }
    if n.flags & NIF_STATE != 0 && n.mask & 1 != 0 {
        e.hidden = n.state & 1 != 0;
    }
}

/// Iconos vivos y visibles.
pub fn list() -> Vec<Entry> {
    let mut l = ICONS.lock().unwrap();
    l.retain(|e| {
        let alive = unsafe { IsWindow(HWND(e.hwnd as *mut _)).as_bool() };
        if !alive {
            drop_icon(e.icon);
        }
        alive
    });
    // Con la copia hecha aquí, el icono no puede destruirse mientras se usa el menú.
    l.iter()
        .filter(|e| !e.hidden && e.callback != 0)
        .map(|e| Entry { icon: copy_icon(e.icon), ..e.clone() })
        .collect()
}

/// Un icono que Windows deja a la vista, junto al reloj, y no en el desplegable.
struct Shown {
    exe: String,
    uid: Option<u32>,
    guid: Option<GUID>,
}

/// Lo que se ha elegido en Configuración → Barra de tareas → Otros iconos de la bandeja.
fn shown() -> Vec<Shown> {
    const KEY: &str = r"Control Panel\NotifyIconSettings";
    let mut out = vec![];
    unsafe {
        let mut root = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(KEY), 0, KEY_READ, &mut root).is_err() {
            return out;
        }
        for i in 0.. {
            let mut b = [0u16; 256];
            let mut n = b.len() as u32;
            if RegEnumKeyExW(root, i, PWSTR(b.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None).is_err() {
                break;
            }
            let sub = HSTRING::from_wide(&b[..n as usize]).unwrap_or_default();
            let number = |name: PCWSTR| {
                let (mut v, mut n) = (0u32, 4u32);
                RegGetValueW(root, &sub, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)).is_ok().then_some(v)
            };
            let text = |name: PCWSTR| {
                let mut b = [0u16; 1024];
                let mut n = std::mem::size_of_val(&b) as u32;
                RegGetValueW(root, &sub, name, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut n))
                    .is_ok()
                    .then(|| String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
                    .unwrap_or_default()
            };
            if number(w!("IsPromoted")) != Some(1) {
                continue;
            }
            let guid = text(w!("IconGuid"));
            let guid = guid.trim_matches(['{', '}']);
            out.push(Shown {
                exe: file_name(&text(w!("ExecutablePath"))),
                uid: number(w!("UID")),
                guid: (guid.len() == 36).then(|| GUID::from(guid)),
            });
        }
        let _ = RegCloseKey(root);
    }
    out
}

/// Solo el nombre: la carpeta cambia con cada versión de algunas apps, y Windows la guarda abreviada.
fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or("").to_lowercase()
}

fn is_shown(l: &[Shown], guid: Option<GUID>, uid: u32, exe: &str) -> bool {
    l.iter().any(|s| match (guid, s.guid) {
        (Some(a), Some(b)) => a == b,
        (None, None) => s.uid == Some(uid) && !exe.is_empty() && s.exe == exe,
        _ => false,
    })
}

/// Para cada icono, si Windows lo deja a la vista.
pub fn which_shown(l: &[Entry]) -> Vec<bool> {
    let s = shown();
    l.iter()
        .map(|e| {
            let g = e.guid.map(|b| GUID::from_values(
                u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                u16::from_le_bytes([b[4], b[5]]),
                u16::from_le_bytes([b[6], b[7]]),
                [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
            ));
            is_shown(&s, g, e.uid, &file_name(&crate::apps::exe_of_window(e.hwnd)))
        })
        .collect()
}

pub fn free(l: &[Entry]) {
    l.iter().for_each(|e| drop_icon(e.icon));
}

fn copy_icon(h: isize) -> isize {
    if h == 0 {
        return 0;
    }
    unsafe { CopyIcon(HICON(h as *mut _)).map(|i| i.0 as isize).unwrap_or(0) }
}

/// Lo mismo que recibe la app cuando se hace clic derecho en su icono nativo.
pub fn right_click(e: &Entry) {
    unsafe {
        let h = HWND(e.hwnd as *mut _);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Sin esto su menú no podría pasar al frente ni cerrarse al pulsar fuera.
        let _ = AllowSetForegroundWindow(pid);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        for ev in [WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU] {
            if ev == WM_CONTEXTMENU && e.version < 3 {
                break;
            }
            let (w, l) = if e.version >= 4 {
                (((p.y as u16 as usize) << 16) | p.x as u16 as usize, ((e.uid as isize) << 16) | ev as isize)
            } else {
                (e.uid as usize, ev as isize)
            };
            let _ = SendNotifyMessageW(h, e.callback, WPARAM(w), LPARAM(l));
        }
    }
}

// ------------------------------------------------ ventana intermediaria

unsafe fn forward(m: u32, w: WPARAM, l: LPARAM) -> isize {
    let Some(real) = real_tray() else { return 1 };
    let mut r = 0usize;
    SendMessageTimeoutW(real, m, w, l, SMTO_ABORTIFHUNG, 3000, Some(&mut r));
    r as isize
}

/// Solo en la variante de pruebas.
fn log(s: &str) {
    use std::io::Write;
    let f = crate::config::base_dir().join("tray.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
        let _ = writeln!(f, "{:?} {s}", START.get_or_init(Instant::now).elapsed());
    }
}

static ASIDE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// `SHAppBarMessage` con la barra real en primer lugar. Windows prepara los datos para
/// el proceso de la primera `Shell_TrayWnd`: con la nuestra delante no reserva espacio.
pub fn appbar(msg: u32, d: &mut APPBARDATA) -> usize {
    ASIDE.fetch_add(1, Ordering::SeqCst);
    unsafe {
        let me = HWND(FAKE.load(Ordering::Relaxed) as *mut _);
        if !me.is_invalid() {
            let _ = SetWindowPos(me, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let r = SHAppBarMessage(msg, d);
        if ASIDE.fetch_sub(1, Ordering::SeqCst) == 1 {
            keep_front();
        }
        r
    }
}

unsafe fn keep_front() {
    if ASIDE.load(Ordering::SeqCst) > 0 {
        return;
    }
    let me = HWND(FAKE.load(Ordering::Relaxed) as *mut _);
    if !me.is_invalid() && FindWindowW(w!("Shell_TrayWnd"), None).ok() != Some(me) {
        if cfg!(feature = "sim") {
            log("recuperado el primer puesto");
        }
        front(me);
    }
}

/// Un alta puede colarse directa a la barra real si Explorer se adelanta un instante.
/// Se nota porque la app da de baja, modifica o versiona un icono que aquí no está completo.
/// Devuelve `true` mientras aún merezca la pena insistir.
fn note_missed(l: &[Entry], hwnd: isize) -> bool {
    let mut m = MISSED.lock().unwrap();
    if l.iter().any(|e| e.hwnd == hwnd && e.callback != 0) {
        m.retain(|x| x.0 != hwnd);
        return false;
    }
    match m.iter().find(|x| x.0 == hwnd) {
        Some(x) => x.2 < 3,
        None => {
            m.push((hwnd, Instant::now(), 0));
            true
        }
    }
}

/// Repite el aviso, solo a esas ventanas y como mucho tres veces.
unsafe fn retry_missed() {
    let m = RegisterWindowMessageW(w!("TaskbarCreated"));
    for x in MISSED.lock().unwrap().iter_mut() {
        if x.2 < 3 && x.1.elapsed() > Duration::from_millis(500) {
            x.1 = Instant::now();
            x.2 += 1;
            let _ = SendNotifyMessageW(HWND(x.0 as *mut _), m, WPARAM(OWN_BROADCAST), LPARAM(0));
        }
    }
    MISSED.lock().unwrap().retain(|x| IsWindow(HWND(x.0 as *mut _)).as_bool());
}

unsafe fn copydata(w: WPARAM, l: LPARAM) -> isize {
    let c = &*(l.0 as *const COPYDATASTRUCT);
    let note = (c.dwData == 1 && !c.lpData.is_null())
        .then(|| parse(std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize)))
        .flatten();
    let t0 = Instant::now();
    if note.is_none() && cfg!(feature = "sim") {
        log(&format!("otro dwData={} cb={}", c.dwData, c.cbData));
    }
    let mut res = forward(WM_COPYDATA, w, l);
    // Explorer se adelanta al procesar algunos avisos y nos perderíamos el siguiente.
    keep_front();
    if let Some(n) = note {
        if n.op == NIM_ADD && res == 0 {
            // La barra real ya lo tenía (alta repetida por nuestro aviso): se actualiza.
            let mut b = std::slice::from_raw_parts(c.lpData as *const u8, c.cbData as usize).to_vec();
            b[4..8].copy_from_slice(&NIM_MODIFY.to_le_bytes());
            let c2 = COPYDATASTRUCT { dwData: 1, cbData: c.cbData, lpData: b.as_mut_ptr() as *mut _ };
            res = forward(WM_COPYDATA, w, LPARAM(&c2 as *const _ as isize));
        }
        if cfg!(feature = "sim") {
            log(&format!("{} ms\tres={res}\t{}\t{n:?}", t0.elapsed().as_millis(), crate::apps::name_of_window(n.hwnd)));
        }
        if res != 0 || n.op == NIM_DELETE {
            let mut l = ICONS.lock().unwrap();
            apply(&mut l, &n, copy_icon);
            // Respondiendo que no existe, la app lo registra entero y sabremos cómo avisarla.
            if note_missed(&l, n.hwnd) && n.op == NIM_MODIFY {
                res = 0;
            }
        }
    }
    res
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_COPYDATA if l.0 != 0 => LRESULT(copydata(w, l)),
        WM_CLOSE => LRESULT(0),
        // Otros programas controlan la barra con estos mensajes ("mostrar escritorio"...).
        _ if m == WM_COMMAND || (WM_USER..0xC000).contains(&m) => LRESULT(forward(m, w, l)),
        _ => DefWindowProcW(h, m, w, l),
    }
}

/// Mantiene la ventana en su sitio. Vive en su propio hilo para no bloquear a otras apps.
pub fn start() {
    std::thread::spawn(|| unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: crate::instance(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        });
        SetTimer(None, 0, 30, None);
        guard();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER && msg.hwnd.is_invalid() {
                guard();
            }
            DispatchMessageW(&msg);
        }
    });
}

unsafe fn guard() {
    let me = HWND(FAKE.load(Ordering::Relaxed) as *mut _);
    if real_tray().is_none() {
        // Explorer se está reiniciando: si viera una barra ya creada, no montaría el escritorio.
        if !me.is_invalid() {
            FAKE.store(0, Ordering::Relaxed);
            let _ = DestroyWindow(me);
        }
        return;
    }
    if me.is_invalid() {
        let Ok(h) = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("Shell_TrayWnd"),
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            crate::instance(),
            None,
        ) else {
            return;
        };
        let _ = ChangeWindowMessageFilterEx(h, WM_COPYDATA, MSGFLT_ALLOW, None);
        FAKE.store(h.0 as isize, Ordering::Relaxed);
        front(h);
        // Pide a todas las apps que vuelvan a registrar su icono.
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(OWN_BROADCAST), LPARAM(0));
    } else {
        keep_front();
        retry_missed();
    }
}

unsafe fn front(h: HWND) {
    let _ = SetWindowPos(h, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(op: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 968];
        let mut put = |o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put(0, SIGNATURE);
        put(4, op);
        put(12, 0x1234);
        put(16, 7);
        put(20, flags);
        put(24, 0x8001);
        put(28, 99);
        put(288, 1);
        put(292, 1);
        put(808, 4);
        for (i, c) in tip.encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&c.to_le_bytes());
        }
        b
    }

    #[test]
    fn ciclo_de_vida_de_un_icono() {
        let mut l = vec![];
        let mut go = |op, flags, tip| apply(&mut l, &parse(&raw(op, flags, tip)).unwrap(), |_| 0);
        go(NIM_ADD, 7, "Música ñ");
        go(NIM_SETVERSION, 0, "");
        go(NIM_MODIFY, NIF_TIP, "Pausa");
        assert_eq!((l.len(), l[0].uid, l[0].callback, l[0].version, l[0].tip.as_str()), (1, 7, 0x8001, 4, "Pausa"));
        assert!(!l[0].hidden);
        apply(&mut l, &parse(&raw(NIM_MODIFY, NIF_STATE, "")).unwrap(), |_| 0);
        assert!(l[0].hidden);
        apply(&mut l, &parse(&raw(NIM_DELETE, 0, "")).unwrap(), |_| 0);
        assert!(l.is_empty());
    }

    #[test]
    fn distingue_visibles_de_ocultos() {
        let g = |n| GUID::from_u128(n);
        let l = [
            Shown { exe: file_name(r"{6D809377}\OneDrive\OneDrive.exe"), uid: Some(501), guid: None },
            Shown { exe: "dropbox.exe".into(), uid: None, guid: Some(g(7)) },
        ];
        assert!(is_shown(&l, None, 501, "onedrive.exe"));
        assert!(is_shown(&l, Some(g(7)), 0, ""));
        assert!(!is_shown(&l, None, 502, "onedrive.exe"), "otro icono de la misma app");
        assert!(!is_shown(&l, None, 501, "zoom.exe") && !is_shown(&l, Some(g(8)), 501, "dropbox.exe"));
    }

    #[test]
    fn rechaza_datos_ajenos() {
        assert_eq!(parse(&[0; 968]), None);
        assert_eq!(parse(&[1, 2, 3]), None);
    }
}

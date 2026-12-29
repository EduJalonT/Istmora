//! Ventanas abiertas, identidad de las apps y lanzamiento.
use crate::config::{base_dir, Pin, PinKind};
use std::collections::HashMap;
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const AUM: GUID = GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3);
const FILE_DESC: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x0CEF7D53_FA64_11D1_A203_0000F81FEDEE), pid: 3 };

pub fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

#[derive(Clone, Debug)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub exe_raw: String,
    pub exe: String,
    pub aumid: String,
    pub pid: u32,
    pub minimized: bool,
}

#[derive(Clone)]
struct Info {
    exe_raw: String,
    aumid: String,
    pid: u32,
    reads: u32,
}

#[derive(Default)]
pub struct Scanner {
    cache: HashMap<isize, Info>,
    names: HashMap<String, String>,
}

/// PWA o app empaquetada: el ejecutable no basta para identificarla.
pub fn special(aumid: &str) -> bool {
    aumid.contains('!') || aumid.contains("_crx_")
}

/// Minúsculas y sin la carpeta de versión de Squirrel (`\app-1.2.3\`).
pub fn norm_exe(p: &str) -> String {
    let l = p.to_lowercase();
    l.split('\\')
        .filter(|s| !(s.starts_with("app-") && s[4..].starts_with(|c: char| c.is_ascii_digit())))
        .collect::<Vec<_>>()
        .join("\\")
}

unsafe fn prop(ps: &IPropertyStore, pid: u32) -> String {
    ps.GetValue(&PROPERTYKEY { fmtid: AUM, pid }).map(|v| v.to_string()).unwrap_or_default()
}

unsafe fn class_of(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = GetClassNameW(h, &mut b);
    String::from_utf16_lossy(&b[..n as usize])
}

unsafe fn process_info(pid: u32) -> (String, String) {
    let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
        return Default::default();
    };
    let mut b = [0u16; 1024];
    let mut n = b.len() as u32;
    let exe = match QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n) {
        Ok(_) => String::from_utf16_lossy(&b[..n as usize]),
        Err(_) => String::new(),
    };
    let mut n = b.len() as u32;
    let aumid = if GetApplicationUserModelId(p, &mut n, PWSTR(b.as_mut_ptr())).is_ok() && n > 0 {
        String::from_utf16_lossy(&b[..n as usize - 1])
    } else {
        String::new()
    };
    let _ = CloseHandle(p);
    (exe, aumid)
}

unsafe fn window_info(h: HWND) -> Info {
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    if class_of(h) == "ApplicationFrameWindow" {
        if let Ok(c) = FindWindowExW(h, HWND::default(), w!("Windows.UI.Core.CoreWindow"), None) {
            GetWindowThreadProcessId(c, Some(&mut pid));
        }
    }
    let (exe_raw, mut aumid) = process_info(pid);
    if let Ok(ps) = SHGetPropertyStoreForWindow::<_, IPropertyStore>(h) {
        let own = prop(&ps, 5);
        if !own.is_empty() {
            aumid = own;
        }
    }
    Info { exe_raw, aumid, pid, reads: 0 }
}

unsafe extern "system" fn collect(h: HWND, l: LPARAM) -> BOOL {
    (*(l.0 as *mut Vec<HWND>)).push(h);
    TRUE
}

/// Ventanas de apps que están en otro escritorio (el shell las oculta sin cerrarlas).
pub fn windows_elsewhere() -> Vec<isize> {
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
        // Las de la Tienda suspendidas también figuran ocultas, aunque no se usen.
        all.retain(|h| {
            is_task(*h) && cloaked(*h) == DWM_CLOAKED_SHELL && !IsIconic(*h).as_bool() && GetWindowTextLengthW(*h) > 0 && class_of(*h) != "ApplicationFrameWindow"
        });
    }
    all.into_iter().map(|h| h.0 as isize).collect()
}

/// Lo que ocupa en pantalla una ventana, sin su sombra. Nada si está minimizada u oculta.
pub fn visible_rect(h: isize) -> Option<RECT> {
    let (h, mut q) = (hwnd(h), RECT::default());
    unsafe {
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() || cloaked(h) != 0 {
            return None;
        }
        DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).ok()?;
    }
    Some(q)
}

unsafe fn cloaked(h: HWND) -> u32 {
    let mut c = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut c as *mut _ as *mut _, 4);
    c
}

unsafe fn is_app_window(h: HWND) -> bool {
    is_task(h) && cloaked(h) == 0
}

unsafe fn is_task(h: HWND) -> bool {
    if !IsWindowVisible(h).as_bool() {
        return false;
    }
    let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 {
        return false;
    }
    let app = ex & WS_EX_APPWINDOW.0 != 0;
    if !app && (ex & WS_EX_NOACTIVATE.0 != 0 || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
        return false;
    }
    !matches!(class_of(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
}

/// Solo en las pruebas: `demo.txt` con una carpeta y un fondo. Se ven únicamente las ventanas
/// de los programas de esa carpeta, para hacer capturas sin nada personal.
pub fn demo() -> Option<(String, String)> {
    if !cfg!(feature = "sim") {
        return None;
    }
    let s = std::fs::read_to_string(crate::config::base_dir().join("demo.txt")).ok()?;
    let mut l = s.lines();
    Some((l.next()?.to_lowercase(), l.next()?.to_string()))
}

impl Scanner {
    pub fn scan(&mut self) -> Vec<Win> {
        let mut v = self.scan_all();
        if let Some((dir, _)) = demo() {
            v.retain(|w| w.exe_raw.to_lowercase().starts_with(&dir));
        }
        v
    }

    fn scan_all(&mut self) -> Vec<Win> {
        let mut all: Vec<HWND> = vec![];
        let me = std::process::id();
        unsafe {
            let _ = EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize));
            let mut out = vec![];
            for h in all {
                if !is_app_window(h) {
                    continue;
                }
                let mut b = [0u16; 512];
                let n = GetWindowTextW(h, &mut b);
                if n <= 0 {
                    continue;
                }
                let k = h.0 as isize;
                let e = self.cache.entry(k).or_insert_with(|| window_info(h));
                // La identidad puede fijarse poco después de crear la ventana.
                if e.reads < 6 {
                    let reads = e.reads + 1;
                    *e = window_info(h);
                    e.reads = reads;
                }
                if e.pid == me || e.exe_raw.is_empty() {
                    continue;
                }
                out.push(Win {
                    hwnd: k,
                    title: String::from_utf16_lossy(&b[..n as usize]),
                    exe: norm_exe(&e.exe_raw),
                    exe_raw: e.exe_raw.clone(),
                    aumid: e.aumid.clone(),
                    pid: e.pid,
                    minimized: IsIconic(h).as_bool(),
                });
            }
            self.cache.retain(|k, _| IsWindow(hwnd(*k)).as_bool());
            out
        }
    }

    /// Construye un `Pin` a partir de una ventana de una app no anclada.
    pub fn pin_for(&mut self, w: &Win) -> Pin {
        let mut p = Pin { exe: w.exe.clone(), target: w.exe_raw.clone(), ..Default::default() };
        if w.aumid.contains('!') {
            p.aumid = w.aumid.clone();
            p.target = format!("shell:AppsFolder\\{}", w.aumid);
            p.name = self.name_of(&p.target, false);
        } else if special(&w.aumid) {
            p.aumid = w.aumid.clone();
            unsafe {
                if let Ok(ps) = SHGetPropertyStoreForWindow::<_, IPropertyStore>(hwnd(w.hwnd)) {
                    if let Some((exe, args)) = split_cmd(&prop(&ps, 2)) {
                        p.target = exe;
                        p.args = args;
                    }
                    p.name = prop(&ps, 4);
                    let ico = prop(&ps, 3);
                    let file = ico.rsplit_once(',').map(|x| x.0).unwrap_or(&ico);
                    if file.to_lowercase().ends_with(".ico") {
                        p.icon = file.to_string();
                    }
                }
            }
            if p.args.is_empty() {
                // Sin comando propio: la entrada del menú Inicio con ese identificador.
                let start = format!("shell:AppsFolder\\{}", w.aumid);
                let found = unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(&start), None).is_ok() };
                if found {
                    p.name = self.name_of(&start, false);
                    p.target = start;
                }
            }
            if p.name.is_empty() || p.name.starts_with('@') {
                p.name = w.title.clone();
            }
        } else {
            p.name = self.name_of(&w.exe_raw, true);
        }
        if p.name.is_empty() {
            p.name = w.title.clone();
        }
        p
    }

    fn name_of(&mut self, path: &str, exe: bool) -> String {
        if let Some(n) = self.names.get(path) {
            return n.clone();
        }
        let n = display_name(path, exe);
        self.names.insert(path.into(), n.clone());
        n
    }
}

pub fn name_of_window(h: isize) -> String {
    let exe = exe_of_window(h);
    if exe.is_empty() { exe } else { display_name(&exe, true) }
}

pub fn exe_of_window(h: isize) -> String {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd(h), Some(&mut pid));
        process_info(pid).0
    }
}

fn split_cmd(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    if let Some(r) = s.strip_prefix('"') {
        let (a, b) = r.split_once('"')?;
        return Some((a.into(), b.trim().into()));
    }
    let i = s.to_lowercase().find(".exe")? + 4;
    Some((s.get(..i)?.into(), s.get(i..)?.trim().into()))
}

fn stem(p: &str) -> String {
    Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

fn display_name(path: &str, exe: bool) -> String {
    unsafe {
        let Ok(it) = SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(path), None) else {
            return stem(path);
        };
        let s = if exe { it.GetString(&FILE_DESC) } else { it.GetDisplayName(SIGDN_NORMALDISPLAY) };
        let n = s
            .ok()
            .map(|p| {
                let n = p.to_string().unwrap_or_default();
                CoTaskMemFree(Some(p.0 as *const _));
                n
            })
            .unwrap_or_default();
        if n.trim().is_empty() { stem(path) } else { n.trim().to_string() }
    }
}

// ---------------------------------------------------------------- anclar

pub const SETTINGS_ID: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

pub fn settings_pin() -> Pin {
    let id = SETTINGS_ID;
    Pin {
        name: "Configuración".into(),
        target: format!("shell:AppsFolder\\{id}"),
        aumid: id.into(),
        ..Default::default()
    }
}

pub fn downloads_dir() -> Option<String> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    }
}

pub fn import_taskbar_pins() -> Vec<Pin> {
    let Ok(ad) = std::env::var("APPDATA") else { return vec![] };
    let dir = Path::new(&ad).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut v: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk"))).collect();
    v.sort();
    v.iter()
        .filter_map(|p| pin_from_path(&p.to_string_lossy()))
        .filter(|p| p.aumid != "Microsoft.Windows.Explorer" && !p.exe.ends_with("\\explorer.exe"))
        .collect()
}

/// Crea un ancla desde un .lnk, .exe u otro archivo.
pub fn pin_from_path(path: &str) -> Option<Pin> {
    let low = path.to_lowercase();
    if !low.ends_with(".lnk") {
        let exe = low.ends_with(".exe");
        return Some(Pin {
            name: display_name(path, exe),
            target: path.into(),
            exe: if exe { norm_exe(path) } else { String::new() },
            ..Default::default()
        });
    }
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let mut b = [0u16; 1024];
        let _ = l.GetPath(&mut b, std::ptr::null_mut(), 0);
        let exe = PCWSTR(b.as_ptr()).to_string().unwrap_or_default();
        let mut a = [0u16; 2048];
        let _ = l.GetArguments(&mut a);
        let args = PCWSTR(a.as_ptr()).to_string().unwrap_or_default();
        let aumid = l.cast::<IPropertyStore>().map(|ps| prop(&ps, 5)).unwrap_or_default();
        let mut p = Pin { kind: PinKind::App, name: stem(path), aumid, ..Default::default() };
        p.exe = match args.split_once("--processStart") {
            // Lanzadores Squirrel (Discord, Slack...): Update.exe --processStart App.exe
            Some((_, r)) => {
                let f = r.trim().trim_start_matches('"').split(['"', ' ', ',']).next().unwrap_or("");
                match Path::new(&exe).parent() {
                    Some(d) => norm_exe(&d.join(f).to_string_lossy()),
                    None => String::new(),
                }
            }
            None => norm_exe(&exe),
        };
        if p.aumid.contains('!') {
            p.target = format!("shell:AppsFolder\\{}", p.aumid);
        } else {
            // Copia propia: Windows borra el .lnk original al desanclarlo de su barra.
            let dir = base_dir().join("pins");
            let _ = std::fs::create_dir_all(&dir);
            let name = Path::new(path).file_stem()?.to_string_lossy().into_owned();
            let mut dst = dir.join(format!("{name}.lnk"));
            let mut i = 2;
            while dst.exists() && std::fs::read(&dst).ok() != std::fs::read(path).ok() {
                dst = dir.join(format!("{name} ({i}).lnk"));
                i += 1;
            }
            if !dst.exists() {
                std::fs::copy(path, &dst).ok()?;
            }
            p.target = dst.to_string_lossy().into_owned();
        }
        Some(p)
    }
}

// ---------------------------------------------------------------- acciones

/// ShellExecute en otro hilo: puede tardar y bombea mensajes.
pub fn shell(target: &str, args: &str) {
    let (t, a) = (HSTRING::from(target), HSTRING::from(args));
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let dir = Path::new(&t.to_string()).parent().map(|p| HSTRING::from(p.as_os_str())).unwrap_or_default();
        let dir = if Path::new(&dir.to_string()).is_dir() { PCWSTR(dir.as_ptr()) } else { PCWSTR::null() };
        ShellExecuteW(HWND::default(), PCWSTR::null(), &t, &a, dir, SW_SHOWNORMAL);
        CoUninitialize();
    });
}

pub fn launch(p: &Pin) {
    shell(&p.target, &p.args);
}

pub fn open_with(p: &Pin, files: &[String]) {
    if p.aumid.contains('!') {
        let (id, files) = (HSTRING::from(&p.aumid), files.to_vec());
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let r: Result<IApplicationActivationManager> =
                CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER);
            if let Ok(m) = r {
                for f in files {
                    let it: Result<IShellItem> = SHCreateItemFromParsingName(&HSTRING::from(f), None);
                    if let Ok(arr) =
                        it.and_then(|i| SHCreateShellItemArrayFromShellItem::<_, IShellItemArray>(&i))
                    {
                        let _ = m.ActivateForFile(&id, &arr, w!("open"));
                    }
                }
            }
            CoUninitialize();
        });
        return;
    }
    let q = files.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(" ");
    shell(&p.target, format!("{} {q}", p.args).trim());
}

/// Abre el Explorador con el elemento seleccionado.
pub fn reveal(path: &str) {
    shell("explorer.exe", &format!("/select,\"{path}\""));
}

pub fn activate(h: isize) {
    unsafe {
        let w = hwnd(h);
        if IsIconic(w).as_bool() {
            let _ = ShowWindowAsync(w, SW_RESTORE);
        }
        let _ = SetForegroundWindow(w);
    }
}

pub fn minimize(h: isize) {
    unsafe {
        let _ = ShowWindowAsync(hwnd(h), SW_MINIMIZE);
    }
}

/// Pide a una ventana que se cierre. Si en vez de cerrarse pregunta algo (guardar, salir del
/// sitio), la trae al frente: minimizada o detrás de otras, la pregunta no se vería.
pub fn close(h: isize) {
    unsafe {
        let was = IsIconic(hwnd(h)).as_bool();
        let sent = if sim_admin() {
            Err(E_ACCESSDENIED.into())
        } else {
            PostMessageW(hwnd(h), WM_CLOSE, WPARAM(0), LPARAM(0))
        };
        match sent {
            Ok(()) => {
                std::thread::spawn(move || after_close(h, was));
            }
            // De administrador: Windows no deja cerrarla sin su permiso.
            Err(e) if e.code() == E_ACCESSDENIED => close_as_admin(h),
            Err(_) => crate::poke(),
        }
    }
}

/// Espera a que la ventana se cierre; si pregunta algo o no se va, la trae al frente.
fn after_close(h: isize, was: bool) {
    unsafe {
        let w = hwnd(h);
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            if !IsWindow(w).as_bool() || !IsWindowVisible(w).as_bool() {
                return crate::poke();
            }
            let asks = !IsWindowEnabled(w).as_bool() || was && !IsIconic(w).as_bool();
            if asks {
                // El aviso puede tardar un instante en estar listo.
                std::thread::sleep(std::time::Duration::from_millis(120));
                if IsIconic(w).as_bool() {
                    let _ = ShowWindowAsync(w, SW_RESTORE);
                }
                let top = GetWindow(w, GW_ENABLEDPOPUP).ok().filter(|t| !t.is_invalid()).unwrap_or(w);
                let _ = SetForegroundWindow(top);
                return crate::poke();
            }
        }
        if !crate::vista::is_open() {
            activate(h);
        }
        crate::poke();
    }
}

/// Solo en las pruebas: con `admin.txt`, toda ventana se trata como de administrador.
fn sim_admin() -> bool {
    cfg!(feature = "sim") && base_dir().join("admin.txt").exists()
}

/// Ventanas de administrador que esperan el permiso: un solo aviso para todas.
static ADMIN: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// Pide permiso a Windows y las cierra con una copia de Istmora que solo hace eso.
fn close_as_admin(h: isize) {
    let mut q = ADMIN.lock().unwrap_or_else(|e| e.into_inner());
    if q.contains(&h) {
        return;
    }
    q.push(h);
    if q.len() > 1 {
        return;
    }
    drop(q);
    std::thread::spawn(|| unsafe {
        // «Cerrar todas» las pide seguidas.
        std::thread::sleep(std::time::Duration::from_millis(150));
        let list = std::mem::take(&mut *ADMIN.lock().unwrap_or_else(|e| e.into_inner()));
        let was: Vec<(isize, bool)> = list.iter().map(|h| (*h, IsIconic(hwnd(*h)).as_bool())).collect();
        if run_as_admin(&close_args(&list, pid_of)) {
            for (h, was) in was {
                std::thread::spawn(move || after_close(h, was));
            }
        }
    });
}

fn pid_of(h: isize) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd(h), Some(&mut pid)) };
    pid
}

fn close_args(list: &[isize], pid: impl Fn(isize) -> u32) -> String {
    list.iter().fold("--cerrar".to_string(), |s, h| format!("{s} {h}:{}", pid(*h)))
}

/// Ventana y proceso de cada argumento de `--cerrar`.
fn parse_close(args: &[String]) -> Vec<(isize, u32)> {
    args.iter().filter_map(|a| a.split_once(':')).filter_map(|(h, p)| Some((h.parse().ok()?, p.parse().ok()?))).collect()
}

/// La copia con permiso: cierra las ventanas pedidas, si aún son de quien eran, y termina.
pub fn close_helper(args: &[String]) {
    for (h, pid) in parse_close(args) {
        if pid != 0 && pid_of(h) == pid {
            unsafe {
                let _ = PostMessageW(hwnd(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

/// Falso si se rechaza el permiso.
unsafe fn run_as_admin(args: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    let (file, args) = (HSTRING::from(exe.as_os_str()), HSTRING::from(args));
    let mut i = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if sim_admin() { w!("open") } else { w!("runas") },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let ok = ShellExecuteExW(&mut i).is_ok();
    if ok && !i.hProcess.is_invalid() {
        WaitForSingleObject(i.hProcess, 10_000);
        let _ = CloseHandle(i.hProcess);
    }
    CoUninitialize();
    ok
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn la_copia_con_permiso_recibe_lo_mismo_que_se_pidio() {
        let a = close_args(&[66302, 1188], |h| h as u32 + 1);
        assert_eq!(a, "--cerrar 66302:66303 1188:1189");
        let v: Vec<String> = a.split(' ').skip(1).map(String::from).collect();
        assert_eq!(parse_close(&v), [(66302, 66303), (1188, 1189)]);
        assert!(parse_close(&["12".into(), "a:3".into(), "3:".into()]).is_empty());
    }
}

pub fn kill(pid: u32) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(p, 1);
            let _ = CloseHandle(p);
        }
    }
}

/// Marca de las teclas que pulsa la propia app, para no interceptarlas.
pub const OWN_KEYS: usize = 0x15_7A0;

/// Pulsa una combinación de teclas (p. ej. Win+A).
pub fn chord(keys: &[VIRTUAL_KEY]) {
    let ev = |k: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: k,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                dwExtraInfo: OWN_KEYS,
                ..Default::default()
            },
        },
    };
    let mut v: Vec<INPUT> = keys.iter().map(|k| ev(*k, false)).collect();
    v.extend(keys.iter().rev().map(|k| ev(*k, true)));
    unsafe {
        SendInput(&v, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Papelera o mover: siempre con posibilidad de deshacer desde el Explorador.
pub fn file_op(files: &[String], dest: Option<&str>) {
    let list = |v: &[String]| {
        let mut o: Vec<u16> = vec![];
        for f in v {
            o.extend(f.encode_utf16());
            o.push(0);
        }
        o.push(0);
        o
    };
    let from = list(files);
    let to = dest.map(|d| list(&[d.to_string()]));
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut op = SHFILEOPSTRUCTW {
            wFunc: if to.is_some() { FO_MOVE } else { FO_DELETE },
            pFrom: PCWSTR(from.as_ptr()),
            pTo: to.as_ref().map(|t| PCWSTR(t.as_ptr())).unwrap_or(PCWSTR::null()),
            // WANTNUKEWARNING: avisa si algo no cabe en la papelera y se borraría del todo.
            fFlags: (FOF_ALLOWUNDO.0 | FOF_WANTNUKEWARNING.0) as u16,
            ..Default::default()
        };
        SHFileOperationW(&mut op);
        CoUninitialize();
    });
}

//! Cuadrícula emergente con el contenido de una carpeta (Descargas...).
use crate::apps;
use crate::config::Pos;
use crate::gfx::*;
use std::cell::RefCell;
use std::os::windows::fs::MetadataExt;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const COLS: usize = 5;
const CW: f32 = 104.0;
const CH: f32 = 102.0;
const HEAD: f32 = 44.0;
const FOOT: f32 = 46.0;
const LIMIT: usize = 200;

struct Entry {
    path: String,
    name: String,
    dir: bool,
    icon: Option<Rc<Image>>,
}

struct Stack {
    hwnd: HWND,
    canvas: Canvas,
    path: String,
    title: String,
    entries: Vec<Entry>,
    scroll: f32,
    mouse: (f32, f32),
    rows: usize,
    size: (f32, f32),
    pos: (i32, i32),
    dark: bool,
    rx: Receiver<(usize, Image)>,
}

/// Carga en otro hilo: por tandas, primero el icono (rápido) y luego la miniatura.
/// Termina solo cuando se cierra la ventana y desaparece el receptor.
fn load_icons(paths: Vec<String>, px: i32) -> Receiver<(usize, Image)> {
    let (tx, rx) = channel();
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let list: Vec<(usize, String)> = paths.into_iter().enumerate().collect();
        'all: for page in list.chunks(COLS * 4) {
            for thumb in [false, true] {
                for (n, p) in page {
                    if let Some(im) = Image::from_shell(p, px, thumb) {
                        if tx.send((*n, im)).is_err() {
                            break 'all;
                        }
                    }
                }
            }
        }
        drop(tx);
        CoUninitialize();
    });
    rx
}

thread_local! {
    static STACK: RefCell<Option<Stack>> = const { RefCell::new(None) };
    static CLOSED: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
}

pub const CLASS: PCWSTR = w!("IstmoraStack");

pub fn open(path: &str, title: &str, at: POINT, side: Pos, scale: f32, mon: RECT, dark: bool) {
    // Pulsar otra vez la carpeta la cierra: la pérdida de foco ya la cerró, no hay que reabrirla.
    let again = CLOSED.with(|c| c.borrow().as_ref().is_some_and(|(p, t)| p == path && t.elapsed().as_millis() < 350));
    if again {
        return;
    }
    close();
    let mut list: Vec<(SystemTime, Entry)> = std::fs::read_dir(path)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    if m.file_attributes() & 0x6 != 0 {
                        return None; // oculto o de sistema
                    }
                    let t = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                    let name = e.file_name().to_string_lossy().into_owned();
                    let path = e.path().to_string_lossy().into_owned();
                    Some((t, Entry { path, name, dir: m.is_dir(), icon: None }))
                })
                .collect()
        })
        .unwrap_or_default();
    list.sort_by(|a, b| b.0.cmp(&a.0));
    list.truncate(LIMIT);
    let entries: Vec<Entry> = list.into_iter().map(|e| e.1).collect();
    let rows = entries.len().div_ceil(COLS).clamp(1, 4);
    let size = (COLS as f32 * CW + 20.0, HEAD + rows as f32 * CH + FOOT);
    let (w, h) = ((size.0 * scale) as i32, (size.1 * scale) as i32);
    let (x, y) = match side {
        Pos::Bottom => (at.x - w / 2, at.y - h),
        Pos::Left => (at.x, at.y - h / 2),
        Pos::Right => (at.x - w, at.y - h / 2),
    };
    let x = x.clamp(mon.left + 8, (mon.right - w - 8).max(mon.left + 8));
    let y = y.clamp(mon.top + 8, (mon.bottom - h - 8).max(mon.top + 8));
    unsafe {
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("Carpeta"),
            WS_POPUP,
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
        let Ok(mut canvas) = Canvas::new() else { return };
        canvas.resize(w, h, scale);
        let rx = load_icons(entries.iter().map(|e| e.path.clone()).collect(), (64.0 * scale) as i32);
        STACK.with(|s| {
            *s.borrow_mut() = Some(Stack {
                hwnd,
                canvas,
                path: path.into(),
                title: title.into(),
                entries,
                scroll: 0.0,
                mouse: (-1.0, -1.0),
                rows,
                size,
                pos: (x, y),
                dark,
                rx,
            })
        });
        with(|s| s.render());
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        SetTimer(hwnd, 1, 30, None);
    }
}

pub fn close() {
    let s = STACK.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take()));
    if let Some(s) = s {
        CLOSED.with(|c| *c.borrow_mut() = Some((s.path.clone(), Instant::now())));
        unsafe {
            let _ = DestroyWindow(s.hwnd);
        }
    }
}

fn with<T>(f: impl FnOnce(&mut Stack) -> T) -> Option<T> {
    STACK.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

impl Stack {
    fn cell(&self, n: usize) -> R {
        r(
            10.0 + (n % COLS) as f32 * CW,
            HEAD + (n / COLS) as f32 * CH - self.scroll,
            CW,
            CH,
        )
    }

    fn body(&self) -> R {
        r(0.0, HEAD, self.size.0, self.rows as f32 * CH)
    }

    fn footer(&self) -> R {
        r(10.0, self.size.1 - FOOT + 6.0, self.size.0 - 20.0, FOOT - 14.0)
    }

    fn hit(&self) -> Option<usize> {
        let (x, y) = self.mouse;
        if !self.body().has(x, y) {
            return None;
        }
        (0..self.entries.len()).find(|n| self.cell(*n).has(x, y))
    }

    fn visible(&self, n: usize) -> bool {
        let c = self.cell(n);
        c.y + c.h > HEAD && c.y < HEAD + self.body().h
    }

    /// Recoge los iconos listos. Devuelve (hay nuevos, quedan por llegar).
    fn collect(&mut self) -> (bool, bool) {
        let mut new = false;
        loop {
            match self.rx.try_recv() {
                Ok((n, im)) => {
                    self.entries[n].icon = Some(Rc::new(im));
                    new = true;
                }
                Err(TryRecvError::Empty) => return (new, true),
                Err(TryRecvError::Disconnected) => return (new, false),
            }
        }
    }
    fn render(&mut self) {
        let (bg, fg, sub) = if self.dark { (0x24262D, 0xFFFFFF, 0xFFFFFF) } else { (0xF4F6FA, 0x1B1C20, 0) };
        let (w, h) = self.size;
        self.canvas.begin(rgba(0, 0.0));
        self.canvas.rr(r(0.0, 0.0, w, h), 18.0, rgba(bg, 0.96));
        self.canvas.rr_line(r(0.5, 0.5, w - 1.0, h - 1.0), 17.5, rgba(0xFFFFFF, 0.2), 1.0);
        let title = self.title.clone();
        self.canvas.text(&title, r(20.0, 6.0, w - 40.0, HEAD - 8.0), 15.0, true, Align::Center, rgba(fg, 1.0));
        let hit = self.hit();
        self.canvas.clip(self.body());
        if self.entries.is_empty() {
            self.canvas.text("Carpeta vacía", self.body(), 14.0, false, Align::Center, rgba(fg, 0.6));
        }
        for n in 0..self.entries.len() {
            if !self.visible(n) {
                continue;
            }
            let c = self.cell(n);
            if hit == Some(n) {
                self.canvas.rr(c.inset(3.0), 10.0, rgba(sub, 0.1));
            }
            let ic = r(c.x + (CW - 58.0) / 2.0, c.y + 9.0, 58.0, 58.0);
            if let Some(im) = self.entries[n].icon.clone() {
                self.canvas.image(&im, ic, 0.0, 1.0);
            }
            let name = self.entries[n].name.clone();
            self.canvas.text(&name, r(c.x + 6.0, c.y + 71.0, CW - 12.0, 22.0), 12.0, false, Align::Center, rgba(fg, 0.95));
        }
        self.canvas.unclip();
        let f = self.footer();
        let over = f.has(self.mouse.0, self.mouse.1);
        self.canvas.rr(f, 9.0, rgba(sub, if over { 0.16 } else { 0.08 }));
        self.canvas.text("Abrir en el Explorador", f, 13.0, false, Align::Center, rgba(fg, 1.0));
        self.canvas.end();
        self.canvas.present_layered(self.hwnd, self.pos.0, self.pos.1);
    }

    fn scroll_by(&mut self, d: f32) {
        let total = self.entries.len().div_ceil(COLS) as f32 * CH;
        self.scroll = (self.scroll + d).clamp(0.0, (total - self.body().h).max(0.0));
    }
}

pub unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let xy = || {
        let k = with(|s| s.canvas.scale).unwrap_or(1.0);
        ((l.0 & 0xFFFF) as i16 as f32 / k, ((l.0 >> 16) & 0xFFFF) as i16 as f32 / k)
    };
    match m {
        WM_TIMER => {
            let more = with(|s| {
                let (new, more) = s.collect();
                if new {
                    s.render();
                }
                more
            });
            if more != Some(true) {
                let _ = KillTimer(h, 1);
            }
        }
        WM_MOUSEMOVE => {
            let p = xy();
            with(|s| {
                let old = (s.hit(), s.footer().has(s.mouse.0, s.mouse.1));
                s.mouse = p;
                if old != (s.hit(), s.footer().has(p.0, p.1)) {
                    s.render();
                }
            });
        }
        WM_MOUSEWHEEL => {
            let d = (w.0 >> 16) as i16 as f32;
            with(|s| {
                s.scroll_by(-d / 120.0 * CH * 0.7);
                s.render();
            });
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let p = xy();
            let target = with(|s| {
                s.mouse = p;
                if s.footer().has(p.0, p.1) {
                    return Some((s.path.clone(), true));
                }
                s.hit().map(|n| (s.entries[n].path.clone(), s.entries[n].dir))
            });
            if let Some(Some((p, dir))) = target {
                close();
                if m == WM_RBUTTONUP {
                    apps::reveal(&p);
                } else if dir {
                    apps::shell("explorer.exe", &format!("\"{p}\""));
                } else {
                    apps::shell(&p, "");
                }
            }
        }
        WM_KEYDOWN if w.0 == VK_ESCAPE.0 as usize => close(),
        WM_ACTIVATE if w.0 & 0xFFFF == WA_INACTIVE as usize => {
            let _ = PostMessageW(h, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        WM_CLOSE => {
            if with(|s| s.hwnd == h) == Some(true) {
                close();
            }
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(None, IDC_ARROW).unwrap_or_default());
            return LRESULT(1);
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    LRESULT(0)
}

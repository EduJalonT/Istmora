//! Keeps Windows' own notification banner away while the island shows the
//! same notification.
//!
//! The banner is moved off the screen, never closed: Windows puts its window
//! back by itself for the next one, the notification stays in its centre and
//! none of its settings change. It comes back at once if the island doesn't
//! show the notification, and a little later if it is still waiting for an
//! answer (a call, a reminder), whose buttons only Windows has.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, HWINEVENTHOOK, IUIAutomation, SetWinEventHook, TreeScope_Descendants, UIA_AutomationIdPropertyId, UnhookWinEvent,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_UNCLOAKED, GetClassNameW, GetWindowRect, GetWindowThreadProcessId, IsWindow, KillTimer, OBJID_WINDOW, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetTimer, SetWindowPos, WINEVENT_OUTOFCONTEXT,
};
use windows::core::{BSTR, PWSTR};

const CLASS: &str = "Windows.UI.Core.CoreWindow";
const HOST: &str = "shellexperiencehost.exe";
/// The banner is this wide (DIP); the same process also has the notification
/// centre, as tall as the screen, and the jump lists, which are narrower.
const WIDTH: std::ops::RangeInclusive<i32> = 380..=412;
const AWAY: i32 = -32000;
const TICK_MS: u32 = 15;
/// How long the island has to show it before Windows' banner comes back.
const CONFIRM_MS: u64 = 1200;
/// An ordinary banner is gone by then; one still there waits for an answer.
const ANSWER_MS: u64 = 7500;

/// Whether the island can show notifications now.
static READY: AtomicBool = AtomicBool::new(false);
/// When (ms) the island last showed one.
static SHOWN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct Held {
    hwnd: HWND,
    home: RECT,
    since: u64,
    asked: bool,
}

thread_local! {
    static HOOK: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Next {
    Keep,
    GiveBack,
    /// Give back if it has buttons of its own.
    IfAnswerable,
}

fn next(now: u64, since: u64, shown: u64, asked: bool) -> Next {
    // The island can be told a moment before the banner appears.
    let confirmed = shown + 1500 >= since && shown != 0;
    if !confirmed {
        return if now.saturating_sub(since) >= CONFIRM_MS { Next::GiveBack } else { Next::Keep };
    }
    if !asked && now.saturating_sub(since.max(shown)) >= ANSWER_MS { Next::IfAnswerable } else { Next::Keep }
}

/// Whether a window of this rectangle (px) on this monitor is the banner. It
/// has no height yet when Windows brings it up.
fn is_banner(r: &RECT, monitor: &RECT, dpi: u32) -> bool {
    let dip = |v: i32| v * 96 / dpi.max(96) as i32;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    WIDTH.contains(&dip(w)) && h >= 0 && h < (monitor.bottom - monitor.top) * 85 / 100 && (r.right - monitor.right).abs() <= 32
}

pub fn set_ready(on: bool) {
    READY.store(on, Ordering::Relaxed);
}

/// The island shows a notification now.
pub fn shown() {
    SHOWN.store(now(), Ordering::Relaxed);
}

pub fn watch() {
    stop();
    // For every process: the host sleeps, and starts again with another id.
    let hook = unsafe { SetWinEventHook(EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED, None, Some(on_uncloak), 0, 0, WINEVENT_OUTOFCONTEXT) };
    HOOK.set((!hook.is_invalid()).then_some(hook));
}

pub fn stop() {
    if let Some(h) = HOOK.take() {
        unsafe {
            let _ = UnhookWinEvent(h);
        }
    }
    give_back();
}

fn now() -> u64 {
    unsafe { GetTickCount64() }
}

fn rect(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) }.is_ok().then_some(r)
}

fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut v).cast::<c_void>(), 4) };
    v != 0
}

fn at_home(h: HWND) -> Option<RECT> {
    let r = rect(h)?;
    let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let ok = unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m) }.as_bool();
    (ok && r.left > AWAY / 2 && is_banner(&r, &m.rcMonitor, unsafe { GetDpiForWindow(h) })).then_some(r)
}

fn from_host(h: HWND) -> bool {
    let mut class = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut class) } as usize;
    if String::from_utf16_lossy(&class[..n.min(class.len())]) != CLASS {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let Ok(p) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return false };
    let (mut path, mut len) = ([0u16; 520], 520u32);
    let ok = unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }.is_ok();
    unsafe {
        let _ = windows::Win32::Foundation::CloseHandle(p);
    }
    ok && String::from_utf16_lossy(&path[..len as usize]).to_ascii_lowercase().ends_with(HOST)
}

fn put(h: HWND, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(h, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
    }
}

/// Lets go of the banner, back where Windows had it if it is still up.
fn give_back() {
    let held = HELD.with(|c| c.borrow_mut().take());
    let t = TIMER.take();
    if t != 0 {
        unsafe {
            let _ = KillTimer(None, t);
        }
    }
    if let Some(b) = held
        && !cloaked(b.hwnd)
        && let Some(r) = rect(b.hwnd)
        && r.left <= AWAY / 2
    {
        // It may have grown while away: it stands on its lower edge.
        put(b.hwnd, b.home.right - (r.right - r.left), b.home.bottom - (r.bottom - r.top));
    }
}

/// Whether the banner has buttons of its own (answer, snooze, reply).
fn answerable(h: HWND) -> bool {
    let look = || unsafe {
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let verb = ui.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(BSTR::from("VerbButton")))?;
        ui.ElementFromHandle(h)?.FindFirst(TreeScope_Descendants, &verb)
    };
    look().is_ok()
}

unsafe extern "system" fn on_uncloak(_hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, object: i32, child: i32, _thread: u32, _time: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || !READY.load(Ordering::Relaxed) || !from_host(hwnd) {
        return;
    }
    let Some(home) = at_home(hwnd) else { return };
    if crate::notifications::windows_settings::popups_suppressed_now() || !crate::notifications::listener::look_now() {
        return;
    }
    give_back();
    put(hwnd, AWAY, AWAY);
    HELD.with(|c| *c.borrow_mut() = Some(Held { hwnd, home, since: now(), asked: false }));
    TIMER.set(unsafe { SetTimer(None, 0, TICK_MS, Some(on_tick)) });
}

unsafe extern "system" fn on_tick(_: HWND, _: u32, _: usize, _: u32) {
    let Some(mut b) = HELD.with(|c| *c.borrow()) else { return give_back() };
    if !unsafe { IsWindow(Some(b.hwnd)) }.as_bool() || cloaked(b.hwnd) {
        return give_back();
    }
    // Another notification came: Windows put the banner back on the screen.
    if let Some(home) = at_home(b.hwnd) {
        if !READY.load(Ordering::Relaxed) || !crate::notifications::listener::look_now() {
            return give_back();
        }
        put(b.hwnd, AWAY, AWAY);
        b = Held { home, since: now(), asked: false, ..b };
    }
    match next(now(), b.since, SHOWN.load(Ordering::Relaxed), b.asked) {
        Next::Keep => {}
        Next::GiveBack => return give_back(),
        Next::IfAnswerable if answerable(b.hwnd) => return give_back(),
        Next::IfAnswerable => b.asked = true,
    }
    HELD.with(|c| *c.borrow_mut() = Some(b));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: RECT = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn only_the_banner_is_moved() {
        // As measured at 125%.
        assert!(is_banner(&r(1425, 770, 1920, 1020), &SCREEN, 120));
        assert!(is_banner(&r(1425, 830, 1920, 1020), &SCREEN, 120));
        assert!(!is_banner(&r(1470, 0, 1920, 1020), &SCREEN, 120), "the notification centre");
        assert!(!is_banner(&r(778, 823, 1176, 1020), &SCREEN, 120), "a jump list");
        assert!(is_banner(&r(1425, 1020, 1920, 1020), &SCREEN, 120), "coming up");
    }

    #[test]
    fn it_comes_back_unless_the_island_shows_it() {
        assert_eq!(next(10_100, 10_000, 0, false), Next::Keep);
        assert_eq!(next(11_300, 10_000, 0, false), Next::GiveBack);
        assert_eq!(next(11_300, 10_000, 5_000, false), Next::GiveBack, "an earlier one");
        assert_eq!(next(11_300, 10_000, 9_900, false), Next::Keep, "told just before");
        assert_eq!(next(11_300, 10_000, 10_200, false), Next::Keep);
    }

    #[test]
    fn one_that_waits_for_an_answer_is_looked_at_once() {
        assert_eq!(next(17_800, 10_000, 10_200, false), Next::IfAnswerable);
        assert_eq!(next(17_800, 10_000, 10_200, true), Next::Keep);
    }
}
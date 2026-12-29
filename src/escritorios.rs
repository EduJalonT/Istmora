//! Mueve ventanas de otras apps a otro escritorio virtual. La interfaz documentada solo
//! admite ventanas propias; el Explorador tiene otra, sin documentar, que sí puede. Si una
//! versión de Windows la cambia, sus identificadores dejan de existir y aquí se da un error.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::Common::IObjectArray;

const SHELL: GUID = GUID::from_u128(0xC2F03A33_21F5_47FA_B4BB_156362A2F239);
const MANAGER_SERVICE: GUID = GUID::from_u128(0xC5E0CDCA_7B6E_41B2_9FC4_D93975CC467B);
/// Windows 11 desde la 22H2 al día. Las posiciones usadas aquí son iguales en todas.
const MANAGER: GUID = GUID::from_u128(0x53F5CA0B_158F_4124_900C_057158060B27);
const DESKTOP: GUID = GUID::from_u128(0x3F07F4BE_B107_441A_AF0F_39D82529072C);
const VIEWS: GUID = GUID::from_u128(0x1841C6D7_4F9D_42C0_AF41_8747538F10E5);

const MOVE_VIEW: usize = 4;
const GET_DESKTOPS: usize = 7;
const GET_ID: usize = 4;
const VIEW_FOR_WINDOW: usize = 6;

type Raw = *mut c_void;

/// Función `n` de la tabla de un objeto COM.
unsafe fn slot(o: &IUnknown, n: usize) -> *const c_void {
    *(*(o.as_raw() as *const *const *const c_void)).add(n)
}

unsafe fn take(hr: HRESULT, p: Raw) -> Result<IUnknown> {
    hr.ok()?;
    if p.is_null() {
        return Err(E_NOINTERFACE.into());
    }
    Ok(IUnknown::from_raw(p))
}

unsafe fn service(sp: &IServiceProvider, sid: &GUID, iid: &GUID) -> Result<IUnknown> {
    let mut p: Raw = std::ptr::null_mut();
    take((sp.vtable().QueryService)(sp.as_raw(), sid, iid, &mut p), p)
}

pub fn move_to(window: HWND, desktop: &GUID) -> Result<()> {
    unsafe {
        let sp: IServiceProvider = CoCreateInstance(&SHELL, None, CLSCTX_LOCAL_SERVER)?;
        let manager = service(&sp, &MANAGER_SERVICE, &MANAGER)?;
        let views = service(&sp, &VIEWS, &VIEWS)?;

        let f: unsafe extern "system" fn(Raw, HWND, *mut Raw) -> HRESULT = std::mem::transmute(slot(&views, VIEW_FOR_WINDOW));
        let mut p: Raw = std::ptr::null_mut();
        let view = take(f(views.as_raw(), window, &mut p), p)?;

        let f: unsafe extern "system" fn(Raw, *mut Raw) -> HRESULT = std::mem::transmute(slot(&manager, GET_DESKTOPS));
        let mut p: Raw = std::ptr::null_mut();
        let list: IObjectArray = take(f(manager.as_raw(), &mut p), p)?.cast()?;
        for i in 0..list.GetCount()? {
            let mut p: Raw = std::ptr::null_mut();
            let d = take((list.vtable().GetAt)(list.as_raw(), i, &DESKTOP, &mut p), p)?;
            let f: unsafe extern "system" fn(Raw, *mut GUID) -> HRESULT = std::mem::transmute(slot(&d, GET_ID));
            let mut id = GUID::zeroed();
            f(d.as_raw(), &mut id).ok()?;
            if id == *desktop {
                let f: unsafe extern "system" fn(Raw, Raw, Raw) -> HRESULT = std::mem::transmute(slot(&manager, MOVE_VIEW));
                return f(manager.as_raw(), view.as_raw(), d.as_raw()).ok();
            }
        }
        Err(E_INVALIDARG.into())
    }
}
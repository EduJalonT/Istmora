//! Arrastrar archivos desde el Explorador al dock (OLE).
use crate::dock::DropHint;
use crate::{with_dock, Act};
use std::cell::RefCell;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::*;

#[implement(IDropTarget)]
pub struct Target {
    /// El dock de qué monitor.
    hwnd: HWND,
    files: RefCell<Vec<String>>,
}

pub fn register(hwnd: HWND) {
    let t: IDropTarget = Target { hwnd, files: RefCell::default() }.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &t);
    }
}

unsafe fn files_of(o: &IDataObject) -> Vec<String> {
    let f = FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    let Ok(mut m) = o.GetData(&f) else { return vec![] };
    let h = HDROP(m.u.hGlobal.0);
    let n = DragQueryFileW(h, u32::MAX, None);
    let v = (0..n)
        .map(|i| {
            let len = DragQueryFileW(h, i, None) as usize;
            let mut b = vec![0u16; len + 1];
            DragQueryFileW(h, i, Some(&mut b));
            String::from_utf16_lossy(&b[..len])
        })
        .collect();
    ReleaseStgMedium(&mut m);
    v
}

impl Target_Impl {
    fn over(&self, pt: &POINTL, allowed: DROPEFFECT) -> DROPEFFECT {
        with_dock(|d| {
            if !d.select(self.hwnd) {
                return DROPEFFECT_NONE;
            }
            let (x, y) = ((pt.x - d.origin.0) as f32 / d.scale, (pt.y - d.origin.1) as f32 / d.scale);
            d.mouse = Some((x, y));
            d.dropping = true;
            d.update_drop(x, y, &self.files.borrow());
            let want = match &d.drop {
                DropHint::None => DROPEFFECT_NONE,
                DropHint::OnItem(id) if id == "trash" || id.starts_with("dir:") => DROPEFFECT_MOVE,
                _ => DROPEFFECT_LINK,
            };
            // El origen decide qué permite; mover y papelera las hace el dock, no el origen.
            if want == DROPEFFECT_NONE || allowed & want != DROPEFFECT_NONE {
                want
            } else {
                allowed & DROPEFFECT_COPY
            }
        })
        .unwrap_or(DROPEFFECT_NONE)
    }

    fn clear(&self) {
        with_dock(|d| {
            d.select(self.hwnd);
            d.drop = DropHint::None;
            d.dropping = false;
            d.mouse = None;
            d.dirty = true;
        });
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, o: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        *self.files.borrow_mut() = o.map(|o| unsafe { files_of(o) }).unwrap_or_default();
        unsafe { *e = self.over(pt, *e) };
        Ok(())
    }

    fn DragOver(&self, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe { *e = self.over(pt, *e) };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.clear();
        Ok(())
    }

    fn Drop(&self, _o: Option<&IDataObject>, _k: MODIFIERKEYS_FLAGS, pt: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            self.over(pt, *e);
            // Nunca MOVE: el origen podría borrar por su cuenta lo que movemos nosotros.
            *e = DROPEFFECT_NONE;
        }
        let files = std::mem::take(&mut *self.files.borrow_mut());
        with_dock(|d| {
            let hint = d.drop.clone();
            d.push(Act::Drop(hint, files));
        });
        self.clear();
        Ok(())
    }
}

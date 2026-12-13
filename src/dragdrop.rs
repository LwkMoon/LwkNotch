//! OLE drag and drop for the file shelf: files can be dropped onto the notch
//! and dragged back out of it, just like with Explorer.

use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::*;

const CF_HDROP: u16 = 15;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static MSG: AtomicU32 = AtomicU32::new(0);
static DROPPED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// wparam of the posted message.
pub const DRAG_ENTER: usize = 1;
pub const DRAG_LEAVE: usize = 2;
pub const DROPPED_FILES: usize = 3;

pub fn take_dropped() -> Vec<String> {
    std::mem::take(&mut *DROPPED.lock().unwrap())
}

fn post(kind: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(TARGET.load(Ordering::Relaxed) as _)), MSG.load(Ordering::Relaxed), WPARAM(kind), LPARAM(0));
    }
}

fn hdrop_format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 }
}

fn has_files(data: &IDataObject) -> bool {
    unsafe { data.QueryGetData(&hdrop_format()).is_ok() }
}

fn read_files(data: &IDataObject) -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Ok(mut medium) = data.GetData(&hdrop_format()) else { return out };
        let hdrop = HDROP(medium.u.hGlobal.0);
        let n = DragQueryFileW(hdrop, u32::MAX, None);
        for i in 0..n {
            let len = DragQueryFileW(hdrop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(hdrop, i, Some(&mut buf));
            out.push(String::from_utf16_lossy(&buf[..len]));
        }
        ReleaseStgMedium(&mut medium);
    }
    out
}

#[implement(IDropTarget)]
struct DropTarget;

impl IDropTarget_Impl for DropTarget_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let ok = data.as_ref().is_some_and(has_files);
        unsafe { *effect = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        if ok {
            post(DRAG_ENTER);
        }
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            if *effect != DROPEFFECT_NONE {
                *effect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        post(DRAG_LEAVE);
        Ok(())
    }
    fn Drop(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let files = data.as_ref().map(read_files).unwrap_or_default();
        unsafe { *effect = if files.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_COPY } };
        if !files.is_empty() {
            DROPPED.lock().unwrap().extend(files);
            post(DROPPED_FILES);
        } else {
            post(DRAG_LEAVE);
        }
        Ok(())
    }
}

/// Make `hwnd` accept dropped files. Needs OleInitialize on this thread.
pub fn register(hwnd: HWND, msg: u32) {
    TARGET.store(hwnd.0 as isize, Ordering::Relaxed);
    MSG.store(msg, Ordering::Relaxed);
    let target: IDropTarget = DropTarget.into();
    unsafe {
        let _ = RegisterDragDrop(hwnd, &target);
    }
}

#[implement(IDropSource)]
struct DropSource;

impl IDropSource_Impl for DropSource_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }
    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Drag files out of the notch (blocks until dropped). Returns true if the
/// files were moved away (so the shelf can forget them).
pub fn drag_out(paths: &[String]) -> bool {
    unsafe {
        let mut pidls = Vec::new();
        for p in paths {
            if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(p.as_str()), None) {
                if let Ok(pidl) = SHGetIDListFromObject(&item) {
                    pidls.push(pidl as *const _);
                }
            }
        }
        if pidls.is_empty() {
            return false;
        }
        let result = (|| -> Result<bool> {
            let array = SHCreateShellItemArrayFromIDLists(&pidls)?;
            let data: IDataObject = array.BindToHandler(None, &BHID_DataObject)?;
            let source: IDropSource = DropSource.into();
            let mut effect = DROPEFFECT_NONE;
            let hr = DoDragDrop(&data, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK, &mut effect);
            Ok(hr == DRAGDROP_S_DROP && effect == DROPEFFECT_MOVE)
        })();
        for p in pidls {
            ILFree(Some(p));
        }
        result.unwrap_or(false)
    }
}

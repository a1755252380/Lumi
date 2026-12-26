use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::*,
        System::{
            Com::*,
            Ole::*,
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::Shell::{
            Common::ITEMIDLIST, DragQueryFileW, HDROP, ILCreateFromPathW, ILFindLastID, ILFree,
            SHCreateDataObject,
        },
    },
    core::{HRESULT, PCWSTR, Result, implement},
};

use super::{Page, change};

#[implement(IDropTarget)]
pub struct Target(pub HWND);

pub(crate) fn accepts_files(data: &IDataObject) -> bool {
    unsafe { data.QueryGetData(&file_format()).is_ok() }
}

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let valid = data.is_some_and(accepts_files);
        let mut accepted = false;
        change(self.0, |state| {
            accepted = state.page == Page::Shelf
                && valid
                && unsafe { (*effect & DROPEFFECT_COPY) != DROPEFFECT_NONE };
            state.drop_active = accepted;
        });
        unsafe {
            *effect = if accepted {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let mut active = false;
        change(self.0, |state| active = state.drop_active);
        unsafe {
            *effect = if active {
                *effect & DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        change(self.0, |state| state.drop_active = false);
        Ok(())
    }

    fn Drop(
        &self,
        data: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let mut accepted = false;
        change(self.0, |state| {
            accepted =
                state.drop_active && unsafe { (*effect & DROPEFFECT_COPY) != DROPEFFECT_NONE };
            state.drop_active = false;
        });
        let files = data
            .filter(|_| accepted)
            .and_then(read_paths)
            .unwrap_or_default();
        let added = !files.is_empty();
        if added {
            change(self.0, |state| state.collect_files(files.into_iter(), false));
        }
        unsafe {
            *effect = if added {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            }
        };
        Ok(())
    }
}

pub(crate) fn read_paths(data: &IDataObject) -> Option<Vec<PathBuf>> {
    unsafe {
        let mut storage = data.GetData(&file_format()).ok()?;
        let drop = HDROP(storage.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let paths = (0..count)
            .filter_map(|index| {
                let size = DragQueryFileW(drop, index, None);
                let mut path = vec![0; size as usize + 1];
                let read = DragQueryFileW(drop, index, Some(&mut path)) as usize;
                (read != 0)
                    .then(|| PathBuf::from(OsString::from_wide(&path[..read])))
                    .filter(|path| path.is_absolute())
            })
            .collect();
        ReleaseStgMedium(&mut storage);
        Some(paths)
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            DRAGDROP_S_CANCEL
        } else if !keys.contains(MK_LBUTTON) {
            DRAGDROP_S_DROP
        } else {
            HRESULT(0)
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

struct Pidl(*mut ITEMIDLIST);
impl Pidl {
    fn from_path(path: &Path) -> Result<Self> {
        let wide: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let pidl = unsafe { ILCreateFromPathW(PCWSTR(wide.as_ptr())) };
        if pidl.is_null() {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
        Ok(Self(pidl))
    }
}
impl std::ops::Drop for Pidl {
    fn drop(&mut self) {
        unsafe { ILFree(Some(self.0)) };
    }
}

fn file_data(path: &Path) -> Result<IDataObject> {
    let parent = path
        .parent()
        .ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?;
    let parent = Pidl::from_path(parent)?;
    let file = Pidl::from_path(path)?;
    unsafe {
        let child = ILFindLastID(file.0);
        SHCreateDataObject(Some(parent.0), Some(&[child]), None::<&IDataObject>)
    }
}

pub fn drag_file(path: &Path) -> Result<()> {
    let data = file_data(path)?;
    unsafe {
        let source: IDropSource = Source.into();
        let mut effect = DROPEFFECT_NONE;
        DoDragDrop(&data, &source, DROPEFFECT_COPY, &mut effect).ok()
    }
}

pub fn locate(path: &Path) -> Result<()> {
    let file = Pidl::from_path(path)?;
    let parent = Pidl::from_path(
        path.parent()
            .ok_or_else(|| windows::core::Error::from_hresult(E_INVALIDARG))?,
    )?;
    unsafe {
        windows::Win32::UI::Shell::SHOpenFolderAndSelectItems(
            parent.0,
            Some(&[ILFindLastID(file.0)]),
            0,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shelf_accepts_the_native_file_payload_it_exports() {
        let panel = super::super::Panel::new(None).unwrap();
        assert!(panel.ole, "register the native drop target");

        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let data = file_data(&path).unwrap();
        let target: IDropTarget = Target(panel.hwnd).into();
        let point = POINTL::default();
        let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE;
        unsafe {
            target
                .DragEnter(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
            assert_eq!(effect, DROPEFFECT_COPY);
            target
                .Drop(&data, MODIFIERKEYS_FLAGS(0), point, &mut effect)
                .unwrap();
        }
        assert_eq!(effect, DROPEFFECT_COPY);
        assert_eq!(panel.state.borrow().files, std::slice::from_ref(&path));

        super::super::activate(panel.hwnd, super::super::Hit::Remove(0));
        assert!(panel.state.borrow().files.is_empty());
        assert!(path.is_file());
    }
}

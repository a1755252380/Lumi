use std::cell::Cell;

use lumi_core::event::LumiEvent;
use windows::{
    Win32::{
        Foundation::{HWND, POINTL},
        System::{Com::IDataObject, Ole::*, SystemServices::MODIFIERKEYS_FLAGS},
    },
    core::{Result, implement},
};

use crate::{
    host::EventSink,
    modules::workspace_panel::drop::{accepts_files, read_paths},
};

pub(super) struct FileDropRegistration(HWND);

impl FileDropRegistration {
    pub(super) fn new(hwnd: HWND, events: EventSink) -> Result<Self> {
        unsafe { OleInitialize(None)? };
        let target: IDropTarget = IslandDropTarget {
            events,
            accepts: Cell::new(false),
        }
        .into();
        if let Err(error) = unsafe { RegisterDragDrop(hwnd, &target) } {
            unsafe { OleUninitialize() };
            return Err(error);
        }
        Ok(Self(hwnd))
    }
}

impl Drop for FileDropRegistration {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.0);
            OleUninitialize();
        }
    }
}

#[implement(IDropTarget)]
struct IslandDropTarget {
    events: EventSink,
    accepts: Cell<bool>,
}

impl IDropTarget_Impl for IslandDropTarget_Impl {
    fn DragEnter(
        &self,
        data: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let accepts = data.is_some_and(accepts_files);
        self.accepts.set(accepts);
        if accepts {
            self.events.send(LumiEvent::IslandFileDragHover(true));
        }
        self.DragOver(MODIFIERKEYS_FLAGS::default(), &POINTL::default(), effect)
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        unsafe {
            *effect = if self.accepts.get() {
                *effect & DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            };
        }
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        if self.accepts.replace(false) {
            self.events.send(LumiEvent::IslandFileDragHover(false));
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Option<&IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let allowed = self.accepts.replace(false)
            && unsafe { (*effect & DROPEFFECT_COPY) != DROPEFFECT_NONE };
        unsafe { *effect = DROPEFFECT_NONE };
        if let Some(paths) = data
            .filter(|_| allowed)
            .and_then(read_paths)
            .filter(|paths| !paths.is_empty())
        {
            self.events.send(LumiEvent::IslandFilesDropped(paths));
            unsafe { *effect = DROPEFFECT_COPY };
        }
        Ok(())
    }
}

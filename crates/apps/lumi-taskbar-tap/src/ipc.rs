use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::NonNull,
};

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::Memory::{
            FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            UnmapViewOfFile,
        },
    },
    core::{Error, Result},
};

use crate::protocol::Page;

pub fn owned(handle: HANDLE) -> OwnedHandle {
    // The caller transfers a newly opened or created kernel handle.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

pub fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

pub struct Mapping(NonNull<Page>);

// The mapping holds only atomics. Each process unmaps only its own view.
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    #[allow(dead_code)]
    pub fn map(handle: &OwnedHandle) -> Result<Self> {
        Self::try_map(handle).ok_or_else(Error::from_win32)
    }

    #[allow(dead_code)]
    pub fn try_map(handle: &OwnedHandle) -> Option<Self> {
        let view = unsafe {
            MapViewOfFile(
                raw(handle),
                FILE_MAP_READ | FILE_MAP_WRITE,
                0,
                0,
                size_of::<Page>(),
            )
        };
        NonNull::new(view.Value.cast()).map(Self)
    }

    pub fn page(&self) -> &Page {
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        let _ = unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.0.as_ptr().cast(),
            })
        };
    }
}

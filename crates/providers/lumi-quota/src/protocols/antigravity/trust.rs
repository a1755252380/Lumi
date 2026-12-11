use std::{
    fs::{File, OpenOptions},
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::Path,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND},
        Security::{
            Cryptography::{CERT_NAME_ATTR_TYPE, CertGetNameStringW, szOID_ORGANIZATION_NAME},
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0,
                WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE,
                WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrustEx,
            },
        },
    },
    core::PCWSTR,
};

pub(super) fn lock_google_executable(path: &Path) -> Option<File> {
    // Deny writes and replacement while verifying and launching the CLI.
    const FILE_SHARE_READ: u32 = 1;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .ok()?;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // The signer and certificate pointers are owned by the WinTrust state.
    let trusted = unsafe {
        let valid = WinVerifyTrustEx(HWND::default(), &mut action, &mut data) == 0;
        let google = valid && is_google_signer(data.hWVTStateData);
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        let _ = WinVerifyTrustEx(HWND::default(), &mut action, &mut data);
        google
    };
    trusted.then_some(file)
}

unsafe fn is_google_signer(state: HANDLE) -> bool {
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return false;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
        if signer.is_null() {
            return false;
        }
        let Some(cert) = WTHelperGetProvCertFromChain(signer, 0).as_ref() else {
            return false;
        };
        if cert.pCert.is_null() {
            return false;
        }
        let mut name = [0u16; 64];
        let oid = Some(szOID_ORGANIZATION_NAME.as_ptr().cast());
        let size =
            CertGetNameStringW(cert.pCert, CERT_NAME_ATTR_TYPE, 0, oid, Some(&mut name)) as usize;
        size > 1
            && size <= name.len()
            && String::from_utf16_lossy(&name[..size - 1]).eq_ignore_ascii_case("Google LLC")
    }
}

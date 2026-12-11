use std::{fs, path::PathBuf, slice, time::{SystemTime, UNIX_EPOCH}};

use lumi_core::config::AppConfig;
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::LocalFree,
        Foundation::{HANDLE, HGLOBAL, HWND},
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
        System::{
            DataExchange::*,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::CF_UNICODETEXT,
        },
    },
    core::{Result, w},
};

const RECENT_LIMIT: usize = 30;
const MAX_TEXT_UNITS: usize = 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
pub struct Entry {
    pub text: String,
    pub pinned: bool,
    #[serde(default)]
    pub copied_at: Option<i64>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    fn path() -> PathBuf {
        AppConfig::data_dir().join("clipboard-history.dat")
    }

    pub fn load() -> Self {
        let bytes = match fs::read(Self::path()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                eprintln!("Unable to read clipboard history: {error}");
                return Self::default();
            }
        };
        let mut history = match protect(&bytes, false)
            .ok()
            .and_then(|plain| serde_json::from_slice::<Self>(&plain).ok())
        {
            Some(history) => history,
            None => {
                eprintln!("Unable to decode clipboard history");
                return Self::default();
            }
        };
        history.prune();
        history
    }

    pub fn save(&self) -> bool {
        let result = (|| -> std::result::Result<(), Box<dyn std::error::Error>> {
            let protected = protect(&serde_json::to_vec(self)?, true)?;
            AppConfig::atomic_write(&Self::path(), &protected)?;
            Ok(())
        })();
        if let Err(error) = result {
            eprintln!("Unable to save clipboard history: {error}");
            return false;
        }
        true
    }

    pub fn record(&mut self, text: String) -> bool {
        let existing = self.entries.iter().position(|entry| entry.text == text);
        if existing == Some(0) {
            return false;
        }
        let mut entry = existing
            .map(|index| self.entries.remove(index))
            .unwrap_or(Entry {
                text,
                pinned: false,
                copied_at: None,
            });
        entry.copied_at = SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|time| time.as_secs() as i64);
        self.entries.insert(0, entry);
        self.prune();
        true
    }

    pub fn prune(&mut self) {
        let mut recent = 0;
        self.entries.retain(|entry| {
            if entry.pinned {
                return true;
            }
            recent += 1;
            recent <= RECENT_LIMIT
        });
    }
}

fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?;
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )?;
        }
        let bytes = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(windows::Win32::Foundation::HLOCAL(output.pbData.cast()));
        Ok(bytes)
    }
}

struct Clipboard;

impl Clipboard {
    fn open(hwnd: HWND) -> Result<Self> {
        unsafe { OpenClipboard(hwnd)? };
        Ok(Self)
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn read(hwnd: HWND) -> Result<(u32, Option<String>)> {
    let _clipboard = Clipboard::open(hwnd)?;
    let text = read_open_clipboard(hwnd);
    Ok((unsafe { GetClipboardSequenceNumber() }, text))
}

fn read_open_clipboard(hwnd: HWND) -> Option<String> {
    unsafe {
        if GetClipboardOwner().ok() == Some(hwnd)
            || IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)).is_err()
        {
            return None;
        }
        // Applications can opt out via Windows clipboard history policy or the
        // password-manager Clipboard Viewer Ignore format.
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("Clipboard Viewer Ignore"),
        ] {
            let format = RegisterClipboardFormatW(name);
            if format == 0 || IsClipboardFormatAvailable(format).is_ok() {
                return None;
            }
        }
        let history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        if history == 0 {
            return None;
        }
        if IsClipboardFormatAvailable(history).is_ok() {
            let allowed = with_data(history, |ptr, len| {
                len >= size_of::<u32>() && ptr.cast::<u32>().read_unaligned() == 1
            });
            if allowed != Some(true) {
                return None;
            }
        }
        with_data(u32::from(CF_UNICODETEXT.0), |ptr, len| {
            let units = slice::from_raw_parts(ptr.cast::<u16>(), (len / 2).min(MAX_TEXT_UNITS + 1));
            let end = units.iter().position(|unit| *unit == 0)?;
            (end != 0).then(|| String::from_utf16_lossy(&units[..end]))
        })
        .flatten()
    }
}

unsafe fn with_data<T>(format: u32, read: impl FnOnce(*const u8, usize) -> T) -> Option<T> {
    unsafe {
        let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
        let ptr = GlobalLock(handle).cast::<u8>();
        if ptr.is_null() {
            return None;
        }
        let value = read(ptr, GlobalSize(handle));
        let _ = GlobalUnlock(handle);
        Some(value)
    }
}

pub fn copy(hwnd: HWND, text: &str) -> Result<()> {
    let wide: Vec<_> = text.encode_utf16().chain([0]).collect();
    let _clipboard = Clipboard::open(hwnd)?;
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
        let ptr = GlobalLock(memory).cast::<u16>();
        let result = if ptr.is_null() {
            Err(windows::core::Error::from_win32())
        } else {
            ptr.copy_from_nonoverlapping(wide.as_ptr(), wide.len());
            let _ = GlobalUnlock(memory);
            EmptyClipboard()
                .and_then(|()| SetClipboardData(u32::from(CF_UNICODETEXT.0), HANDLE(memory.0)))
                .map(|_| ())
        };
        if result.is_err() {
            let _ = windows::Win32::Foundation::GlobalFree(memory);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_entries_expire_while_pinned_entries_survive() {
        let mut history = History::default();
        history.record("固定内容".into());
        history.entries[0].pinned = true;
        for index in 0..31 {
            history.record(format!("最近一条 {index}"));
        }
        assert_eq!(history.entries.len(), 31);
        assert!(
            history
                .entries
                .iter()
                .all(|entry| entry.text != "最近一条 0")
        );
        assert!(history.record("固定内容".into()));
        assert!(history.entries[0].pinned);
        assert!(!history.record("固定内容".into()));

        let plain = serde_json::to_vec(&history).unwrap();
        let encrypted = protect(&plain, true).unwrap();
        assert_ne!(encrypted, plain);
        let loaded: History = serde_json::from_slice(&protect(&encrypted, false).unwrap()).unwrap();
        assert_eq!(loaded.entries.len(), 31);
        assert_eq!(loaded.entries[0].text, "固定内容");
        assert!(loaded.entries[0].pinned);
    }
}

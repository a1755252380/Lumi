//! Lightweight WinHTTP client shared by music platform adapters, cover fallback, and lyrics lookup.
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::Duration,
};

use url::Url;
use windows::{
    Win32::Networking::WinHttp::*,
    core::{PCWSTR, w},
};

#[derive(Debug, Clone)]
pub enum HttpError {
    InvalidUrl,
    Transport(String),
    Status(u16),
    TooLarge,
}

impl HttpError {
    pub fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Transport(_) | Self::Status(408 | 500 | 502 | 503 | 504)
        )
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUrl => f.write_str("invalid URL"),
            Self::Transport(msg) => f.write_str(msg),
            Self::Status(code) => write!(f, "HTTP {code}"),
            Self::TooLarge => f.write_str("response too large"),
        }
    }
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }

    fn numeric_header(&self, flag: u32) -> Option<u32> {
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        unsafe {
            WinHttpQueryHeaders(
                self.0,
                flag | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&mut value as *mut u32).cast()),
                &mut size,
                null_mut(),
            )
            .ok()?;
        }
        Some(value)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn request(
    method: &str,
    raw_url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
    timeout: Duration,
    max_bytes: usize,
    allow_redirects: bool,
) -> Result<Vec<u8>, HttpError> {
    let parsed = Url::parse(raw_url).map_err(|_| HttpError::InvalidUrl)?;
    let secure = match parsed.scheme() {
        "https" => true,
        "http" => false,
        _ => return Err(HttpError::InvalidUrl),
    };
    let host = parsed.host_str().ok_or(HttpError::InvalidUrl)?;
    let port = parsed.port_or_known_default().ok_or(HttpError::InvalidUrl)?;
    let mut path = parsed.path().to_owned();
    if let Some(query) = parsed.query() {
        path.push('?');
        path.push_str(query);
    }

    let ms = timeout.as_millis().clamp(500, 60_000) as i32;
    let session = Handle::new(unsafe {
        WinHttpOpen(
            w!("Lumi/0.1.0 (Windows)"),
            if lumi_core::proxy::follow_system() {
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_ACCESS_TYPE_NO_PROXY
            },
            None,
            None,
            0,
        )
    })
    .ok_or_else(|| HttpError::Transport("WinHttpOpen failed".into()))?;
    unsafe { WinHttpSetTimeouts(session.0, ms, ms, ms, ms) }
        .map_err(|e| HttpError::Transport(e.to_string()))?;

    let host_w = wide(host);
    let conn = Handle::new(unsafe { WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), port, 0) })
        .ok_or_else(|| HttpError::Transport("WinHttpConnect failed".into()))?;

    let method_w = wide(method);
    let path_w = wide(&path);
    let flags = if secure {
        WINHTTP_FLAG_SECURE
    } else {
        WINHTTP_OPEN_REQUEST_FLAGS(0)
    };
    let req = Handle::new(unsafe {
        WinHttpOpenRequest(
            conn.0,
            PCWSTR(method_w.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            None,
            PCWSTR::null(),
            null(),
            flags,
        )
    })
    .ok_or_else(|| HttpError::Transport("WinHttpOpenRequest failed".into()))?;

    if !allow_redirects {
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        let _ = unsafe {
            WinHttpSetOption(
                Some(req.0),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&policy.to_ne_bytes()),
            )
        };
    }

    if !headers.is_empty() {
        let mut block = String::new();
        for (name, value) in headers {
            block.push_str(name);
            block.push_str(": ");
            block.push_str(value);
            block.push_str("\r\n");
        }
        let header_w: Vec<u16> = block.encode_utf16().collect();
        unsafe {
            WinHttpAddRequestHeaders(
                req.0,
                &header_w,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
        }
        .map_err(|e| HttpError::Transport(e.to_string()))?;
    }

    let payload = body.unwrap_or(&[]);
    let total_len = u32::try_from(payload.len()).map_err(|_| HttpError::TooLarge)?;
    unsafe {
        WinHttpSendRequest(
            req.0,
            None,
            if payload.is_empty() {
                None
            } else {
                Some(payload.as_ptr().cast())
            },
            total_len,
            total_len,
            0,
        )
    }
    .map_err(|e| HttpError::Transport(e.to_string()))?;

    unsafe { WinHttpReceiveResponse(req.0, null_mut()) }
        .map_err(|e| HttpError::Transport(e.to_string()))?;

    let status = req
        .numeric_header(WINHTTP_QUERY_STATUS_CODE)
        .ok_or_else(|| HttpError::Transport("missing HTTP status".into()))? as u16;
    if !(200..300).contains(&status) {
        return Err(HttpError::Status(status));
    }

    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
        }
        .map_err(|e| HttpError::Transport(e.to_string()))?;
        if read == 0 {
            break;
        }
        if out.len().saturating_add(read as usize) > max_bytes {
            return Err(HttpError::TooLarge);
        }
        out.extend_from_slice(&buf[..read as usize]);
    }
    Ok(out)
}

pub fn get_bytes(
    url: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
    max_bytes: usize,
    allow_redirects: bool,
) -> Result<Vec<u8>, HttpError> {
    request("GET", url, headers, None, timeout, max_bytes, allow_redirects)
}

pub fn get_json(
    url: &str,
    referer: &str,
    timeout: Duration,
    max_bytes: usize,
    retry_once: bool,
) -> Result<serde_json::Value, HttpError> {
    let mut hdrs = vec![("Accept", "application/json")];
    if !referer.is_empty() {
        hdrs.push(("Referer", referer));
    }
    let mut res = get_bytes(url, &hdrs, timeout, max_bytes, true);
    if retry_once && res.as_ref().is_err_and(HttpError::retryable) {
        std::thread::sleep(Duration::from_millis(200));
        res = get_bytes(url, &hdrs, timeout, max_bytes, true);
    }
    let bytes = res?;
    serde_json::from_slice(&bytes).map_err(|e| HttpError::Transport(e.to_string()))
}

pub fn post_json(
    url: &str,
    extra_headers: &[(&str, &str)],
    body: &str,
    timeout: Duration,
    max_bytes: usize,
) -> Result<serde_json::Value, HttpError> {
    let mut headers = Vec::with_capacity(extra_headers.len() + 2);
    headers.push(("Content-Type", "application/json"));
    headers.push(("Accept", "application/json"));
    headers.extend_from_slice(extra_headers);
    let bytes = request(
        "POST",
        url,
        &headers,
        Some(body.as_bytes()),
        timeout,
        max_bytes,
        false,
    )?;
    serde_json::from_slice(&bytes).map_err(|e| HttpError::Transport(e.to_string()))
}

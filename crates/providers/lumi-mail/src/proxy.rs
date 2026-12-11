use std::{
    io::{self, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RegGetValueW, RRF_RT_REG_DWORD, RRF_RT_REG_SZ},
    core::{PCWSTR, w},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_HEADER_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyEndpoint {
    pub host: String,
    pub port: u16,
}

/// Read the Windows manual HTTP proxy from HKCU Internet Settings.
pub fn system_http_proxy() -> Option<ProxyEndpoint> {
    let subkey = w!(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings");
    let enabled = read_reg_dword(subkey, w!("ProxyEnable")).unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server = read_reg_sz(subkey, w!("ProxyServer"))?;
    parse_proxy_server(&server)
}

fn read_reg_dword(subkey: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut data as *mut u32).cast()),
            Some(&mut size),
        )
    };
    (status.0 == 0).then_some(data)
}

fn read_reg_sz(subkey: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut size: u32 = 0;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.0 != 0 || size < 2 {
        return None;
    }
    let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let len = buffer.iter().position(|&ch| ch == 0).unwrap_or(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..len]);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn parse_proxy_server(raw: &str) -> Option<ProxyEndpoint> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Windows ProxyServer can be "127.0.0.1:7890" or "http=127.0.0.1:7890;https=127.0.0.1:7890;socks=..."
    let candidate = if trimmed.contains('=') {
        let mut https_val = None;
        let mut http_val = None;
        for part in trimmed.split(';') {
            let Some((scheme, addr)) = part.trim().split_once('=') else {
                continue;
            };
            let scheme = scheme.trim();
            let addr = addr.trim();
            if scheme.eq_ignore_ascii_case("https") && !addr.is_empty() {
                https_val = Some(addr);
            } else if scheme.eq_ignore_ascii_case("http") && !addr.is_empty() {
                http_val = Some(addr);
            }
        }
        https_val.or(http_val)?
    } else {
        trimmed
    };

    let without_scheme = if let Some((scheme, rest)) = candidate.split_once("://") {
        if !scheme.eq_ignore_ascii_case("http") {
            return None;
        }
        rest
    } else {
        candidate
    };
    // Reject credentials or non-root paths.
    if without_scheme.contains('@') {
        return None;
    }
    let host_port = without_scheme.trim_end_matches('/');
    if host_port.contains('/') {
        return None;
    }
    parse_host_port(host_port)
}

fn parse_host_port(text: &str) -> Option<ProxyEndpoint> {
    let (host, port_str) = if let Some(rest) = text.strip_prefix('[') {
        let (h, p) = rest.split_once("]:")?;
        (h, p)
    } else {
        text.rsplit_once(':')?
    };
    let host = host.trim();
    let port: u16 = port_str.trim().parse().ok()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some(ProxyEndpoint {
        host: host.to_owned(),
        port,
    })
}

/// Establish a TCP stream tunneled through the Windows manual HTTP proxy using HTTP CONNECT.
pub fn connect_via_system_proxy(
    target_host: &str,
    target_port: u16,
    stopped: &AtomicBool,
) -> io::Result<TcpStream> {
    let proxy = system_http_proxy().ok_or_else(|| {
        io::Error::other("未检测到已启用的 Windows 手动 HTTP 代理，请在系统代理设置中开启或切回直连")
    })?;
    connect_via_http_proxy(&proxy, target_host, target_port, stopped)
}

pub(crate) fn connect_via_http_proxy(
    proxy: &ProxyEndpoint,
    target_host: &str,
    target_port: u16,
    stopped: &AtomicBool,
) -> io::Result<TcpStream> {
    let addrs: Vec<_> = (proxy.host.as_str(), proxy.port)
        .to_socket_addrs()
        .map_err(|_| io::Error::other(format!("无法解析系统代理地址 {}:{}", proxy.host, proxy.port)))?
        .take(4)
        .collect();
    if addrs.is_empty() {
        return Err(io::Error::other("系统代理地址无可用解析结果"));
    }

    let per_addr_timeout = CONNECT_TIMEOUT
        .checked_div(addrs.len() as u32)
        .unwrap_or(CONNECT_TIMEOUT)
        .max(Duration::from_secs(2));
    let mut stream = None;
    for addr in addrs {
        if stopped.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "连接已取消"));
        }
        if let Ok(conn) = TcpStream::connect_timeout(&addr, per_addr_timeout) {
            stream = Some(conn);
            break;
        }
    }
    let mut stream = stream.ok_or_else(|| {
        io::Error::other(format!(
            "无法连接系统代理 {}:{}，请确认代理客户端已运行",
            proxy.host, proxy.port
        ))
    })?;

    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;

    let authority = if target_host.contains(':') && !target_host.starts_with('[') {
        format!("[{target_host}]:{target_port}")
    } else {
        format!("{target_host}:{target_port}")
    };
    let req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).map_err(|_| {
        io::Error::other("向系统代理发送 CONNECT 握手请求失败")
    })?;
    stream.flush()?;

    // Read response byte-by-byte until \r\n\r\n so we never over-read TLS bytes.
    let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
    loop {
        let header = read_http_header(&mut stream, deadline, stopped)?;
        let first_line = header.split("\r\n").next().unwrap_or_default();
        let status_code = parse_http_status(first_line).ok_or_else(|| {
            io::Error::other("系统代理返回了无效的 HTTP 握手响应")
        })?;
        if (100..200).contains(&status_code) {
            continue;
        }
        if (200..300).contains(&status_code) {
            return Ok(stream);
        }
        if status_code == 407 {
            return Err(io::Error::other("系统代理要求身份验证（407），暂不支持带认证的代理"));
        }
        return Err(io::Error::other(format!(
            "系统代理拒绝建立隧道（HTTP {status_code}）"
        )));
    }
}

fn read_http_header(
    stream: &mut TcpStream,
    deadline: Instant,
    stopped: &AtomicBool,
) -> io::Result<String> {
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while buf.len() < MAX_HEADER_BYTES {
        if stopped.load(Ordering::Acquire) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "连接已取消"));
        }
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "系统代理握手超时"));
        };
        let _ = stream.set_read_timeout(Some(remaining.min(Duration::from_secs(2))));
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "系统代理在握手完成前关闭了连接",
                ));
            }
            Ok(_) => {
                buf.push(byte[0]);
                if buf.ends_with(b"\r\n\r\n") {
                    return Ok(String::from_utf8_lossy(&buf).into_owned());
                }
            }
            Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                continue;
            }
            Err(_) => {
                return Err(io::Error::other("读取系统代理握手响应失败"));
            }
        }
    }
    Err(io::Error::other("系统代理响应头过大"))
}

fn parse_http_status(status_line: &str) -> Option<u16> {
    let mut parts = status_line.split_ascii_whitespace();
    let version = parts.next()?;
    if !version.starts_with("HTTP/") {
        return None;
    }
    parts.next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_proxy_formats() {
        assert_eq!(
            parse_proxy_server("127.0.0.1:7890"),
            Some(ProxyEndpoint { host: "127.0.0.1".into(), port: 7890 })
        );
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080"),
            Some(ProxyEndpoint { host: "127.0.0.1".into(), port: 8443 })
        );
        assert_eq!(
            parse_proxy_server("http://127.0.0.1:7897/"),
            Some(ProxyEndpoint { host: "127.0.0.1".into(), port: 7897 })
        );
        assert_eq!(parse_proxy_server("socks5://127.0.0.1:1080"), None);
        assert_eq!(parse_proxy_server("http://user:pass@127.0.0.1:7890"), None);
    }
}

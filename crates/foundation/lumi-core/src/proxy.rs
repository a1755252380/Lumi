//! Lumi 共用代理策略。主程序和设置中心分别在初始化与配置更新时同步开关。
//! 后台请求按需读取当前用户的代理，避免缓存 Clash 重启前的端口。
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW},
    core::{PCWSTR, w},
};

static FOLLOW_SYSTEM: AtomicBool = AtomicBool::new(true);

pub fn set_follow_system(enabled: bool) {
    FOLLOW_SYSTEM.store(enabled, Ordering::Relaxed);
}

pub fn follow_system() -> bool {
    FOLLOW_SYSTEM.load(Ordering::Relaxed)
}

pub fn http_proxy_url() -> Option<String> {
    follow_system()
        .then(system_http_proxy)
        .flatten()
        .map(|ep| ep.url())
}

impl ProxyEndpoint {
    pub fn url(&self) -> String {
        if self.host.contains(':') {
            format!("http://[{}]:{}", self.host, self.port)
        } else {
            format!("http://{}:{}", self.host, self.port)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyEndpoint {
    pub host: String,
    pub port: u16,
}

/// 读取 Windows 当前用户启用的手动 HTTP 代理。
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
    // SAFETY: 输出指向独立的 DWORD，长度与给定缓冲区一致。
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
    // SAFETY: 首次只查询字节数，不传输出缓冲区。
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
    // SAFETY: 按字节数向上取整分配 UTF-16 缓冲区，值变长时由系统返回错误。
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
    let len = buffer
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..len]);
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(crate) fn parse_proxy_server(raw: &str) -> Option<ProxyEndpoint> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Windows 允许共用地址或按协议配置端口。外部服务主要使用 HTTPS。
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
    // 不向子进程传播凭据或带路径的地址。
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
    if host.is_empty()
        || host.contains(['?', '#', '\\'])
        || host.chars().any(char::is_whitespace)
        || port == 0
    {
        return None;
    }
    Some(ProxyEndpoint {
        host: host.to_owned(),
        port,
    })
}

/// 只为本次启动构建 Unicode 环境块，避免修改多线程宿主的环境变量。
/// 覆盖继承的旧代理，防止插件在系统代理关闭后仍连接旧端口。
pub fn child_environment(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> Vec<u16> {
    environment_block(vars, http_proxy_url())
}

/// Rust Command 与 Win32 子进程使用同一组代理变量。
pub fn configure_command(command: &mut std::process::Command) {
    for key in KEYS {
        command.env_remove(key);
    }
    command.envs(proxy_vars(http_proxy_url()));
}

const KEYS: [&str; 4] = ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY"];

fn proxy_vars(url: Option<String>) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut vars = Vec::new();
    if let Some(url) = url {
        for key in &KEYS[..3] {
            vars.push(((*key).into(), url.as_str().into()));
        }
        vars.push(("NO_PROXY".into(), "localhost,127.0.0.1,::1".into()));
    }
    vars
}

fn environment_block(
    vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    proxy: Option<String>,
) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut vars: Vec<_> = vars
        .filter(|(key, _)| !KEYS.iter().any(|name| key.eq_ignore_ascii_case(name)))
        .collect();
    vars.extend(proxy_vars(proxy));
    vars.sort_by_cached_key(|(key, _)| key.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (key, value) in vars {
        block.extend(key.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    block
}

#[test]
fn child_proxy_replaces_inherited_values_without_changing_other_keys() {
    let vars = || {
        [
            ("https_proxy".into(), "old".into()),
            ("Path".into(), "目录".into()),
        ]
        .into_iter()
    };
    let block = environment_block(vars(), Some("http://127.0.0.1:7897".into()));
    let text = String::from_utf16(&block).unwrap();
    assert!(text.ends_with("\0\0"));
    assert!(!text.contains("old"));
    assert!(text.contains("HTTPS_PROXY=http://127.0.0.1:7897\0"));
    assert!(text.contains("Path=目录\0"));
    let direct = environment_block(vars(), None);
    assert_eq!(String::from_utf16(&direct).unwrap(), "Path=目录\0\0");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_saved_proxy_mode() {
        let mut general: crate::config::General = toml::from_str("autostart = true").unwrap();
        assert!(general.follow_system_proxy);
        general.follow_system_proxy = false;
        let saved = toml::to_string(&general).unwrap();
        assert!(
            !toml::from_str::<crate::config::General>(&saved)
                .unwrap()
                .follow_system_proxy
        );
        assert_eq!(
            parse_proxy_server("[::1]:7897").unwrap().url(),
            "http://[::1]:7897"
        );
    }

    #[test]
    fn parses_windows_proxy_formats() {
        assert_eq!(
            parse_proxy_server("127.0.0.1:7890"),
            Some(ProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 7890
            })
        );
        assert_eq!(
            parse_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:8443;socks=127.0.0.1:1080"),
            Some(ProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 8443
            })
        );
        assert_eq!(
            parse_proxy_server("http://127.0.0.1:7897/"),
            Some(ProxyEndpoint {
                host: "127.0.0.1".into(),
                port: 7897
            })
        );
        assert_eq!(parse_proxy_server("socks5://127.0.0.1:1080"), None);
        assert_eq!(parse_proxy_server("http://user:pass@127.0.0.1:7890"), None);
    }
}

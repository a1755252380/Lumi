//! 仅输出本地文案与白名单错误码。渠道可能在任意字段回显密钥、地址或提示词。
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) struct Failure {
    pub message: String,
    wait: Option<u64>,
    stage: &'static str,
}

impl Failure {
    pub(super) fn prevent_retry(&mut self) {
        self.wait = None;
    }
    pub(super) fn for_test(mut self) -> Self {
        self.message = format!("{}\n{}", self.stage, self.message);
        self
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            wait: None,
            stage: "测试未完成",
        }
    }
}
impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

pub(super) fn network(code: u32) -> Failure {
    let reason = match code {
        12002 => "请求超时，请检查网络或稍后重试",
        12007 => "DNS 解析失败，请检查域名和网络",
        12005 | 12006 | 12018 => "接口地址无效，请检查 Base URL",
        12037 | 12038 | 12044 | 12045 | 12057 | 12157 | 12169 | 12170 | 12175 => {
            "TLS 连接失败，请检查证书与系统时间"
        }
        12166 | 12167 | 12178 | 12180 => "代理配置失败，请检查系统代理",
        12029 => "无法连接，请检查服务地址、端口和代理",
        12030 => "连接中断，请检查网络和代理",
        _ => "网络请求失败，请检查网络与代理",
    };
    Failure {
        message: format!("{reason}（WinHTTP {code}）"),
        wait: None,
        stage: "网络连接失败 · 未验证鉴权和模型",
    }
}

pub(super) fn http(host: &str, status: u32, body: &str, retry: Option<u64>) -> Failure {
    let json = serde_json::from_str::<Value>(body).unwrap_or_default();
    let err = json.get("error").unwrap_or(&json);
    let zhipu = host.eq_ignore_ascii_case("open.bigmodel.cn");
    let mut code = String::new();
    let mut reason = None;
    let mut transient = false;
    for value in [
        &err["code"],
        &err["type"],
        &err["Code"],
        &err["status"],
        &json["Code"],
        &json["code"],
    ] {
        let raw = match value {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            _ => continue,
        };
        let label = match raw.to_ascii_lowercase().as_str() {
            "1113" if zhipu => "账户欠费，请检查余额",
            "1302" if zhipu => {
                transient = true;
                "请求过快，请降低频率"
            }
            "1305" if zhipu => {
                transient = true;
                "模型繁忙，请稍后重试或切换模型"
            }
            "1308" | "1310" | "1316" | "1317" | "1318" if zhipu => {
                "已达到使用上限，请检查额度重置时间"
            }
            "1309" | "1314" if zhipu => "套餐已失效，请检查订阅",
            "1311" | "1315" if zhipu => "套餐或密钥不支持此模型，请检查权限",
            "1313" if zhipu => "账户使用受限，请检查平台限制",
            "insufficient_quota"
            | "quota_exceeded"
            | "billing_hard_limit_reached"
            | "allocationquota.freetieronly" => "额度已用尽，请检查用量和计费设置",
            "insufficient_balance" | "arrearage" | "accountoverdueerror" => "余额不足，请检查账户",
            "rate_limit_exceeded"
            | "rate_limit_error"
            | "throttling.ratequota"
            | "requestbursttoofast"
            | "requestlimitexceeded" => {
                transient = true;
                "请求过快，请降低频率"
            }
            "overloaded_error" | "server_overloaded" | "serveroverloaded" => {
                transient = true;
                "模型繁忙，请稍后重试"
            }
            "model_not_found" | "invalidendpointormodel.notfound" | "not_found" => {
                "模型或接口不可用，请核对地址、模型和权限"
            }
            "invalid_api_key" | "invalidapikey" | "authentication_error" | "unauthenticated" => {
                "鉴权失败，请检查密钥"
            }
            "permission_denied" | "permission_error" | "accessdenied" => "权限不足，请检查模型授权",
            "modelaccounttpmratelimitexceeded" | "modelaccountrpmratelimitexceeded" => {
                "模型速率配额已满，请降低用量或申请扩容"
            }
            "context_length_exceeded" => "上下文过长，请缩短输入",
            "resource_exhausted" => "速率或额度受限，请查看渠道用量",
            _ => continue,
        };
        code = format!(" · {raw}");
        reason = Some(label);
        break;
    }
    // 自定义中转的未知错误只提取语义，绝不拼接原始响应。
    let msg = err["message"]
        .as_str()
        .or_else(|| err["Message"].as_str())
        .or_else(|| err.as_str())
        .or_else(|| json["message"].as_str())
        .or_else(|| json["Message"].as_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|s| msg.contains(s));
    let label = reason.unwrap_or_else(|| match status {
        401 => "鉴权失败，请检查密钥",
        403 => "访问被拒绝，请检查模型权限和地区限制",
        404 | 405 => "接口或模型不存在，请检查地址和模型名称",
        407 => "代理鉴权失败，请检查系统代理",
        408 | 504 => "服务响应超时，请稍后重试",
        402 => "请检查账户余额与计费状态",
        429 if has(&["insufficient balance", "余额不足", "欠费"]) => "余额不足，请检查账户",
        429 if has(&[
            "insufficient_quota",
            "exceeded your current quota",
            "额度用尽",
            "使用上限",
        ]) =>
        {
            "已达到额度上限，请查看渠道用量"
        }
        429 if has(&["overloaded", "繁忙", "访问量过大"]) => "模型繁忙，请稍后重试",
        429 if has(&["rate limit", "频率", "并发"]) => "请求过快，请降低频率",
        429 => "请求受限，请检查频率和额度",
        400 | 422 => "请求参数无效，请检查渠道和模型设置",
        500..=599 => "渠道服务异常，请稍后重试",
        _ => "渠道返回错误，请检查接口配置",
    });
    let delay = retry
        .map(|n| format!(" · {n} 秒后再试"))
        .unwrap_or_default();
    Failure {
        stage: match status {
            401 => "接口已响应 · 鉴权失败",
            403 => "接口已响应 · 访问受限",
            429 => "接口已响应 · 推理受限",
            407 => "代理已响应 · 未验证模型",
            _ => "接口已响应 · 推理失败",
        },
        message: format!("{label}（HTTP {status}{code}{delay}）"),
        wait: (status == 429 && transient).then_some(retry.unwrap_or(1).max(1)),
    }
}

/// 每次调用闭包都必须重新申请用量。长等待交还用户，避免工作线程长期占用。
pub(super) fn run<T>(
    timeout: i32,
    mut attempt: impl FnMut(i32) -> Result<T, Failure>,
) -> Result<T, String> {
    let start = Instant::now();
    let first = match attempt(timeout) {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let Some(seconds) = first.wait.filter(|s| *s <= 3) else {
        return Err(first.message);
    };
    let budget = Duration::from_millis(timeout.max(0) as u64);
    let delay = Duration::from_secs(seconds);
    if start.elapsed() + delay + Duration::from_millis(500) >= budget {
        return Err(first.message);
    }
    std::thread::sleep(delay);
    let left = budget.saturating_sub(start.elapsed()).as_millis() as i32;
    if left < 500 {
        return Err(first.message);
    }
    attempt(left).map_err(|e| format!("{}，已重试一次", e.message))
}

#[cfg(not(test))]
pub(super) fn log(failure: &Failure, post: bool) {
    use std::{fs, io::Write, time::SystemTime};
    let dir = crate::config::AppConfig::data_dir().join("diagnostics");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("ai.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() >= 128 * 1024)
        && fs::rename(&path, dir.join("ai.previous.log")).is_err()
    {
        return;
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let ts = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let stage = if post { "POST" } else { "GET" };
        let _ = writeln!(file, "{ts} {stage} {}", failure.message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BUBBLE_AI_PRESETS;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    #[test]
    fn preset_endpoints_and_custom_paths() {
        for preset in BUBBLE_AI_PRESETS {
            let url = if preset.base_url.is_empty() {
                "https://example.org/v1/chat/completions"
            } else {
                preset.base_url
            };
            for suffix in ["/models", "/chat/completions"] {
                let (_, host, _, path) = super::super::parse_endpoint_for(url, suffix).unwrap();
                assert!(path.ends_with(suffix));
                assert_eq!(path.matches(suffix).count(), 1);
                let err = http(
                    &host,
                    429,
                    r#"{"error":{"message":"Bearer private","code":"sk-private"}}"#,
                    None,
                );
                assert!(err.message.contains("HTTP 429"));
                assert!(!err.message.contains("private"));
                assert_eq!(err.wait, None);
            }
        }
        for bad in [
            "https://:42",
            "https://host:65536",
            "https://key@host",
            "http://host:bad",
            "bad",
        ] {
            assert!(super::super::parse_endpoint_for(bad, "/models").is_err());
        }
    }

    #[test]
    fn provider_codes_are_scoped_and_safe() {
        for (body, status, text, wait) in [
            (r#"{"error":{"code":1305}}"#, 429, "模型繁忙", Some(1)),
            (r#"{"error":{"code":"1302"}}"#, 429, "请求过快", Some(1)),
            (r#"{"error":{"code":1308}}"#, 429, "使用上限", None),
            (r#"{"error":{"code":1311}}"#, 429, "权限", None),
            (r#"{"error":{"code":1113}}"#, 429, "欠费", None),
            (
                r#"{"error":{"type":"insufficient_quota"}}"#,
                429,
                "额度",
                None,
            ),
            (
                r#"{"error":{"status":"RESOURCE_EXHAUSTED"}}"#,
                429,
                "额度",
                None,
            ),
            (r#"{"Code":"InvalidApiKey"}"#, 401, "鉴权", None),
            (r#"{"code":"rate_limit_exceeded"}"#, 200, "频率", None),
            ("<html>private</html>", 407, "代理", None),
        ] {
            let err = http("open.bigmodel.cn", status, body, None);
            assert!(err.message.contains(text), "{err:?}");
            assert_eq!(err.wait, wait);
            assert!(!err.message.contains("private"));
        }
        assert_eq!(http("other", 429, r#"{"code":1305}"#, None).wait, None);
        for (code, reason) in [
            (12002, "超时"),
            (12007, "DNS"),
            (12175, "TLS"),
            (12180, "代理"),
        ] {
            let e = network(code).for_test();
            assert!(e.message.contains(reason));
            assert!(e.wait.is_none());
        }
    }

    #[test]
    fn retry_budget_and_terminal_failures() {
        for (status, wait, budget) in [
            (401, 1, 3000),
            (429, 10, 30000),
            (429, 1, 1200),
            (500, 1, 3000),
        ] {
            let mut calls = 0;
            let _: Result<(), _> = run(budget, |_| {
                calls += 1;
                Err(http(
                    "example",
                    status,
                    r#"{"error":{"code":"rate_limit_exceeded"}}"#,
                    Some(wait),
                ))
            });
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn real_winhttp_uses_retry_after_and_limits_attempts() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for delay in [1, 9] {
                let (mut socket, _) = listener.accept().unwrap();
                for line in BufReader::new(&socket).lines() {
                    if line.unwrap().is_empty() {
                        break;
                    }
                }
                let body = r#"{"error":{"code":"rate_limit_exceeded","message":"sk-private"}}"#;
                write!(socket,"HTTP/1.1 429 Too Many Requests\r\nRetry-After: {delay}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
        });
        let mut calls = 0;
        let err = run(6000, |left| {
            calls += 1;
            super::super::request_once(&url, "/models", "fake", None, left)
        })
        .unwrap_err();
        assert_eq!(calls, 2);
        assert!(
            err.contains("9 秒") && err.contains("已重试一次") && !err.contains("private"),
            "{err}"
        );
        server.join().unwrap();
    }
}

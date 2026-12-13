use std::{
    collections::HashMap,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};

use lumi_core::{
    config::{AppConfig, MailAccount},
    secrets,
};
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use reqwest::blocking::{Client, Response};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use url::Url;

use super::{Entry, Inbox, MessageBody, MessageId};
use crate::{local_state, mime, otp};

const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const SCOPE: &str = "https://www.googleapis.com/auth/gmail.readonly";

struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

fn token_cache() -> &'static Mutex<HashMap<String, CachedToken>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedToken>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Deserialize)]
struct DesktopConfig {
    installed: OAuthClient,
}

#[derive(Deserialize)]
pub(super) struct OAuthClient {
    client_id: String,
    client_secret: String,
}

#[derive(Deserialize)]
struct Token {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
    refresh_token: Option<String>,
}

fn config_path() -> io::Result<PathBuf> {
    Ok(AppConfig::path()?.with_file_name("gmail-oauth.json"))
}

fn read_config(path: &Path) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("Google OAuth 配置文件过大"));
    }
    Ok(bytes)
}

fn parse_config(bytes: &[u8]) -> io::Result<OAuthClient> {
    let config: DesktopConfig = serde_json::from_slice(bytes)
        .map_err(|_| io::Error::other("请选择 Google OAuth 桌面客户端 JSON 文件"))?;
    if config.installed.client_id.trim().is_empty()
        || config.installed.client_secret.trim().is_empty()
    {
        return Err(io::Error::other("Google OAuth 客户端配置缺少必要字段"));
    }
    Ok(config.installed)
}

pub(super) fn import_config(source: &Path) -> io::Result<()> {
    let bytes = read_config(source)?;
    parse_config(&bytes)?;
    AppConfig::atomic_write(&config_path()?, &bytes)
}

pub(super) fn config() -> io::Result<OAuthClient> {
    let path = config_path()?;
    let bytes = read_config(&path).map_err(|_| {
        io::Error::other(format!(
            "请先导入 Google OAuth 桌面客户端 JSON（保存位置：{}）",
            path.display()
        ))
    })?;
    parse_config(&bytes)
}

fn client(use_proxy: bool) -> io::Result<Client> {
    static CLIENTS: OnceLock<Mutex<HashMap<bool, Client>>> = OnceLock::new();
    let pool = CLIENTS.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = pool.lock()
        && let Some(cached) = guard.get(&use_proxy)
    {
        return Ok(cached.clone());
    }
    let mut builder = Client::builder()
        .timeout(Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none());
    if use_proxy {
        if let Some(ep) = crate::proxy::system_http_proxy() {
            let proxy_url = format!("http://{}:{}", ep.host, ep.port);
            if let Ok(proxy) = reqwest::Proxy::all(&proxy_url) {
                builder = builder.proxy(proxy);
            }
        }
    }
    let built = builder
        .build()
        .map_err(|_| io::Error::other("无法启动 Gmail 网络客户端"))?;
    if let Ok(mut guard) = pool.lock() {
        guard.insert(use_proxy, built.clone());
    }
    Ok(built)
}

fn response<T: serde::de::DeserializeOwned>(
    response: reqwest::Result<Response>,
    max_bytes: u64,
) -> io::Result<T> {
    let response = response.map_err(|_| io::Error::other("无法连接 Google，请检查网络或代理设置"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(io::Error::other(format!(
            "Google 请求失败（HTTP {status}），请检查授权或重新连接"
        )));
    }
    let mut body = Vec::new();
    response.take(max_bytes + 1).read_to_end(&mut body)?;
    if body.len() as u64 > max_bytes {
        return Err(io::Error::other("邮件超过预览大小限制"));
    }
    serde_json::from_slice(&body).map_err(|_| io::Error::other("无法读取 Google 响应"))
}

fn exchange(client: &Client, config: &OAuthClient, fields: &[(&str, &str)]) -> io::Result<Token> {
    let mut form = vec![
        ("client_id", config.client_id.as_str()),
        ("client_secret", config.client_secret.as_str()),
    ];
    form.extend_from_slice(fields);
    response(client.post(TOKEN).form(&form).send(), 64 * 1024)
}

pub(super) fn random() -> io::Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("无法生成随机标识"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn authorize(
    use_proxy: bool,
    open_url: impl FnOnce(&str) -> io::Result<()>,
) -> io::Result<(String, Vec<u8>)> {
    let settings = config()?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    listener.set_nonblocking(true)?;
    let redirect = format!("http://127.0.0.1:{}/oauth", listener.local_addr()?.port());
    let state = random()?;
    let verifier = random()?;
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let mut url = Url::parse("https://accounts.google.com/o/oauth2/v2/auth").unwrap();
    url.query_pairs_mut().extend_pairs([
        ("client_id", settings.client_id.as_str()),
        ("redirect_uri", redirect.as_str()),
        ("response_type", "code"),
        ("scope", SCOPE),
        ("access_type", "offline"),
        ("prompt", "consent select_account"),
        ("state", state.as_str()),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
    ]);
    open_url(url.as_str())?;
    let code = callback(listener, &redirect, &state)?;
    let client = client(use_proxy)?;
    let token = exchange(
        &client,
        &settings,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &redirect),
            ("code_verifier", &verifier),
        ],
    )?;
    let profile: Value = response(
        client
            .get(format!("{API}/profile"))
            .bearer_auth(&token.access_token)
            .send(),
        64 * 1024,
    )?;
    let email = profile["emailAddress"]
        .as_str()
        .filter(|email| !email.is_empty())
        .ok_or_else(|| io::Error::other("Google 没有返回邮箱地址"))?;
    let refresh = token
        .refresh_token
        .ok_or_else(|| io::Error::other("Google 没有返回长期授权，请重新连接"))?;
    Ok((email.into(), refresh.into_bytes()))
}

fn callback(listener: TcpListener, redirect: &str, state: &str) -> io::Result<String> {
    let expected = Url::parse(redirect).map_err(io::Error::other)?;
    let until = Instant::now() + Duration::from_secs(120);
    while Instant::now() < until {
        let (mut stream, _) = match listener.accept() {
            Ok(pair) => pair,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(error) => return Err(error),
        };
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut line = String::new();
        let mut reader = BufReader::new(&mut stream).take(8192);
        if reader.read_line(&mut line).is_err() {
            continue;
        }
        let request = line.split_ascii_whitespace().collect::<Vec<_>>();
        let result = if let ["GET", target, _] = request.as_slice() {
            parse_callback(&expected, target, state)
        } else {
            None
        };
        drop(reader);
        let page = if result.is_some() {
            "Return to Lumi to see the authorization result."
        } else {
            "Invalid callback."
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        if let Some(result) = result {
            return result;
        }
    }
    Err(io::Error::other("Gmail 授权超时，请重试"))
}

fn parse_callback(expected: &Url, target: &str, state: &str) -> Option<io::Result<String>> {
    let url = expected.join(target).ok()?;
    if url.origin() != expected.origin()
        || url.path() != expected.path()
        || url
            .query_pairs()
            .filter(|(key, _)| key == "state")
            .map(|(_, value)| value)
            .collect::<Vec<_>>()
            != [state]
    {
        return None;
    }
    Some(
        url.query_pairs()
            .find(|(key, code)| key == "code" && !code.is_empty())
            .map(|(_, code)| code.into_owned())
            .ok_or_else(|| io::Error::other("Gmail 授权未完成")),
    )
}

struct Session {
    account: MailAccount,
    client: Client,
    access_token: String,
}

impl Session {
    fn login(account: &MailAccount) -> io::Result<Self> {
        let client = client(account.use_proxy)?;
        if let Ok(cache) = token_cache().lock()
            && let Some(cached) = cache.get(&account.credential)
            && Instant::now() < cached.expires_at
        {
            return Ok(Self {
                account: account.clone(),
                client,
                access_token: cached.access_token.clone(),
            });
        }
        let settings = config()?;
        let mut refresh = secrets::read(&account.credential)
            .map_err(|_| io::Error::other("无法读取 Windows 邮箱凭据"))?
            .ok_or_else(|| io::Error::other("Gmail 凭据已移除，请重新连接"))?;
        let token = std::str::from_utf8(&refresh)
            .map_err(io::Error::other)
            .and_then(|refresh| {
                exchange(
                    &client,
                    &settings,
                    &[("grant_type", "refresh_token"), ("refresh_token", refresh)],
                )
            });
        refresh.fill(0);
        let token = token?;
        if let Some(new) = token.refresh_token {
            secrets::write(&account.credential, new.as_bytes())
                .map_err(|_| io::Error::other("无法更新 Gmail 凭据"))?;
        }
        let ttl = token.expires_in.unwrap_or(3600).saturating_sub(120).max(60);
        if let Ok(mut cache) = token_cache().lock() {
            cache.insert(
                account.credential.clone(),
                CachedToken {
                    access_token: token.access_token.clone(),
                    expires_at: Instant::now() + Duration::from_secs(ttl),
                },
            );
        }
        Ok(Self {
            account: account.clone(),
            client,
            access_token: token.access_token,
        })
    }

    fn get(&self, path: &str, query: &[(&str, &str)], limit: u64) -> io::Result<Value> {
        let res = self
            .client
            .get(format!("{API}/{path}"))
            .bearer_auth(&self.access_token)
            .query(query)
            .send();
        // 若缓存的 access_token 提前失效（HTTP 401），自动清缓存并刷新重试一次
        if let Ok(ref r) = res
            && r.status().as_u16() == 401
        {
            invalidate_token(&self.account.credential);
            let refreshed = Self::login(&self.account)?;
            return response(
                refreshed
                    .client
                    .get(format!("{API}/{path}"))
                    .bearer_auth(&refreshed.access_token)
                    .query(query)
                    .send(),
                limit,
            );
        }
        response(res, limit)
    }

    fn message(&self, id: &str, query: &[(&str, &str)], limit: u64) -> io::Result<Value> {
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(io::Error::other("Gmail 邮件标识无效"));
        }
        self.get(&format!("messages/{id}"), query, limit)
    }
}

pub(super) fn invalidate_token(credential: &str) {
    if let Ok(mut cache) = token_cache().lock() {
        cache.remove(credential);
    }
}

pub(super) fn test(account: &MailAccount) -> io::Result<()> {
    let session = Session::login(account)?;
    let _ = session.get("profile", &[], 64 * 1024)?;
    Ok(())
}

pub(crate) fn unseen_ids(account: &MailAccount, limit: u32) -> io::Result<Vec<String>> {
    let session = Session::login(account)?;
    let results = session.get(
        "messages",
        &[
            ("labelIds", "INBOX"),
            ("q", "is:unread"),
            ("maxResults", &limit.to_string()),
        ],
        128 * 1024,
    )?;
    let ids = results["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry["id"].as_str().map(str::to_owned))
        .collect();
    Ok(ids)
}

pub(crate) fn fetch_raw(account: &MailAccount, id: &str) -> io::Result<Vec<u8>> {
    let session = Session::login(account)?;
    let message = session.message(id, &[("format", "raw")], 4 * 1024 * 1024)?;
    let raw = message["raw"]
        .as_str()
        .ok_or_else(|| io::Error::other("Gmail 没有返回邮件正文"))?;
    URL_SAFE_NO_PAD
        .decode(raw)
        .or_else(|_| URL_SAFE.decode(raw))
        .map_err(io::Error::other)
}

pub(super) fn list(account: &MailAccount, limit: u32) -> io::Result<Inbox> {
    let session = Session::login(account)?;
    let label = session.get("labels/INBOX", &[], 64 * 1024)?;
    let server_unread = label["messagesUnread"]
        .as_u64()
        .and_then(|count| u32::try_from(count).ok())
        .unwrap_or(0);
    let results = session.get(
        "messages",
        &[("labelIds", "INBOX"), ("maxResults", &limit.to_string())],
        128 * 1024,
    )?;
    let local = local_state::load();
    let entries: Vec<Entry> = results["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let id = entry["id"]
                .as_str()
                .ok_or_else(|| io::Error::other("Gmail 没有返回邮件标识"))?;
            let message = session.message(
                id,
                &[
                    ("format", "metadata"),
                    ("metadataHeaders", "From"),
                    ("metadataHeaders", "Subject"),
                    ("metadataHeaders", "Date"),
                ],
                128 * 1024,
            )?;
            let header = |name: &str| {
                message["payload"]["headers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|header| {
                        header["name"]
                            .as_str()
                            .filter(|key| key.eq_ignore_ascii_case(name))?;
                        header["value"].as_str()
                    })
                    .unwrap_or_default()
            };
            let decoded = mime::decode(
                format!(
                    "From: {}\r\nSubject: {}\r\nDate: {}\r\n\r\n",
                    header("From"),
                    header("Subject"),
                    header("Date"),
                )
                .as_bytes(),
            );
            let server_seen = !message["labelIds"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|l| l.as_str() == Some("UNREAD"));
            let state_key = local_state::entry_key(account, &format!("gmail:{id}"));
            let seen = local.effective_seen(&state_key, server_seen);
            let trashed = local.is_trashed(&state_key);
            let snippet = message["snippet"].as_str().unwrap_or_default();
            let otp_hint = otp::extract(&decoded.subject, snippet)
                .or_else(|| super::cached_otp_hint(&state_key));
            Ok(Entry {
                subject: decoded.subject,
                sender: decoded.sender,
                date: decoded.date,
                seen,
                trashed,
                otp_hint,
                state_key,
                id: MessageId::Gmail(id.into()),
            })
        })
        .collect::<io::Result<_>>()?;
    let unread = entries
        .iter()
        .filter(|e| !e.trashed && !e.seen)
        .count() as u32;
    Ok(Inbox {
        unread: unread.max(server_unread.min(unread)),
        entries,
    })
}

pub(super) fn body(account: &MailAccount, id: &str) -> io::Result<MessageBody> {
    let bytes = fetch_raw(account, id)?;
    let decoded = mime::decode(&bytes);
    let otp_match = otp::extract_detailed(
        &decoded.subject,
        &decoded.text,
        (!decoded.html.is_empty()).then_some(decoded.html.as_str()),
    );
    Ok(MessageBody {
        text: decoded.text,
        links: decoded.links,
        images: decoded.images,
        otp_code: otp_match.as_ref().map(|m| m.code.clone()),
        explicit_ttl_secs: otp_match.and_then(|m| m.explicit_ttl_secs),
        truncated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_desktop_oauth_config_and_rejects_web_or_empty_credentials() {
        let desktop = br#"{"installed":{"client_id":"test-client","client_secret":"test-value"}}"#;
        assert_eq!(parse_config(desktop).unwrap().client_id, "test-client");
        assert!(
            parse_config(br#"{"web":{"client_id":"test-client","client_secret":"test-value"}}"#)
                .is_err()
        );
        assert!(
            parse_config(br#"{"installed":{"client_id":"","client_secret":"test-value"}}"#)
                .is_err()
        );
    }

    #[test]
    fn callback_requires_matching_origin_path_and_unique_state() {
        let target = Url::parse("http://127.0.0.1:1234/oauth").unwrap();
        assert_eq!(
            parse_callback(&target, "/oauth?state=test&code=valid", "test")
                .unwrap()
                .unwrap(),
            "valid"
        );
        for uri in [
            "/oauth?state=wrong&code=x",
            "//other/oauth?state=test&code=x",
            "/?state=test&code=x",
            "/oauth?state=test&state=test&code=x",
        ] {
            assert!(parse_callback(&target, uri, "test").is_none());
        }
        assert!(
            parse_callback(&target, "/oauth?state=test&error=access_denied", "test")
                .unwrap()
                .is_err()
        );
    }
}

use std::{
    collections::{BTreeMap, HashMap},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::{Value, json};
use url::{Url, form_urlencoded};

use super::{Window, antigravity, reset};
use crate::api_providers::{request_json, valid_token};

const AUTH_REJECTED: &str = "额度接口拒绝凭据";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Antigravity,
    Gemini,
}

impl Kind {
    fn url(self) -> &'static str {
        match self {
            Self::Antigravity => {
                "https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary"
            }
            Self::Gemini => "https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota",
        }
    }
}

struct RefreshToken<'a> {
    token: &'a str,
    client_id: &'a str,
    client_secret: &'a str,
}

struct CachedToken {
    token: String,
    expires: Instant,
}

// Keyed by Lumi's per-account credential slot. Refresh results never leave memory.
static TOKENS: LazyLock<Mutex<HashMap<String, CachedToken>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) fn query(
    source: &QuotaSource,
    kind: Kind,
    credential: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let project = source
        .endpoint
        .as_deref()
        .filter(|project| valid_project(project))
        .ok_or("请填写有效的 Google Cloud 项目 ID")?;
    let (access, refresh, cached) = if credential.starts_with('{') {
        let json: Value =
            serde_json::from_str(credential).map_err(|_| "Google OAuth 凭据 JSON 格式无效")?;
        let access = token_field(&json, "access_token").map(str::to_owned);
        let refresh = match (
            token_field(&json, "refresh_token"),
            token_field(&json, "client_id"),
            token_field(&json, "client_secret"),
        ) {
            (Some(token), Some(client_id), Some(client_secret)) => Some((
                token.to_owned(),
                client_id.to_owned(),
                client_secret.to_owned(),
            )),
            _ => None,
        };
        (access, refresh, cached_token(source.credential.as_deref()))
    } else {
        (
            valid_token(credential).then(|| credential.to_owned()),
            None,
            None,
        )
    };
    let url = Url::parse(kind.url()).expect("valid Google quota URL");
    let payload = json!({ "project": project }).to_string();
    let request = |token: &str| {
        let bearer = format!("Bearer {token}");
        request_json(
            &url,
            Some(payload.as_bytes()),
            &[
                ("Authorization", bearer.as_str()),
                ("Content-Type", "application/json"),
            ],
            cancelled,
        )
    };
    let response = match cached.as_deref().or(access.as_deref()).map(request) {
        Some(Ok(response)) => response,
        None | Some(Err(AUTH_REJECTED)) if refresh.is_some() => {
            let (token, client_id, client_secret) = refresh.as_ref().unwrap();
            let token = renew(
                source.credential.as_deref(),
                RefreshToken {
                    token,
                    client_id,
                    client_secret,
                },
                cancelled,
            )?;
            request(&token).map_err(google_error)?
        }
        Some(Err(reason)) => return Err(google_error(reason).into()),
        None => return Err("请提供 Google Access Token，或完整的 OAuth 刷新凭据 JSON".into()),
    };
    match kind {
        Kind::Antigravity => antigravity::decode_remote(source, &response),
        Kind::Gemini => decode_gemini(source, &response),
    }
}

fn google_error(reason: &'static str) -> &'static str {
    if reason == AUTH_REJECTED {
        "Google 拒绝访问，请核对授权、项目 ID 或组织许可证"
    } else {
        reason
    }
}

fn valid_project(project: &str) -> bool {
    (1..=64).contains(&project.len())
        && project
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-')
}

fn token_field<'a>(json: &'a Value, field: &str) -> Option<&'a str> {
    json[field].as_str().filter(|token| valid_token(token))
}

fn cached_token(slot: Option<&str>) -> Option<String> {
    let mut cache = TOKENS.lock().ok()?;
    let now = Instant::now();
    cache.retain(|_, item| item.expires > now);
    Some(cache.get(slot?)?.token.clone())
}

fn renew(
    slot: Option<&str>,
    refresh: RefreshToken<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, String> {
    let url = Url::parse(TOKEN_URL).expect("valid Google token URL");
    let payload = form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "refresh_token")
        .append_pair("refresh_token", refresh.token)
        .append_pair("client_id", refresh.client_id)
        .append_pair("client_secret", refresh.client_secret)
        .finish();
    let response = request_json(
        &url,
        Some(payload.as_bytes()),
        &[("Content-Type", "application/x-www-form-urlencoded")],
        cancelled,
    )
    .map_err(|reason| {
        if reason == AUTH_REJECTED || reason == "额度接口返回异常状态" {
            "Google OAuth 刷新失败，请更新已授权的客户端凭据"
        } else {
            reason
        }
    })?;
    let token = token_field(&response, "access_token")
        .ok_or("Google OAuth 未返回有效的访问令牌")?
        .to_owned();
    if let Some(slot) = slot
        && let Some(seconds) = response["expires_in"]
            .as_u64()
            .filter(|seconds| *seconds > 60)
        && let Ok(mut cache) = TOKENS.lock()
        && (cache.len() < 32 || cache.contains_key(slot))
    {
        cache.insert(
            slot.into(),
            CachedToken {
                token: token.clone(),
                expires: Instant::now() + Duration::from_secs(seconds.min(3600) - 30),
            },
        );
    }
    Ok(token)
}

fn decode_gemini(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    let buckets = value["buckets"]
        .as_array()
        .ok_or("Gemini Code Assist 未返回模型额度")?;
    let mut models: BTreeMap<&str, Window> = BTreeMap::new();
    for bucket in buckets.iter().take(128) {
        let Some(id) = bucket["modelId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control))
        else {
            continue;
        };
        let Some(fraction) = bucket["remainingFraction"]
            .as_f64()
            .filter(|fraction| (0.0..=1.0).contains(fraction))
        else {
            continue;
        };
        let remaining = fraction * 100.0;
        let resets_at = reset(&bucket["resetTime"]);
        if models.get(id).is_none_or(|window| {
            remaining < window.remaining
                || (remaining == window.remaining && window.reset.is_none() && resets_at.is_some())
        }) {
            models.insert(
                id,
                Window {
                    label: id.to_owned(),
                    seconds: Some(86_400),
                    remaining,
                    reset: resets_at,
                },
            );
        }
    }
    if models.is_empty() {
        return Err("此 Gemini Code Assist 账号未返回可读取的模型额度".into());
    }
    Ok(models
        .into_values()
        .map(|window| window.into_snapshot(source, [66, 133, 244]))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "google".into(),
            account_label: "Google".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn gemini_keeps_the_stricter_measured_bucket_for_each_model() {
        let items = decode_gemini(&source(), &json!({"buckets": [
            {"modelId": "gemini-pro", "remainingFraction": 0.8},
            {"modelId": "gemini-pro", "remainingFraction": 0.25, "resetTime": "2027-02-01T00:00:00Z"},
            {"modelId": "gemini-flash", "remainingFraction": 0.95},
            {"modelId": "unknown", "resetTime": "2027-02-01T00:00:00Z"}
        ]})).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[1].used, 75.0);
        assert!(items[1].reset_at.is_some());
    }

    #[test]
    fn antigravity_keeps_remote_group_windows_and_omits_unmeasured_usage() {
        let group = json!({"displayName": "Gemini models", "buckets": [
            {"bucketId": "gemini-weekly", "remaining": {"case":"remainingFraction", "value": 0.75}, "resetTime": "2027-02-01T00:00:00Z"},
            {"bucketId": "gemini-5h", "disabled": true, "remainingFraction": 0.0}
        ]});
        let items =
            antigravity::decode_remote(&source(), &json!({"response":{"groups":[group]}})).unwrap();
        assert_eq!(
            (items[0].used, items[0].window_seconds),
            (25.0, Some(604_800))
        );
        assert!(matches!(
            items[1].status,
            lumi_core::event::QuotaStatus::Error(_)
        ));
        assert!(
            antigravity::decode_remote(&source(), &json!({"code": 403, "groups": [group]}))
                .is_err()
        );
    }
}

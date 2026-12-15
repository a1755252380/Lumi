use std::time::Duration;
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub html_url: String,
}

#[derive(Deserialize)]
struct GitHubReleaseResp {
    tag_name: String,
    html_url: String,
}

/// 标准化仓库名，支持直接粘贴完整 GitHub URL 或 `owner/repo`
pub fn normalize_repo(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("github.com/"))
        .unwrap_or(trimmed);

    let parts: Vec<&str> = stripped.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        Some(format!("{}/{}", parts[0], parts[1].trim_end_matches(".git")))
    } else {
        None
    }
}

/// 由插件代查目标开源项目的最新 GitHub Release（目标程序自身保持完全断网）
pub fn fetch_latest_release(repo: &str) -> Result<ReleaseInfo, String> {
    let normalized = normalize_repo(repo)
        .ok_or_else(|| "GitHub 仓库格式应为 owner/repo".to_string())?;
    let url = format!("https://api.github.com/repos/{normalized}/releases/latest");

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(10))
        .build();

    let resp = agent
        .get(&url)
        .set("User-Agent", "Lumi-Plugin-NetGuard/0.2.0")
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("查询 GitHub 失败: {e}"))?;

    let parsed: GitHubReleaseResp = resp
        .into_json()
        .map_err(|e| format!("解析 GitHub 响应失败: {e}"))?;

    Ok(ReleaseInfo {
        tag_name: parsed.tag_name,
        html_url: parsed.html_url,
    })
}

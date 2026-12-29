use std::{
    collections::HashSet,
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;

use super::{Window, reset};
use crate::provider::{number, snapshot};

const NO_WINDOW: u32 = 0x0800_0000;
const MAX_OUTPUT: u64 = 64 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
const TEAM_PAGE_SIZE: usize = 10;
const MAX_TEAM_SEATS: usize = 1000;
const ACCENT: [u8; 3] = [255, 106, 0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    CnPersonal,
    IntlPersonal,
    CnTeam,
    IntlTeam,
}

impl Region {
    fn from_endpoint(raw: Option<&str>) -> Result<Self, String> {
        match raw.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
            "" | "cn" | "china" => Ok(Self::CnPersonal),
            "intl" | "international" | "global" => Ok(Self::IntlPersonal),
            "cn_team" | "cn-team" | "team" => Ok(Self::CnTeam),
            "intl_team" | "intl-team" => Ok(Self::IntlTeam),
            _ => Err("百炼 Token Plan 地区仅支持 cn、intl、cn_team 或 intl_team".into()),
        }
    }

    fn is_personal(self) -> bool {
        matches!(self, Self::CnPersonal | Self::IntlPersonal)
    }

    fn region_id(self) -> &'static str {
        match self {
            Self::CnPersonal | Self::CnTeam => "cn-beijing",
            Self::IntlPersonal | Self::IntlTeam => "ap-southeast-1",
        }
    }

    fn console_site(self) -> &'static str {
        match self {
            Self::CnPersonal | Self::CnTeam => "domestic",
            Self::IntlPersonal | Self::IntlTeam => "international",
        }
    }

    fn team_base_url(self) -> &'static str {
        match self {
            Self::IntlTeam | Self::IntlPersonal => "https://dashscope-intl.aliyuncs.com",
            Self::CnTeam | Self::CnPersonal => "https://dashscope.aliyuncs.com",
        }
    }
}

fn find_cli() -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .flat_map(|dir| [dir.join("bl.exe"), dir.join("bl.cmd")])
        .find(|p| p.is_absolute() && p.is_file())
}

fn run_bl(
    binary: &Path,
    args: &[&str],
    region: Region,
    cancelled: &dyn Fn() -> bool,
) -> Result<String, String> {
    let is_cmd = binary
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut cmd = if is_cmd {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(binary);
        c
    } else {
        Command::new(binary)
    };
    cmd.args(args)
        .env_clear()
        .current_dir(env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW);
    for key in [
        "PATH",
        "USERPROFILE",
        "HOME",
        "APPDATA",
        "LOCALAPPDATA",
        "SYSTEMROOT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ] {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }
    if !region.is_personal() {
        cmd.env("BAILIAN_BASE_URL", region.team_base_url());
        cmd.env("DASHSCOPE_BASE_URL", region.team_base_url());
    }
    lumi_core::proxy::configure_command(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动百炼 CLI（bl），请确认已正确安装".to_owned())?;
    let mut stdout = child.stdout.take().ok_or("无法读取百炼 CLI 输出")?;
    let mut stderr = child.stderr.take().ok_or("无法读取百炼 CLI 错误输出")?;
    let (tx_out, rx_out) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT + 1).read_to_end(&mut buf);
        let _ = tx_out.send(buf);
    });
    let (tx_err, rx_err) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(MAX_OUTPUT + 1).read_to_end(&mut buf);
        let _ = tx_err.send(buf);
    });

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("已取消百炼 CLI 额度查询".into());
        }
        if let Ok(Some(status)) = child.try_wait() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("百炼 CLI 额度查询超时".into());
        }
        thread::sleep(Duration::from_millis(50));
    };

    let out_bytes = rx_out.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let err_bytes = rx_err.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    if out_bytes.len() as u64 > MAX_OUTPUT {
        return Err("百炼 CLI 返回数据过大".into());
    }
    if !status.success() {
        let err_text = String::from_utf8_lossy(&err_bytes);
        if status.code() == Some(3)
            && (err_text.contains("bl auth login --console")
                || err_text.contains("bl auth login --oauth"))
        {
            return Err(format!(
                "百炼 CLI 未登录，请先运行 bl auth login --console{}",
                if region == Region::IntlPersonal {
                    " --console-site international"
                } else {
                    ""
                }
            ));
        }
        return Err("百炼 CLI 未能读取 Token Plan 额度，请确认已登录 bl".into());
    }
    String::from_utf8(out_bytes).map_err(|_| "百炼 CLI 输出编码无效".into())
}

fn expand_embedded_json(value: &Value, depth: u8) -> Value {
    if depth == 0 {
        return value.clone();
    }
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            let looks_json = (trimmed.starts_with('{') && trimmed.ends_with('}'))
                || (trimmed.starts_with('[') && trimmed.ends_with(']'));
            if looks_json
                && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
            {
                return expand_embedded_json(&parsed, depth - 1);
            }
            value.clone()
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| expand_embedded_json(v, depth - 1))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), expand_embedded_json(v, depth - 1)))
                .collect(),
        ),
        _ => value.clone(),
    }
}

fn find_usage_object<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a serde_json::Map<String, Value>> {
    match value {
        Value::Object(map) => {
            if keys.iter().any(|k| map.contains_key(*k)) {
                return Some(map);
            }
            for v in map.values() {
                if let Some(found) = find_usage_object(v, keys) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for v in arr {
                if let Some(found) = find_usage_object(v, keys) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn parse_personal(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    let expanded = expand_embedded_json(value, 6);
    let usage = find_usage_object(
        &expanded,
        &[
            "per5HourPercentage",
            "per1WeekPercentage",
            "per1MonthPercentage",
        ],
    )
    .ok_or("百炼 CLI 未返回可识别的个人 Token Plan 额度")?;

    let mut items = Vec::new();
    for (pct_key, reset_key, label, seconds) in [
        ("per5HourPercentage", "per5HourResetTime", "5 小时", Some(18_000)),
        ("per1WeekPercentage", "per1WeekResetTime", "本周", Some(604_800)),
        ("per1MonthPercentage", "per1MonthResetTime", "本月", Some(2_592_000)),
    ] {
        let Some(ratio) = usage
            .get(pct_key)
            .and_then(number)
            .filter(|r| (0.0..=1.0).contains(r))
        else {
            continue;
        };
        let reset_ts = usage.get(reset_key).and_then(reset);
        items.push(
            Window {
                label: label.into(),
                seconds,
                remaining: ((1.0 - ratio) * 100.0).clamp(0.0, 100.0),
                reset: reset_ts,
            }
            .into_snapshot(source, ACCENT),
        );
    }
    if items.is_empty() {
        return Err("百炼 CLI 未返回有效的 Token Plan 窗口数据".into());
    }
    Ok(items)
}

fn parse_team_pages(
    source: &QuotaSource,
    pages: &[Value],
    now_ms: f64,
) -> Result<Vec<QuotaSnapshot>, String> {
    let total_seats = pages
        .first()
        .and_then(|p| p.pointer("/Data/Total"))
        .and_then(Value::as_u64)
        .ok_or("百炼团队席位响应格式无效")?;
    let mut seen = HashSet::new();
    let mut total = 0.0_f64;
    let mut remaining = 0.0_f64;
    let mut cycle_ends = HashSet::new();

    for page in pages {
        if page["Success"].as_bool() != Some(true) {
            return Err("百炼团队席位接口返回失败".into());
        }
        let items = page
            .pointer("/Data/Items")
            .and_then(Value::as_array)
            .ok_or("百炼团队席位列表格式无效")?;
        for seat in items {
            let seat_id = seat["SeatId"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or("百炼团队席位缺少 SeatId")?;
            if !seen.insert(seat_id.to_owned()) {
                return Err("百炼团队席位存在重复记录".into());
            }
            if seat["Status"].as_str() != Some("NORMAL") {
                continue;
            }
            let start = number(&seat["StartTime"]).unwrap_or(0.0);
            let end = number(&seat["EndTime"]).unwrap_or(0.0);
            if start <= 0.0 || end <= start || now_ms < start || now_ms >= end {
                continue;
            }
            let credits: Vec<&Value> = seat["EquityList"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|eq| eq["EquityType"].as_str() == Some("CREDITS"))
                .collect();
            if credits.len() != 1 {
                continue;
            }
            let eq = credits[0];
            let cs = number(&eq["CycleStartTime"]).unwrap_or(0.0);
            let ce = number(&eq["CycleEndTime"]).unwrap_or(0.0);
            if cs <= 0.0 || now_ms < cs || now_ms >= ce {
                continue;
            }
            let (Some(st), Some(sr)) = (
                number(&eq["CycleTotalValue"]),
                number(&eq["CycleSurplusValue"]),
            ) else {
                continue;
            };
            if sr > st {
                continue;
            }
            total += st;
            remaining += sr;
            cycle_ends.insert(ce as i64);
        }
    }
    if seen.len() as u64 != total_seats || total <= 0.0 || !total.is_finite() {
        return Err("百炼团队席位未返回有效的可用积分".into());
    }
    let reset_at = if cycle_ends.len() == 1 {
        cycle_ends
            .into_iter()
            .next()
            .and_then(|ms| super::timestamp(Some(ms / 1000)))
    } else {
        None
    };
    Ok(vec![snapshot(
        source,
        "团队积分",
        (total - remaining).max(0.0),
        total,
        "积分",
        reset_at,
        Some(ACCENT),
    )])
}

pub(crate) fn query(
    source: &QuotaSource,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let region = Region::from_endpoint(source.endpoint.as_deref())?;
    let binary = find_cli().ok_or("未找到百炼 CLI（bl），请先安装并运行 bl auth login --console")?;

    if region.is_personal() {
        let out = run_bl(
            &binary,
            &[
                "console",
                "call",
                "--api",
                "zeldaHttp.apikeyMgr./tokenplan/personal/api/v2/usage",
                "--data",
                "{}",
                "--console-region",
                region.region_id(),
                "--console-site",
                region.console_site(),
                "--output",
                "json",
            ],
            region,
            cancelled,
        )?;
        let value: Value = serde_json::from_str(&out)
            .map_err(|_| "百炼 CLI 返回的 JSON 无效")?;
        return parse_personal(source, &value);
    }

    let mut pages = Vec::new();
    let mut received = 0usize;
    let max_pages = MAX_TEAM_SEATS / TEAM_PAGE_SIZE;
    for page_no in 1..=max_pages {
        if cancelled() {
            return Err("已取消百炼 CLI 额度查询".into());
        }
        let page_str = page_no.to_string();
        let size_str = TEAM_PAGE_SIZE.to_string();
        let out = run_bl(
            &binary,
            &[
                "token-plan",
                "list-seats",
                "--page-no",
                &page_str,
                "--page-size",
                &size_str,
                "--output",
                "json",
            ],
            region,
            cancelled,
        )?;
        let page: Value = serde_json::from_str(&out)
            .map_err(|_| "百炼 CLI 返回的团队席位 JSON 无效")?;
        let total = page
            .pointer("/Data/Total")
            .and_then(Value::as_u64)
            .ok_or("百炼团队席位响应缺少 Total")?;
        let count = page
            .pointer("/Data/Items")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        if total as usize > MAX_TEAM_SEATS {
            return Err("百炼团队席位数量超出读取上限".into());
        }
        received += count;
        pages.push(page);
        if received as u64 >= total || count < TEAM_PAGE_SIZE {
            break;
        }
    }
    let now_ms = crate::local_readers::now()
        .ok_or("系统时间无效")?
        .timestamp_millis() as f64;
    parse_team_pages(source, &pages, now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "alibaba_token_plan".into(),
            account_label: "百炼".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn parses_personal_embedded_json_payload() {
        let embedded = json!({
            "Data": json!({
                "per5HourPercentage": 0.25,
                "per5HourResetTime": 1_800_000_000_000i64,
                "per1WeekPercentage": 0.5
            }).to_string()
        });
        let items = parse_personal(&source(), &embedded).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].used, 25.0);
        assert_eq!(items[0].window_seconds, Some(18_000));
        assert_eq!(items[1].used, 50.0);
        assert_eq!(items[1].window_seconds, Some(604_800));
    }

    #[test]
    fn aggregates_team_seats_and_omits_reset_for_mixed_cycles() {
        let now_ms = 1_800_000_000_000.0;
        let same_cycle = vec![json!({
            "Success": true,
            "Data": {
                "Total": 2,
                "PageNo": 1,
                "PageSize": 10,
                "Items": [
                    {
                        "SeatId": "s1", "Status": "NORMAL",
                        "StartTime": 1_700_000_000_000i64, "EndTime": 1_900_000_000_000i64,
                        "EquityList": [{"EquityType": "CREDITS", "CycleStartTime": 1_790_000_000_000i64, "CycleEndTime": 1_810_000_000_000i64, "CycleTotalValue": 100.0, "CycleSurplusValue": 60.0}]
                    },
                    {
                        "SeatId": "s2", "Status": "NORMAL",
                        "StartTime": 1_700_000_000_000i64, "EndTime": 1_900_000_000_000i64,
                        "EquityList": [{"EquityType": "CREDITS", "CycleStartTime": 1_790_000_000_000i64, "CycleEndTime": 1_810_000_000_000i64, "CycleTotalValue": 200.0, "CycleSurplusValue": 140.0}]
                    }
                ]
            }
        })];
        let items = parse_team_pages(&source(), &same_cycle, now_ms).unwrap();
        assert_eq!((items[0].used, items[0].limit), (100.0, 300.0));
        assert!(items[0].reset_at.is_some());

        let mut mixed = same_cycle;
        mixed[0]["Data"]["Items"][1]["EquityList"][0]["CycleEndTime"] = json!(1_820_000_000_000i64);
        let items = parse_team_pages(&source(), &mixed, now_ms).unwrap();
        assert!(items[0].reset_at.is_none());
    }
}

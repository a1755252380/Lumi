use std::{fs::File, io, io::Read, path::Path};

use lumi_sdk::{PluginConfig, invalid};
use serde_json::{Map, Value, json};

use crate::dev_config::{data_root, write_config};

pub fn migrate_weather_config(active_config: &Path) -> io::Result<()> {
    migrate_plugin_at(&data_root()?, active_config, "weather", extract_weather)
}

pub fn migrate_legacy_configs(active_config: &Path) -> io::Result<()> {
    migrate_all_at(&data_root()?, active_config)
}

fn migrate_all_at(root: &Path, active: &Path) -> io::Result<()> {
    migrate_plugin_at(root, active, "weather", extract_weather)?;
    migrate_plugin_at(root, active, "ai-quota", extract_quota)?;
    migrate_plugin_at(root, active, "mail", extract_mail)?;
    migrate_plugin_at(root, active, "salary", extract_salary)?;
    migrate_plugin_at(root, active, "wallpaper", extract_wallpaper)?;
    Ok(())
}

fn migrate_plugin_at(
    root: &Path,
    active: &Path,
    plugin_id: &str,
    extract: fn(&Value) -> Option<Map<String, Value>>,
) -> io::Result<()> {
    let target = root
        .join("dev-plugin-config")
        .join(plugin_id)
        .join("config.json");
    migrate_plugin_to(root, active, &target, extract)
}

pub(crate) fn migrate_bundled_config(root: &Path, active: &Path, id: &str, target: &Path) -> io::Result<()> {
    let extract = match id {
        "weather" => extract_weather,
        "ai-quota" => extract_quota,
        "mail" => extract_mail,
        "salary" => extract_salary,
        _ => return Ok(()),
    };
    migrate_plugin_to(root, active, target, extract)
}

fn migrate_plugin_to(
    root: &Path,
    active: &Path,
    target: &Path,
    extract: fn(&Value) -> Option<Map<String, Value>>,
) -> io::Result<()> {
    if target.try_exists()? {
        return Ok(());
    }
    let sources = [
        active.with_extension("json"),
        root.join("config.json"),
        active.to_owned(),
    ];
    for source in sources {
        let Some(doc) = load_legacy_doc(&source)? else {
            continue;
        };
        let Some(values) = extract(&doc) else {
            continue;
        };
        let config = PluginConfig {
            schema_version: 1,
            revision: 1,
            values,
        };
        // The destination itself is the one-time migration marker. Never replace an existing file.
        match write_config(target, &config, false) {
            Ok(()) => return Ok(()),
            Err(_) if target.try_exists()? => return Ok(()),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn load_legacy_doc(path: &Path) -> io::Result<Option<Value>> {
    const LIMIT: u64 = 1024 * 1024;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(invalid("legacy configuration exceeds size limit"));
    }
    let text = text.trim_start_matches('\u{feff}');
    let config: Value = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        serde_json::from_str(text)?
    } else {
        let config: toml::Table = toml::from_str(text).map_err(io::Error::other)?;
        serde_json::to_value(config)?
    };
    Ok(Some(config))
}

fn sanitize_text(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|ch| !ch.is_control())
        .take(limit)
        .collect()
}

fn valid_secret_ref(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"-_: .".contains(&ch))
}

fn extract_weather(config: &Value) -> Option<Map<String, Value>> {
    let weather = config.get("weather")?.as_object()?;
    let mut values = Map::new();
    if let Some(enabled) = weather.get("enabled").and_then(Value::as_bool) {
        values.insert("enabled".into(), json!(enabled));
    }
    if let Some(city) = weather.get("city").and_then(Value::as_str) {
        values.insert("city".into(), json!(sanitize_text(city, 128)));
    }
    if let Some(interval) = weather.get("refresh_interval_mins").and_then(Value::as_i64) {
        values.insert(
            "refresh_interval_mins".into(),
            json!(interval.clamp(10, 180)),
        );
    }
    (!values.is_empty()).then_some(values)
}

fn extract_quota(config: &Value) -> Option<Map<String, Value>> {
    let quota = config.get("quota")?.as_object()?;
    let mut values = Map::new();
    for key in [
        "enabled",
        "show_remaining",
        "auto_local_claude",
        "auto_local_codex",
        "auto_local_gemini",
        "auto_local_antigravity",
    ] {
        if let Some(flag) = quota.get(key).and_then(Value::as_bool) {
            values.insert(key.into(), json!(flag));
        }
    }
    if let Some(interval) = quota.get("poll_interval_secs").and_then(Value::as_i64) {
        values.insert("poll_interval_secs".into(), json!(interval.clamp(30, 3600)));
    }
    if let Some(providers) = quota.get("providers").and_then(Value::as_array) {
        let mut migrated = Vec::new();
        for item in providers.iter().take(32) {
            let Some(obj) = item.as_object() else { continue };
            let Some(provider) = obj.get("provider").and_then(Value::as_str) else { continue };
            let Some(account_label) = obj.get("account_label").and_then(Value::as_str) else { continue };
            let mut row = Map::new();
            row.insert("provider".into(), json!(sanitize_text(provider, 64)));
            row.insert("account_label".into(), json!(sanitize_text(account_label, 128)));
            if let Some(endpoint) = obj.get("endpoint").and_then(Value::as_str)
                && !endpoint.is_empty()
            {
                row.insert("endpoint".into(), json!(sanitize_text(endpoint, 2048)));
            }
            if let Some(credential) = obj.get("credential").and_then(Value::as_str)
                && valid_secret_ref(credential)
            {
                row.insert("credential".into(), json!(credential));
            }
            if let Some(rgb) = obj.get("accent_rgb").and_then(Value::as_array)
                && rgb.len() == 3
                && rgb.iter().all(|c| c.as_u64().is_some_and(|v| v <= 255))
            {
                row.insert("accent_rgb".into(), Value::Array(rgb.clone()));
            }
            migrated.push(Value::Object(row));
        }
        values.insert("providers".into(), Value::Array(migrated));
    }
    (!values.is_empty()).then_some(values)
}

fn extract_mail(config: &Value) -> Option<Map<String, Value>> {
    let mail = config.get("mail")?.as_object()?;
    let mut values = Map::new();
    for key in ["enabled", "sync_actions", "otp_only_notify"] {
        if let Some(flag) = mail.get(key).and_then(Value::as_bool) {
            values.insert(key.into(), json!(flag));
        }
    }
    if let Some(interval) = mail.get("poll_interval_secs").and_then(Value::as_i64) {
        values.insert("poll_interval_secs".into(), json!(interval.clamp(15, 600)));
    }
    if let Some(hide) = mail.get("otp_auto_hide_secs").and_then(Value::as_i64) {
        values.insert("otp_auto_hide_secs".into(), json!(hide.clamp(10, 600)));
    }
    if let Some(accounts) = mail.get("accounts").and_then(Value::as_array) {
        let mut migrated = Vec::new();
        for item in accounts.iter().take(32) {
            let Some(obj) = item.as_object() else { continue };
            let Some(label) = obj.get("label").and_then(Value::as_str) else { continue };
            let Some(username) = obj.get("username").and_then(Value::as_str) else { continue };
            let Some(host) = obj.get("host").and_then(Value::as_str) else { continue };
            let Some(credential) = obj.get("credential").and_then(Value::as_str) else { continue };
            if !valid_secret_ref(credential) {
                continue;
            }
            let port = obj
                .get("port")
                .and_then(Value::as_i64)
                .unwrap_or(993)
                .clamp(1, 65535);
            let enabled = obj.get("enabled").and_then(Value::as_bool).unwrap_or(true);
            let use_proxy = obj.get("use_proxy").and_then(Value::as_bool).unwrap_or(false);
            let mut row = Map::new();
            row.insert("label".into(), json!(sanitize_text(label, 128)));
            row.insert("username".into(), json!(sanitize_text(username, 256)));
            row.insert("host".into(), json!(sanitize_text(host, 256)));
            row.insert("port".into(), json!(port));
            row.insert("credential".into(), json!(credential));
            row.insert("enabled".into(), json!(enabled));
            row.insert("use_proxy".into(), json!(use_proxy));
            migrated.push(Value::Object(row));
        }
        values.insert("accounts".into(), Value::Array(migrated));
    }
    (!values.is_empty()).then_some(values)
}

fn extract_salary(config: &Value) -> Option<Map<String, Value>> {
    let salary = config.get("salary")?.as_object()?;
    let mut values = Map::new();
    if let Some(pay) = salary.get("monthly_pay").and_then(Value::as_f64)
        .filter(|pay| (0.0..=100_000_000.0).contains(pay))
    {
        values.insert("monthly_pay".into(), json!(pay));
        values.insert("enabled".into(), json!(pay > 0.0));
    }
    if let Some(days) = salary.get("paid_days").and_then(Value::as_f64)
        .filter(|days| (1.0..=31.0).contains(days))
    {
        values.insert("paid_days".into(), json!(days));
    }
    for (key, min, max) in [("work_minutes", 1, 1440), ("start_minute", 0, 1439)] {
        if let Some(value) = salary.get(key).and_then(Value::as_i64) {
            values.insert(key.into(), json!(value.clamp(min, max)));
        }
    }
    if let Some(unit @ ("minute" | "second")) = salary.get("unit").and_then(Value::as_str) {
        values.insert("unit".into(), json!(unit));
    }
    if let Some(show_compact) = salary.get("show_compact").and_then(Value::as_bool) {
        values.insert("show_compact".into(), json!(show_compact));
    }
    (!values.is_empty()).then_some(values)
}

fn extract_wallpaper(config: &Value) -> Option<Map<String, Value>> {
    let wallpaper = config.get("wallpaper")?.as_object()?;
    let mut values = Map::new();
    for key in ["enabled", "auto_mute_on_music", "auto_theme_from_wallpaper"] {
        if let Some(flag) = wallpaper.get(key).and_then(Value::as_bool) {
            values.insert(key.into(), json!(flag));
        }
    }
    if let Some(override_val) = wallpaper.get("theme_override") {
        let mode = match override_val.as_bool() {
            Some(true) => "light",
            Some(false) => "dark",
            None => "auto",
        };
        values.insert("theme_override".into(), json!(mode));
    }
    for key in ["we_workshop_dir", "native_dir"] {
        if let Some(dir) = wallpaper.get(key).and_then(Value::as_str) {
            values.insert(key.into(), json!(sanitize_text(dir, 1024)));
        }
    }
    (!values.is_empty()).then_some(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn migration_prefers_json_and_never_replaces_plugin_config() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = root.join("config.toml");
        fs::write(&old, "[weather]\ncity='Beijing'\n").unwrap();
        fs::write(
            root.join("config.json"),
            r#"{"weather":{"enabled":false,"city":"上海","refresh_interval_mins":200}}"#,
        )
        .unwrap();
        migrate_all_at(root, &old).unwrap();
        let target = root.join("dev-plugin-config/weather/config.json");
        let first = fs::read(&target).unwrap();
        let config: PluginConfig = serde_json::from_slice(&first).unwrap();
        assert_eq!(config.values["city"], "上海");
        assert_eq!(config.values["enabled"], false);
        assert_eq!(config.values["refresh_interval_mins"], 180);
        fs::write(root.join("config.json"), r#"{"weather":{"city":"广州"}}"#).unwrap();
        migrate_all_at(root, &old).unwrap();
        assert_eq!(fs::read(&target).unwrap(), first);
    }

    #[test]
    fn migration_reads_active_toml_when_json_has_no_weather() {
        let temp = tempfile::tempdir().unwrap();
        let old = temp.path().join("config.toml");
        fs::write(temp.path().join("config.json"), "{}").unwrap();
        fs::write(&old, "[weather]\ncity='厦门'\nrefresh_interval_mins=8\n").unwrap();
        migrate_all_at(temp.path(), &old).unwrap();
        let contents = fs::read(temp.path().join("dev-plugin-config/weather/config.json")).unwrap();
        let config: PluginConfig = serde_json::from_slice(&contents).unwrap();
        assert_eq!(config.values["city"], "厦门");
        assert_eq!(config.values["refresh_interval_mins"], 10);
    }

    #[test]
    fn migration_imports_quota_mail_and_salary_configs_idempotently() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = root.join("config.toml");
        fs::write(
            &old,
            r#"
[quota]
enabled = true
poll_interval_secs = 120
show_remaining = false
auto_local_claude = true
[[quota.providers]]
provider = "deepseek"
account_label = "Work"
credential = "lumi_quota_deepseek_1"

[mail]
enabled = true
poll_interval_secs = 45
otp_auto_hide_secs = 90
otp_only_notify = true
sync_actions = true
[[mail.accounts]]
label = "Personal"
username = "me@example.com"
host = "imap.example.com"
port = 993
credential = "lumi_mail_1"
enabled = true
use_proxy = false

[salary]
monthly_pay = 15000.0
paid_days = 21.75
work_minutes = 480
start_minute = 540
unit = "minute"
show_compact = true
"#,
        )
        .unwrap();
        migrate_all_at(root, &old).unwrap();

        let quota: PluginConfig = serde_json::from_slice(
            &fs::read(root.join("dev-plugin-config/ai-quota/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(quota.values["enabled"], true);
        assert_eq!(quota.values["poll_interval_secs"], 120);
        assert_eq!(quota.values["providers"].as_array().unwrap().len(), 1);

        let mail: PluginConfig = serde_json::from_slice(
            &fs::read(root.join("dev-plugin-config/mail/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(mail.values["enabled"], true);
        assert_eq!(mail.values["otp_auto_hide_secs"], 90);
        assert_eq!(mail.values["accounts"].as_array().unwrap().len(), 1);

        let salary: PluginConfig = serde_json::from_slice(
            &fs::read(root.join("dev-plugin-config/salary/config.json")).unwrap(),
        ).unwrap();
        assert_eq!(salary.values["enabled"], true);
        assert_eq!(salary.values["monthly_pay"], 15000.0);
        assert_eq!(salary.values["unit"], "minute");
        assert_eq!(salary.values["show_compact"], true);
    }

    #[test]
    fn migration_imports_wallpaper_config_idempotently() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let old = root.join("config.toml");
        fs::write(
            &old,
            r#"
[wallpaper]
enabled = true
auto_mute_on_music = false
auto_theme_from_wallpaper = true
theme_override = true
we_workshop_dir = "D:\\Steam\\workshop\\content\\431960"
native_dir = "D:\\Wallpapers"
"#,
        )
        .unwrap();
        migrate_all_at(root, &old).unwrap();
        let wp: PluginConfig = serde_json::from_slice(
            &fs::read(root.join("dev-plugin-config/wallpaper/config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(wp.values["enabled"], true);
        assert_eq!(wp.values["auto_mute_on_music"], false);
        assert_eq!(wp.values["theme_override"], "light");
        assert_eq!(
            wp.values["we_workshop_dir"],
            "D:\\Steam\\workshop\\content\\431960"
        );
        assert_eq!(wp.values["native_dir"], "D:\\Wallpapers");
    }
}

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use lumi_core::config::AppConfig;
use slint::ComponentHandle;

use crate::{Settings, SettingsCenter};

const MAX_LOG_BYTES: u64 = 96 * 1024;
static REQUEST_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
struct LogSource {
    key: &'static str,
    file: &'static str,
    label: &'static str,
    empty_hint: &'static str,
}

const LOG_SOURCES: &[LogSource] = &[
    LogSource {
        key: "diag",
        file: "lumi-diag.log",
        label: "诊断日志",
        empty_hint: "暂无诊断日志。\n该文件会在启停、异常退出恢复、设置保存失败或显示器变化等事件时自动写入 diagnostics/lumi-diag.log。",
    },
    LogSource {
        key: "crash",
        file: "crash.log",
        label: "崩溃日志",
        empty_hint: "暂无崩溃日志，说明近期未记录到 panic 或未捕获异常。",
    },
    LogSource {
        key: "lyrics",
        file: "lyrics.log",
        label: "歌词/音乐日志",
        empty_hint: "暂无歌词/音乐兼容日志。",
    },
    LogSource {
        key: "gaps",
        file: "music-gaps.log",
        label: "曲库缺失日志",
        empty_hint: "暂无曲库缺失记录。",
    },
];

fn resolve_source(key: &str) -> LogSource {
    LOG_SOURCES
        .iter()
        .copied()
        .find(|source| source.key == key)
        .unwrap_or(LOG_SOURCES[0])
}

fn diag_dir() -> PathBuf {
    AppConfig::data_dir().join("diagnostics")
}

pub(super) fn open(ui: &SettingsCenter) {
    let current = ui.global::<Settings>().get_diagnostics_source().to_string();
    let source = resolve_source(&current);
    load(ui, source);
}

pub(super) fn select(ui: &SettingsCenter, key: &str) {
    let source = resolve_source(key);
    load(ui, source);
}

pub(super) fn refresh(ui: &SettingsCenter) {
    let current = ui.global::<Settings>().get_diagnostics_source().to_string();
    let source = resolve_source(&current);
    load(ui, source);
}

pub(super) fn copy(ui: &SettingsCenter) -> bool {
    let text = ui.global::<Settings>().get_diagnostics_text();
    !text.is_empty() && crate::weather::copy_text_to_clipboard(&text)
}

pub(super) fn open_dir(_ui: &SettingsCenter) -> bool {
    let dir = diag_dir();
    fs::create_dir_all(&dir).is_ok() && crate::native::open_path(&dir)
}

fn load(ui: &SettingsCenter, source: LogSource) {
    let settings = ui.global::<Settings>();
    // 修复：此前从未将 diagnostics_open 置为 true，导致弹窗永远不可见。
    settings.set_diagnostics_open(true);
    settings.set_diagnostics_source(source.key.into());
    settings.set_diagnostics_meta(format!("{} · 读取中…", source.file).into());
    settings.set_diagnostics_text(format!("正在读取{}…", source.label).into());

    let request_id = REQUEST_ID.fetch_add(1, Ordering::AcqRel) + 1;
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // 只读取既有日志的末尾，避免在 UI 线程读磁盘或将大文件载入内存。
        let path = diag_dir().join(source.file);
        let (meta, text) = read_source(&path, source);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            // 丢弃已过期的后台读取结果，防止快速切换标签时旧内容覆盖新内容。
            if REQUEST_ID.load(Ordering::Acquire) != request_id {
                return;
            }
            let settings = ui.global::<Settings>();
            settings.set_diagnostics_meta(meta.into());
            settings.set_diagnostics_text(text.into());
        });
    });
}

fn read_source(path: &Path, source: LogSource) -> (String, String) {
    match read_tail(path) {
        Ok((len, _, text)) if text.is_empty() => (
            format!("{} · {}", source.file, format_bytes(len)),
            format!("{}为空。", source.label),
        ),
        Ok((len, truncated, text)) => {
            let suffix = if truncated {
                " · 仅显示末尾 96 KB"
            } else {
                ""
            };
            (
                format!("{} · {}{suffix}", source.file, format_bytes(len)),
                text,
            )
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (
            format!("{} · 暂无记录", source.file),
            source.empty_hint.to_owned(),
        ),
        Err(error) => (
            format!("{} · 读取失败", source.file),
            format!("无法读取{}：{error}", source.label),
        ),
    }
}

fn format_bytes(len: u64) -> String {
    if len < 1024 {
        format!("{len} B")
    } else if len < 1024 * 1024 {
        format!("{:.1} KB", len as f64 / 1024.0)
    } else {
        format!("{:.2} MB", len as f64 / (1024.0 * 1024.0))
    }
}

fn read_tail(path: &Path) -> io::Result<(u64, bool, String)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(MAX_LOG_BYTES);
    let truncated = start > 0;
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(MAX_LOG_BYTES).read_to_end(&mut bytes)?;
    let first = if start == 0 {
        0
    } else {
        bytes
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(0, |index| index + 1)
    };
    Ok((len, truncated, String::from_utf8_lossy(&bytes[first..]).into_owned()))
}

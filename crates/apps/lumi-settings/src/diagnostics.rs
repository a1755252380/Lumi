use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

use lumi_core::config::AppConfig;
use slint::ComponentHandle;

use crate::{Settings, SettingsCenter};

const MAX_LOG_BYTES: u64 = 96 * 1024;

pub(super) fn open(ui: &SettingsCenter) {
    let settings = ui.global::<Settings>();
    if settings.get_diagnostics_text() == "正在读取运行日志…" && settings.get_diagnostics_open()
    {
        return;
    }
    settings.set_diagnostics_text("正在读取运行日志…".into());
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        // 只读取既有日志的末尾，避免在 UI 线程读磁盘或将大文件载入内存。
        let path = AppConfig::data_dir().join("diagnostics").join("lyrics.log");
        let text = match read_tail(&path) {
            Ok(text) if text.is_empty() => "运行日志为空。".to_owned(),
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => "暂无运行日志。".to_owned(),
            Err(error) => format!("无法读取运行日志：{error}"),
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.global::<Settings>().set_diagnostics_text(text.into());
        });
    });
}

fn read_tail(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let start = file.metadata()?.len().saturating_sub(MAX_LOG_BYTES);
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
    Ok(String::from_utf8_lossy(&bytes[first..]).into_owned())
}

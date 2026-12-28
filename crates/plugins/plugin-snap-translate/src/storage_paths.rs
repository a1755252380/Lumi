use std::io;
use std::path::PathBuf;

/// 插件四目录上下文（按宿主 host.snapshot 下发字段初始化，兼容旧宿主回退）
#[derive(Debug, Clone)]
pub struct PluginDirs {
    pub data_dir: PathBuf,
    pub download_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub models_dir: PathBuf,
}

/// 初始化四目录并同步调用 lumi_sdk::storage::initialize_paths(...)
pub fn init_from_snapshot(
    data_dir: Option<PathBuf>,
    download_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    models_dir: Option<PathBuf>,
) -> io::Result<PluginDirs> {
    if let Some(ref data) = data_dir {
        let _ = lumi_sdk::storage::initialize_paths(
            data.clone(),
            download_dir.clone(),
            cache_dir.clone(),
            models_dir.clone(),
        );
    }

    let base = data_dir.unwrap_or_else(|| std::env::temp_dir().join("lumi-snap-translate"));
    let dl = download_dir.unwrap_or_else(|| base.join("downloads"));
    let cache = cache_dir.unwrap_or_else(|| base.join("cache"));
    let models = models_dir.unwrap_or_else(|| dl.join("models"));

    std::fs::create_dir_all(&base)?;
    std::fs::create_dir_all(&dl)?;
    std::fs::create_dir_all(&cache)?;
    std::fs::create_dir_all(&models)?;

    Ok(PluginDirs {
        data_dir: base,
        download_dir: dl,
        cache_dir: cache,
        models_dir: models,
    })
}

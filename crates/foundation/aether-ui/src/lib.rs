use std::{collections::HashMap, path::PathBuf};

/// 供消费方的 build.rs 注册 Slint 库。组件随使用方编译，无运行时宿主依赖。
pub fn library_path() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/index.slint")
}

/// 返回内置 `lucide-slint` 图标库的 Slint 入口路径（对应 `@lucide`）。
pub fn lucide_library_path() -> PathBuf {
    PathBuf::from(lucide_slint::lib())
}

/// 返回 `aether-ui` 与 `lucide` 的 Slint 库路径映射，供消费方 `build.rs` 统一注册。
pub fn library_paths() -> HashMap<String, PathBuf> {
    HashMap::from([
        ("aether-ui".into(), library_path()),
        ("lucide".into(), lucide_library_path()),
    ])
}

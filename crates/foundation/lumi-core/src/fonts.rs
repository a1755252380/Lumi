use std::path::{Path, PathBuf};

/// 内置展示/正文字体家族名（对应 OpenType FamilyName）。
pub const BUNDLED_DISPLAY_FAMILY: &str = "ChillRoundM";

/// 内置字体文件相对路径（相对于安装根目录或工作区根目录）。
pub const BUNDLED_FONT_REL_PATH: &str = "assets/fonts/ChillRoundM.otf";

/// 旧位置回退路径（迁移兼容）。
const LEGACY_FONT_REL_PATH: &str = "assets/ChillRoundM.otf";

/// 查找内置字体文件 `ChillRoundM.otf` 的本地路径。
///
/// 优先从当前可执行文件目录及其最多 4 层父目录查找（覆盖安装目录、`target/debug`、`target/release` 等），
/// 再回退到当前工作目录。
pub fn bundled_font_path() -> Option<PathBuf> {
    let roots = font_roots();
    find_in_roots(&roots, BUNDLED_FONT_REL_PATH)
        .or_else(|| find_in_roots(&roots, LEGACY_FONT_REL_PATH))
}

/// 组件私有字体与主字体共用安装目录查找顺序。
pub fn widget_font_dir() -> Option<PathBuf> {
    find_in_roots(&font_roots(), "assets/fonts/widgets/Alata-Regular.ttf")?
        .parent().map(Path::to_path_buf)
}

fn font_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::with_capacity(6);
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let mut cursor = dir;
        roots.push(cursor.to_path_buf());
        for _ in 0..4 {
            if let Some(parent) = cursor.parent() {
                roots.push(parent.to_path_buf());
                cursor = parent;
            } else {
                break;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }

    roots
}

fn find_in_roots(roots: &[PathBuf], rel: &str) -> Option<PathBuf> {
    for root in roots {
        let candidate = root.join(Path::new(rel));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_path_finds_workspace_otf() {
        let path = bundled_font_path().expect("workspace should contain ChillRoundM.otf");
        assert!(path.is_file());
        assert_eq!(
            path.file_name().and_then(|n| n.to_str()),
            Some("ChillRoundM.otf")
        );
    }
}

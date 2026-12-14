/// 供消费方的 build.rs 注册 Slint 库。组件随使用方编译，无运行时宿主依赖。
pub fn library_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui/index.slint")
}

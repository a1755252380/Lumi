use std::{env, path::PathBuf};

// 单独编译整棵组件树，业务或版本号变化时复用生成代码，保持全局状态唯一。
fn main() {
    println!("cargo:rerun-if-changed=../ui");
    // 共享构建缓存可能保留其他工作树编译 aether-ui 时的绝对路径。
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let mut libraries = aether_ui::library_paths();
    libraries.insert(
        "aether-ui".into(),
        root.ancestors()
            .nth(3)
            .expect("settings UI must live under crates/apps/lumi-settings")
            .join("foundation/aether-ui/ui/index.slint"),
    );
    let config = slint_build::CompilerConfiguration::new().with_library_paths(libraries);
    slint_build::compile_with_config("../ui/main.slint", config)
        .expect("compile the Settings Center UI");
}

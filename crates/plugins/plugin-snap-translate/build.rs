use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let aether_ui_dir = manifest_dir.join("../../foundation/aether-ui/ui");

    let mut config = slint_build::CompilerConfiguration::new();
    if aether_ui_dir.exists() {
        let mut libs = HashMap::new();
        libs.insert("aether-ui".to_string(), aether_ui_dir);
        config = config.with_library_paths(libs);
    }

    slint_build::compile_with_config("ui/app.slint", config)
        .expect("Failed to compile Slint UI for plugin-snap-translate");
}

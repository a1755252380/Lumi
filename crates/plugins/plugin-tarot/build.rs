use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    let mut library_paths = HashMap::new();
    let aether_ui_dir = PathBuf::from("../../foundation/aether-ui/ui");
    if aether_ui_dir.exists() {
        library_paths.insert("aether-ui".to_string(), aether_ui_dir);
    }

    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(library_paths);

    slint_build::compile_with_config("ui/main.slint", config)
        .expect("Failed to compile Slint UI (ui/main.slint)");
}

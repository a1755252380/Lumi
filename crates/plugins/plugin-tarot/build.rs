fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("Failed to compile Slint UI (ui/main.slint)");
}

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(aether_ui::library_paths());
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("Failed to compile Slint UI (ui/main.slint)");
}

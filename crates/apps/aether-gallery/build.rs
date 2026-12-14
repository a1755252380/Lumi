fn main() -> Result<(), slint_build::CompileError> {
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/main.slint", config)
}

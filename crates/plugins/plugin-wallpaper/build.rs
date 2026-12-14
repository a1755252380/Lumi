fn main() {
    println!("cargo:rerun-if-changed=ui/wallpaper_panel.slint");
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/wallpaper_panel.slint", config).unwrap();
}

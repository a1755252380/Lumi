fn main() {
    println!("cargo:rerun-if-changed=ui/manager.slint");
    println!("cargo:rerun-if-changed=ui/mecha_splash.slint");

    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/manager.slint", config).expect("failed to compile ui/manager.slint");
}

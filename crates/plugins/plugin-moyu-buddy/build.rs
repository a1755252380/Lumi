fn main() {
    println!("cargo:rerun-if-changed=ui/main.slint");
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(aether_ui::library_paths());
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("failed to compile ui/main.slint");
}

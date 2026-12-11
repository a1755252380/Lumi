fn main() {
    println!("cargo:rerun-if-changed=ui/wallpaper_panel.slint");
    slint_build::compile("ui/wallpaper_panel.slint").unwrap();
}

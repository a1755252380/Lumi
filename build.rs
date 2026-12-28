#[path = "scripts/windows/build_rc.rs"]
mod build_rc;

use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=src/modules/mail/ui/mail_panel.slint");
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths(aether_ui::library_paths());
    slint_build::compile_with_config("src/modules/mail/ui/mail_panel.slint", config)
        .expect("compile the Lumi mail panel UI");

    const APP_RC: &str = "scripts/windows/app.rc";
    for file in [
        APP_RC,
        "scripts/windows/app.manifest",
        "assets/Lumi_Glass_Icons/01_windows_app_icon/lumi.ico",
        "assets/Lumi_Glass_Icons/02_taskbar_tray/lumi_tray.ico",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    for name in [
        "RC",
        "WindowsSdkDir",
        "ProgramFiles(x86)",
        "SystemDrive",
        "CARGO_PKG_VERSION",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let ver_major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "1".into());
    let ver_minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".into());
    let ver_patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new(build_rc::resource_compiler())
        .current_dir(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .arg("/nologo")
        .arg("/c65001")
        .arg(format!("/DLUMI_VER_MAJOR={ver_major}"))
        .arg(format!("/DLUMI_VER_MINOR={ver_minor}"))
        .arg(format!("/DLUMI_VER_PATCH={ver_patch}"))
        .arg("/fo")
        .arg(&output)
        .arg(APP_RC)
        .status()
        .expect("launch Windows resource compiler");
    assert!(status.success(), "rc.exe failed with {status}");
    println!("cargo:rustc-link-arg-bin=lumi=/MANIFEST:NO");
    println!("cargo:rustc-link-arg-bin=lumi={}", output.display());
}

#[path = "scripts/windows/build_rc.rs"]
mod build_rc;

use std::{env, path::PathBuf, process::Command};

fn main() {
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
    for name in ["RC", "WindowsSdkDir", "ProgramFiles(x86)", "SystemDrive"] {
        println!("cargo:rerun-if-env-changed={name}");
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new(build_rc::resource_compiler())
        .current_dir(env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .arg("/nologo")
        .arg("/fo")
        .arg(&output)
        .arg(APP_RC)
        .status()
        .expect("launch Windows resource compiler");
    assert!(status.success(), "rc.exe failed with {status}");
    println!("cargo:rustc-link-arg-bin=lumi=/MANIFEST:NO");
    println!("cargo:rustc-link-arg-bin=lumi={}", output.display());
}

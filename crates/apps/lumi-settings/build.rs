#[path = "../../../scripts/windows/build_rc.rs"]
mod build_rc;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=ui");
    println!("cargo:rerun-if-changed=../../../Cargo.toml");
    let version = read_root_version("../../../Cargo.toml")
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
    println!("cargo:rustc-env=LUMI_APP_VERSION={version}");
    embed_windows_resources(&version);
    let config = slint_build::CompilerConfiguration::new()
        .with_library_paths([("aether-ui".into(), aether_ui::library_path())].into());
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("compile the Settings Center UI");
}

/// 为独立进程 `lumi-settings.exe` 嵌入与主程序一致的图标、DPI 清单及版本信息。
fn embed_windows_resources(version: &str) {
    let workspace_root =
        Path::new(&env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"))
            .join("../../..");
    for file in [
        "../../../scripts/windows/app.rc",
        "../../../scripts/windows/app.manifest",
        "../../../assets/Lumi_Glass_Icons/01_windows_app_icon/lumi.ico",
        "../../../assets/Lumi_Glass_Icons/02_taskbar_tray/lumi_tray.ico",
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
    let mut parts = version.split('.');
    let ver_major = parts.next().unwrap_or("1");
    let ver_minor = parts.next().unwrap_or("0");
    let ver_patch = parts.next().unwrap_or("0");
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("lumi-settings.res");
    let status = Command::new(build_rc::resource_compiler())
        .current_dir(&workspace_root)
        .arg("/nologo")
        .arg("/c65001")
        .arg(format!("/DLUMI_VER_MAJOR={ver_major}"))
        .arg(format!("/DLUMI_VER_MINOR={ver_minor}"))
        .arg(format!("/DLUMI_VER_PATCH={ver_patch}"))
        .arg("/fo")
        .arg(&output)
        .arg("scripts/windows/app.rc")
        .status()
        .expect("launch Windows resource compiler");
    assert!(status.success(), "rc.exe failed with {status}");
    println!("cargo:rustc-link-arg-bin=lumi-settings=/MANIFEST:NO");
    println!(
        "cargo:rustc-link-arg-bin=lumi-settings={}",
        output.display()
    );
}

fn read_root_version(path: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_package = false;
    for raw in content.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(rest) = line.strip_prefix("version") {
            let rest = rest.trim_start();
            if let Some(rest) = rest.strip_prefix('=') {
                let value = rest.trim().trim_matches('"');
                if !value.is_empty() {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

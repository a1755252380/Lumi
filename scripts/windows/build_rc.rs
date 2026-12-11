// Locate the Windows SDK resource compiler for the root build script.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn sdk_rc(bin: &Path, arch: &str) -> Option<PathBuf> {
    let mut versions: Vec<_> = fs::read_dir(bin)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let version: Vec<u32> = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse)
                .collect::<Result<_, _>>()
                .ok()?;
            Some((version, entry.path()))
        })
        .collect();
    versions.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    versions
        .into_iter()
        .map(|(_, dir)| dir)
        .chain([bin.to_owned()])
        .map(|dir| dir.join(arch).join("rc.exe"))
        .find(|rc| rc.is_file())
}

fn registered_sdk() -> Option<PathBuf> {
    let output = Command::new("reg.exe")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows Kits\Installed Roots",
            "/v",
            "KitsRoot10",
            "/reg:32",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| {
            let (name, value) = line.trim().split_once("REG_SZ")?;
            (name.trim() == "KitsRoot10").then(|| PathBuf::from(value.trim()))
        })
}

pub fn resource_compiler() -> PathBuf {
    if let Some(rc) = env::var_os("RC") {
        return rc.into();
    }
    if let Some(paths) = env::var_os("PATH")
        && let Some(rc) = env::split_paths(&paths)
            .map(|path| path.join("rc.exe"))
            .find(|rc| rc.is_file())
    {
        return rc;
    }
    let arch = match env::var("HOST").unwrap().split('-').next().unwrap() {
        "aarch64" => "arm64",
        "i686" => "x86",
        _ => "x64",
    };
    let standard = env::var_os("ProgramFiles(x86)")
        .map(|root| PathBuf::from(root).join("Windows Kits").join("10"));
    let system_drive_sdk = env::var_os("SystemDrive")
        .map(|mut drive| {
        drive.push(r"\Program Files (x86)\Windows Kits\10");
        PathBuf::from(drive)
    });
    env::var_os("WindowsSdkDir")
        .map(PathBuf::from)
        .into_iter()
        .chain(standard)
        .chain(system_drive_sdk)
        .find_map(|sdk| sdk_rc(&sdk.join("bin"), arch))
        .or_else(|| registered_sdk().and_then(|sdk| sdk_rc(&sdk.join("bin"), arch)))
        .expect("Windows SDK rc.exe is required (or set RC to its path)")
}


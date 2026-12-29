use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf, Prefix},
    time::SystemTime,
};

use lumi_sdk::{MAX_FRAME, Manifest, PluginConfig, invalid, valid_id};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Map;
use windows::{
    Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
    core::PCWSTR,
};

const MAX_PLUGIN_COUNT: usize = 16;
pub(crate) const MAX_MANIFEST_BYTES: usize = 32 * 1024;

/// 记录插件可执行文件的大小与修改时间，用于在版本号未变时也能识别二进制更新。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ExecutableStamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
}

impl ExecutableStamp {
    fn from_path(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub executable: PathBuf,
    pub executable_stamp: ExecutableStamp,
    pub manifest: Manifest,
    pub package_dir: PathBuf,
    pub is_dev: bool,
    config_path: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mapping {
    enabled: bool,
    #[serde(default)]
    plugins: BTreeMap<String, DevEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DevEntry {
    manifest: PathBuf,
    executable: PathBuf,
}

pub(crate) fn data_root() -> io::Result<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|path| path.join("Lumi"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "APPDATA is unavailable"))
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path, max: usize) -> io::Result<T> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((max + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("JSON file exceeds size limit"));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn local_file(path: &Path) -> io::Result<PathBuf> {
    fn local(path: &Path) -> bool {
        path.is_absolute()
            && matches!(path.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    if !local(path) {
        return Err(invalid("development paths must be absolute local paths"));
    }
    let actual = path.canonicalize()?;
    if !local(&actual) || !actual.is_file() {
        return Err(invalid("development path must resolve to a local file"));
    }
    Ok(actual)
}

pub(crate) fn load_candidates(root: &Path) -> io::Result<BTreeMap<String, Candidate>> {
    let mut result = load_installed_candidates(root)?;
    let mapping: Mapping = match read_json(&root.join("dev_plugins.json"), MAX_FRAME) {
        Ok(mapping) => mapping,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(result),
        Err(error) => return Err(error),
    };
    if !mapping.enabled {
        return Ok(result);
    }
    if mapping.plugins.len() > MAX_PLUGIN_COUNT {
        return Err(invalid("too many development plugins"));
    }
    for (id, entry) in mapping.plugins {
        let candidate = load_candidate(root, &id, entry)
            .map_err(|error| invalid(format!("{id}: {error}")))?;
        result.insert(id, candidate);
    }
    Ok(result)
}

pub(crate) fn load_installed_candidates(root: &Path) -> io::Result<BTreeMap<String, Candidate>> {
    let plugins_dir = root.join("plugins");
    let entries = match fs::read_dir(&plugins_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error),
    };
    let mut result = BTreeMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
            continue;
        };
        if !valid_id(name) || name.ends_with(".new") || name.ends_with(".bak") {
            continue;
        }
        let manifest_path = path.join("manifest.json");
        let Ok(manifest) = read_json::<Manifest>(&manifest_path, MAX_MANIFEST_BYTES) else {
            continue;
        };
        if manifest.validate().is_err() || manifest.id != name {
            continue;
        }
        let expected = format!("plugin-{name}.exe");
        if manifest.entry.file_name() != Some(OsStr::new(&expected)) {
            continue;
        }
        let executable = path.join(&manifest.entry);
        let Ok(executable) = local_file(&executable) else {
            continue;
        };
        let Ok(executable_stamp) = ExecutableStamp::from_path(&executable) else {
            continue;
        };
        result.insert(
            name.to_owned(),
            Candidate {
                executable,
                executable_stamp,
                manifest,
                is_dev: false,
                package_dir: path.clone(),
                config_path: path.join("config.json"),
            },
        );
    }
    Ok(result)
}

fn load_candidate(root: &Path, id: &str, entry: DevEntry) -> io::Result<Candidate> {
    if !valid_id(id) {
        return Err(invalid("invalid plugin ID"));
    }
    let executable = local_file(&entry.executable)?;
    let executable_stamp = ExecutableStamp::from_path(&executable)?;
    let expected = format!("plugin-{id}.exe");
    if executable.file_name() != Some(OsStr::new(&expected)) {
        return Err(invalid("executable filename must be plugin-<id>.exe"));
    }
    let manifest_path = local_file(&entry.manifest)?;
    let package_dir = manifest_path.parent().ok_or_else(|| invalid("manifest has no package directory"))?.to_path_buf();
    let manifest: Manifest = read_json(&manifest_path, MAX_MANIFEST_BYTES)?;
    manifest.validate()?;
    if manifest.id != id || manifest.entry.file_name() != Some(OsStr::new(&expected)) {
        return Err(invalid("manifest does not match the development mapping"));
    }
    Ok(Candidate {
        executable,
        executable_stamp,
        manifest,
        is_dev: true,
        package_dir,
        config_path: root.join("dev-plugin-config").join(id).join("config.json"),
    })
}

impl Candidate {
    pub fn data_dir(&self) -> &Path { self.config_path.parent().expect("config has a parent") }

    pub fn config(&self) -> io::Result<PluginConfig> {
        match read_json::<PluginConfig>(&self.config_path, MAX_MANIFEST_BYTES) {
            Ok(mut config) if config.schema_version == 1 => {
                // 旧版星语仍可使用原设置。新版只在读取时忽略废弃字段，不重写用户文件。
                if self.manifest.id == "tarot"
                    && !self.manifest.settings_schema.iter().any(|field| field.key == "fetch_rws_images")
                {
                    config.values.remove("fetch_rws_images");
                }
                // 仅忽略新版序曲移除的键，旧插件和其他未知字段仍按原清单校验。
                if self.manifest.id == "startup" {
                    for key in [
                        "splash_enabled", "multi_monitor_sync", "theme_preset", "sound_enabled",
                        "sound_volume", "night_quiet_mode", "splash_timeout_secs",
                    ] {
                        if !self.manifest.settings_schema.iter().any(|field| field.key == key) {
                            config.values.remove(key);
                        }
                    }
                }
                Ok(config)
            }
            Ok(_) => Err(invalid("unsupported config schema version")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(PluginConfig {
                schema_version: 1,
                revision: 0,
                values: Map::new(),
            }),
            Err(error) => Err(error),
        }
    }

    pub fn effective_config(&self) -> io::Result<PluginConfig> {
        let config = self.config()?;
        Ok(PluginConfig {
            values: self.manifest.config_values(config.values)?,
            ..config
        })
    }

    pub fn save(&self, mut config: PluginConfig) -> io::Result<PluginConfig> {
        if config.schema_version != 1 || config.revision != self.config()?.revision {
            return Err(invalid("config revision conflict, refresh and retry"));
        }
        config.revision = config
            .revision
            .checked_add(1)
            .ok_or_else(|| invalid("config revision exhausted"))?;
        config.values = self.manifest.config_values(config.values)?;
        write_config(&self.config_path, &config, true)?;
        Ok(config)
    }
}

pub(crate) fn write_config(path: &Path, config: &impl Serialize, replace: bool) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(config)?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(invalid("config exceeds size limit"));
    }
    fs::create_dir_all(path.parent().expect("config has a parent"))?;
    let temp = path.with_extension(format!("{}.new", random_suffix()?));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        let wide = |path: &Path| {
            path.as_os_str()
                .encode_wide()
                .chain([0])
                .collect::<Vec<_>>()
        };
        unsafe {
            MoveFileExW(
                PCWSTR(wide(&temp).as_ptr()),
                PCWSTR(wide(path).as_ptr()),
                if replace {
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
                } else {
                    MOVEFILE_WRITE_THROUGH
                },
            )
        }
        .map_err(io::Error::other)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub(crate) fn random_suffix() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|err| io::Error::other(err.to_string()))?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

#[test]
fn tarot_ignores_only_retired_artwork_setting_without_rewriting_config() {
    let root = std::env::temp_dir().join(format!("tarot-config-{}", random_suffix().unwrap()));
    let dir = root.join("plugins/tarot");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("manifest.json"), include_str!("../../../plugins/plugin-tarot/manifest.json")).unwrap();
    fs::write(dir.join("plugin-tarot.exe"), []).unwrap();
    let path = dir.join("config.json");
    let old = r#"{"schema_version":1,"revision":7,"values":{"fetch_rws_images":true,"use_host_ai":false}}"#;
    fs::write(&path, old).unwrap();
    let candidate = load_installed_candidates(&root).unwrap().remove("tarot").unwrap();
    let cfg = candidate.effective_config().unwrap();
    assert_eq!(cfg.revision, 7);
    assert_eq!(cfg.values["use_host_ai"], false);
    assert!(!cfg.values.contains_key("fetch_rws_images"));
    assert_eq!(fs::read_to_string(&path).unwrap(), old);
    fs::write(&path, old.replace("fetch_rws_images", "unexpected")).unwrap();
    assert!(candidate.effective_config().is_err());
    fs::remove_dir_all(root).unwrap();
}

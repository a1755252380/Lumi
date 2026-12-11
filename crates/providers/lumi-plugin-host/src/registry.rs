use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const MAX_DEPTH: usize = 5;
const MAX_ENTRIES: usize = 4096;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PackKind {
    Theme,
    Hid,
}

impl PackKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Hid => "hid",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pack {
    pub kind: PackKind,
    pub id: String,
    pub manifest: PathBuf,
    pub enabled: bool,
    pub light_mode: Option<bool>,
    priority: usize,
}

#[derive(Default)]
pub struct Registry {
    packs: BTreeMap<(PackKind, String), Pack>,
}

impl Registry {
    pub fn scan(roots: &[PathBuf], enabled: bool, disabled: &[String]) -> Self {
        let mut registry = Self::default();
        if enabled {
            for (priority, root) in roots.iter().enumerate() {
                registry.scan_root(root, disabled, priority);
            }
        }
        registry
    }

    pub fn packs(&self) -> impl Iterator<Item = &Pack> {
        self.packs.values()
    }

    pub fn find(&self, kind: PackKind, id: &str) -> Option<&Pack> {
        self.packs.get(&(kind, id.into())).filter(|pack| pack.enabled)
    }

    pub fn first(&self, kind: PackKind) -> Option<&Pack> {
        self.packs().filter(|pack| pack.kind == kind && pack.enabled).min_by_key(|pack| pack.priority)
    }

    fn scan_root(&mut self, root: &Path, disabled: &[String], priority: usize) {
        let mut directories = VecDeque::from([(root.to_path_buf(), 0)]);
        let mut examined = 0;
        while let Some((directory, depth)) = directories.pop_front() {
            let Ok(entries) = fs::read_dir(directory) else { continue };
            // The bounds apply before allocation or sorting, including invalid entries.
            let mut entries: Vec<_> = entries.take(MAX_ENTRIES.saturating_sub(examined)).flatten().collect();
            examined += entries.len();
            entries.sort_unstable_by_key(|entry| entry.file_name());
            for entry in entries {
                let Ok(kind) = entry.file_type() else { continue };
                if kind.is_dir() && depth < MAX_DEPTH {
                    directories.push_back((entry.path(), depth + 1));
                } else if kind.is_file() {
                    self.register(entry.path(), disabled, priority);
                }
            }
            if examined >= MAX_ENTRIES {
                break;
            }
        }
    }

    fn register(&mut self, path: PathBuf, disabled: &[String], priority: usize) {
        let Some((kind, id)) = identify(&path) else { return };
        if id.trim().is_empty() || id.len() > 128 {
            return;
        }
        let id = id.to_owned();
        let key = (kind, id.clone());
        if self.packs.contains_key(&key) {
            return;
        }
        let Some(manifest) = read(&path) else { return };
        let qualified = format!("{}:{id}", kind.prefix());
        self.packs.insert(key, Pack {
            kind, id, manifest: path, enabled: !disabled.contains(&qualified), priority,
            light_mode: (kind == PackKind::Theme).then(|| manifest.get("light_mode")?.as_bool()).flatten(),
        });
    }
}

pub type PackWatcher = notify::RecommendedWatcher;

pub fn watch(roots: &[PathBuf], mut changed: impl FnMut() + Send + 'static) -> notify::Result<PackWatcher> {
    use notify::{EventKind, RecursiveMode, Watcher};

    let observed = roots.to_vec();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !matches!(event.kind, EventKind::Access(_))
            && (event.need_rescan() || event.paths.iter().any(|path| {
                observed.iter().any(|root| {
                    root.starts_with(path) || (path.starts_with(root) && (
                        matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_))
                        || path.extension().is_some_and(|ext| ext == "toml" || ext == "png")
                    ))
                })
            }))
        {
            changed();
        }
    })?;
    let mut locations = BTreeMap::<&Path, RecursiveMode>::new();
    for root in roots {
        if root.is_dir() {
            locations.insert(root, RecursiveMode::Recursive);
        } else if let Some(parent) = root.ancestors().skip(1).find(|path| path.is_dir()) {
            locations.entry(parent).or_insert(RecursiveMode::NonRecursive);
        }
    }
    for (path, recursive) in locations {
        watcher.watch(path, recursive)?;
    }
    Ok(watcher)
}

fn identify(path: &Path) -> Option<(PackKind, &str)> {
    let name = path.file_name()?.to_str()?;
    match name {
        "hid_devices.toml" => Some((PackKind::Hid, path.parent()?.file_name()?.to_str()?)),
        name => Some((PackKind::Theme, name.strip_suffix(".theme.toml")?)),
    }
}

fn read(path: &Path) -> Option<toml::Table> {
    let mut text = String::new();
    File::open(path).ok()?.take(MAX_MANIFEST_BYTES + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }
    toml::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_pack_types() {
        assert_eq!(identify(Path::new("assets/protocols/hid_devices.toml")), Some((PackKind::Hid, "protocols")));
        assert_eq!(identify(Path::new("assets/light.theme.toml")), Some((PackKind::Theme, "light")));
        assert!(identify(Path::new("assets/plugin.dll")).is_none());
    }
}

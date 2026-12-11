use std::{fs, io, path::Path};

use lumi_sdk::{Manifest, invalid};
use semver::Version;

use crate::{
    dev_config::{MAX_MANIFEST_BYTES, data_root, read_json},
    store,
    weather_migration::migrate_bundled_config,
};

const PLUGINS: [&str; 0] = [];

pub(crate) fn contains(id: &str) -> bool {
    PLUGINS.contains(&id)
}

pub fn install_bundled_plugins(active_config: &Path) -> io::Result<()> {
    let executable = std::env::current_exe()?;
    let Some(app_dir) = executable.parent() else { return Ok(()); };
    let bundle = app_dir.join("bundled-plugins");
    if !bundle.try_exists()? {
        return Ok(());
    }
    let root = data_root()?;
    let mut first_error = install_or_upgrade_salary(&root, &bundle, active_config);
    for id in PLUGINS {
        if let Err(error) = install(&root, &bundle, active_config, id) {
            eprintln!("Unable to install bundled plugin {id}: {error}");
            if first_error.is_ok() {
                first_error = Err(error);
            }
        }
    }
    first_error
}

pub(super) fn install_or_upgrade_salary(root: &Path, bundle: &Path, active_config: &Path) -> io::Result<()> {
    let bundled_manifest: Manifest = match read_json(&bundle.join("salary.manifest.json"), MAX_MANIFEST_BYTES) {
        Ok(manifest) => manifest,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    bundled_manifest.validate()?;
    if bundled_manifest.id != "salary" {
        return Err(invalid("invalid bundled salary manifest"));
    }
    let bundled_version = salary_version(&bundled_manifest)?;
    let live = root.join("plugins").join("salary");
    let receipt = root.join("salary-bundle-installed");
    if !live.try_exists()? && receipt.try_exists()? {
        // The optional plugin was removed in the extension center.
        return Ok(());
    }

    let current: Option<Manifest> = match read_json(&live.join("manifest.json"), MAX_MANIFEST_BYTES) {
        Ok(manifest) => Some(manifest),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    if let Some(current) = current
        && salary_version(&current)? >= bundled_version
    {
        return if receipt.try_exists()? { Ok(()) } else { fs::write(receipt, []) };
    }

    let staging = store::stage_package(root, "salary", &bundle.join("salary.zip"))?;
    let result = (|| {
        let packed: Manifest = read_json(&staging.join("manifest.json"), MAX_MANIFEST_BYTES)?;
        if salary_version(&packed)? != bundled_version {
            return Err(invalid("bundled salary manifest does not match the package"));
        }
        if !live.join("config.json").try_exists()? {
            migrate_bundled_config(root, active_config, "salary", &staging.join("config.json"))?;
        }
        store::atomic_swap(root, "salary", &staging, || Ok(()))?;
        fs::write(receipt, [])
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn salary_version(manifest: &Manifest) -> io::Result<Version> {
    Version::parse(&manifest.version).map_err(io::Error::other)
}

pub(super) fn install(root: &Path, bundle: &Path, active_config: &Path, id: &str) -> io::Result<()> {
    let destination = root.join("plugins").join(id);
    if destination.try_exists()? {
        return Ok(());
    }
    let staging = store::stage_package(root, id, &bundle.join(format!("{id}.zip")))?;
    let result = migrate_bundled_config(root, active_config, id, &staging.join("config.json"))
        .and_then(|()| fs::rename(&staging, &destination));
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

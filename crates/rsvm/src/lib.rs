//! Installer and version manager for the rs-suite tools.

pub mod cli;
pub mod completions;
pub mod output;
pub mod remote;
pub mod store;
pub mod tui;

use std::path::Path;

use semver::Version;

use crate::remote::Remote;
use crate::store::Store;

/// Result of [`install`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub version: Version,
    /// `false` if the version was already present.
    pub downloaded: bool,
    /// Problems with completions or man pages, which do not fail the command.
    pub warnings: Vec<String>,
}

/// Ensures a version (`None`: latest stable) and its shim exist.
///
/// The version becomes global if the tool has none yet.
pub fn install(
    store: &Store,
    remote: &Remote,
    tool: &str,
    version: Option<&Version>,
    force: bool,
) -> Result<Installed, String> {
    let mut done = ensure(store, remote, tool, version, force)?;
    done.warnings = completions::sync(store, tool);
    Ok(done)
}

fn ensure(
    store: &Store,
    remote: &Remote,
    tool: &str,
    version: Option<&Version>,
    force: bool,
) -> Result<Installed, String> {
    store.check_shim(tool, force)?;
    let present = version.filter(|v| store.binary(tool, v).is_file());
    let (version, downloaded) = match present {
        Some(v) => (v.clone(), false),
        None => {
            let asset = remote.find(tool, version)?;
            let missing = !store.binary(tool, &asset.version).is_file();
            if missing {
                remote::download(store, tool, &asset)?;
            }
            (asset.version, missing)
        }
    };
    if !store.global()?.contains_key(tool) {
        store.set_global(tool, Some(&version))?;
    }
    store.link_shim(tool, force)?;
    Ok(Installed {
        version,
        downloaded,
        warnings: Vec::new(),
    })
}

/// Installs if needed, then selects the version globally or in `project` file.
pub fn select(
    store: &Store,
    remote: &Remote,
    tool: &str,
    version: Option<&Version>,
    project: Option<&Path>,
    force: bool,
) -> Result<Installed, String> {
    let mut done = ensure(store, remote, tool, version, force)?;
    match project {
        Some(file) => store::write_pin(file, tool, Some(&done.version))?,
        None => store.set_global(tool, Some(&done.version))?,
    }
    done.warnings = completions::sync(store, tool);
    Ok(done)
}

/// [`Store::uninstall`], then drops or refreshes the completions; returns warnings.
pub fn uninstall(
    store: &Store,
    tool: &str,
    version: Option<&Version>,
) -> Result<Vec<String>, String> {
    store.uninstall(tool, version)?;
    Ok(completions::sync(store, tool))
}

/// Warnings worth showing after `tool` was installed or selected.
pub fn notes(store: &Store, tool: &str) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(other) = store.shadowed_by(tool) {
        notes.push(format!(
            "warning: {} comes first on PATH; {} will not be used",
            other.display(),
            store.bin_dir.join(tool).display()
        ));
    } else if std::env::var_os("PATH")
        .is_none_or(|path| std::env::split_paths(&path).all(|d| d != store.bin_dir))
    {
        notes.push(format!(
            "note: {} is not on your PATH",
            store.bin_dir.display()
        ));
    }
    if tool == "rsnet" && cfg!(target_os = "linux") {
        notes.push(
            "tip: for live capture run: sudo setcap cap_net_raw,cap_net_admin=eip \"$(rsvm which rsnet)\""
                .to_string(),
        );
    }
    notes
}

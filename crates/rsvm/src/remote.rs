//! Release listing and verified downloads, using the system `curl`/`wget`, `tar` and `sha256sum`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use semver::Version;
use serde_json::Value;

use crate::store::Store;

// shortcut: only the newest 100 releases are listed (same as install.sh); paginate past that.
const RELEASES_URL: &str = "https://api.github.com/repos/awaiden/rs-suite/releases?per_page=100";

/// A downloadable build of one tool for this platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub version: Version,
    pub prerelease: bool,
    /// Archive base name, also the directory inside it.
    pub name: String,
    pub url: String,
    pub sum_url: String,
}

/// Release target triples usable on this machine, preferred first.
pub fn targets() -> &'static [&'static str] {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &["x86_64-unknown-linux-musl", "x86_64-unknown-linux-gnu"]
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        &["aarch64-unknown-linux-musl", "aarch64-unknown-linux-gnu"]
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        &["aarch64-apple-darwin"]
    } else {
        &[]
    }
}

/// Builds of `tool` found in a GitHub releases listing, newest first.
pub fn assets(releases: &Value, tool: &str) -> Vec<Asset> {
    let prefix = format!("{tool}-v");
    // Keyed by version; the flag marks a tool-specific tag, which beats a suite-wide one.
    let mut found: BTreeMap<Version, (bool, Asset)> = BTreeMap::new();
    for release in releases.as_array().into_iter().flatten() {
        let Some(tag) = release["tag_name"].as_str() else {
            continue;
        };
        let (specific, number) = match tag.strip_prefix(&prefix) {
            Some(rest) => (true, rest),
            None => match tag.strip_prefix('v') {
                Some(rest) => (false, rest),
                None => continue,
            },
        };
        let Ok(version) = Version::parse(number) else {
            continue;
        };
        if release["draft"].as_bool() == Some(true) {
            continue;
        }
        let url_of = |file: &str| {
            release["assets"]
                .as_array()?
                .iter()
                .find(|a| a["name"].as_str() == Some(file))?["browser_download_url"]
                .as_str()
                .map(str::to_string)
        };
        let Some(asset) = targets().iter().find_map(|target| {
            let name = format!("{tool}-{tag}-{target}");
            Some(Asset {
                url: url_of(&format!("{name}.tar.gz"))?,
                sum_url: url_of(&format!("{name}.tar.gz.sha256"))?,
                prerelease: release["prerelease"].as_bool() == Some(true)
                    || !version.pre.is_empty(),
                version: version.clone(),
                name,
            })
        }) else {
            continue;
        };
        if specific || !found.contains_key(&version) {
            found.insert(version, (specific, asset));
        }
    }
    found.into_values().rev().map(|(_, a)| a).collect()
}

/// Release listing, fetched at most once on first use.
#[derive(Debug, Default)]
pub struct Remote {
    cache: OnceLock<Value>,
}

impl Remote {
    /// Whether the listing has been fetched.
    pub fn is_loaded(&self) -> bool {
        self.cache.get().is_some()
    }

    fn releases(&self) -> Result<&Value, String> {
        if let Some(value) = self.cache.get() {
            return Ok(value);
        }
        let url = std::env::var("RSVM_RELEASES_URL").unwrap_or_else(|_| RELEASES_URL.to_string());
        let body = fetch(&url, None)?;
        let value: Value =
            serde_json::from_slice(&body).map_err(|e| format!("invalid release listing: {e}"))?;
        if !value.is_array() {
            return Err("invalid release listing: not a list".to_string());
        }
        Ok(self.cache.get_or_init(|| value))
    }

    /// Builds of `tool`, newest first.
    pub fn assets(&self, tool: &str) -> Result<Vec<Asset>, String> {
        Ok(assets(self.releases()?, tool))
    }

    /// Newest stable build, or the build of `version`.
    pub fn find(&self, tool: &str, version: Option<&Version>) -> Result<Asset, String> {
        self.assets(tool)?
            .into_iter()
            .find(|a| match version {
                Some(v) => a.version == *v,
                None => !a.prerelease,
            })
            .ok_or_else(|| {
                let wanted = version.map_or_else(|| "a release".to_string(), Version::to_string);
                format!("{tool}: no build of {wanted} for this platform")
            })
    }
}

fn run(command: &mut Command) -> io::Result<Vec<u8>> {
    let program = command.get_program().to_string_lossy().into_owned();
    let out = command.output()?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let detail = String::from_utf8_lossy(&out.stderr);
    Err(io::Error::other(format!(
        "{program} failed ({}): {}",
        out.status,
        detail.trim()
    )))
}

/// Runs `first`, falling back to `second` only when `first` is not installed.
fn run_either(first: &mut Command, second: &mut Command) -> Result<Vec<u8>, String> {
    match run(first) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => run(second),
        result => result,
    }
    .map_err(|e| e.to_string())
}

fn fetch(url: &str, dest: Option<&Path>) -> Result<Vec<u8>, String> {
    let mut curl = Command::new("curl");
    curl.args(["-fsSL", "--proto", "=https,file", "--proto-redir", "=https"]);
    curl.args(["--connect-timeout", "15", "--max-time", "600"]);
    let mut wget = Command::new("wget");
    wget.args(["-q", "--timeout=30", "-O"]);
    match dest {
        Some(path) => {
            curl.arg("-o").arg(path);
            wget.arg(path);
        }
        None => {
            wget.arg("-");
        }
    }
    curl.args(["--", url]);
    wget.args(["--", url]);
    run_either(&mut curl, &mut wget).map_err(|e| format!("download of {url} failed: {e}"))
}

fn sha256(path: &Path) -> Result<String, String> {
    let out = run_either(
        Command::new("sha256sum").arg(path),
        Command::new("shasum").args(["-a", "256"]).arg(path),
    )?;
    Ok(first_word(&out))
}

fn first_word(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Temporary directory removed on drop.
struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Downloads, verifies and installs one build into the store.
pub fn download(store: &Store, tool: &str, asset: &Asset) -> Result<(), String> {
    let io_err = |e: io::Error| format!("cannot install {tool} {}: {e}", asset.version);
    // Inside the store so that the final rename stays on one filesystem.
    let tmp = TempDir(store.home.join("tmp").join(format!(
        "{}-{}",
        std::process::id(),
        asset.name
    )));
    fs::create_dir_all(&tmp.0).map_err(io_err)?;

    let archive = tmp.0.join("archive.tar.gz");
    fetch(&asset.url, Some(&archive))?;
    let expected = first_word(&fetch(&asset.sum_url, None)?);
    if expected.len() != 64 || sha256(&archive)? != expected {
        return Err(format!("checksum mismatch for {}.tar.gz", asset.name));
    }

    // Extract only the expected member.
    let member = format!("{}/{tool}", asset.name);
    run(Command::new("tar")
        .arg("-C")
        .arg(&tmp.0)
        .arg("-xzf")
        .arg(&archive)
        .args(["--", &member]))
    .map_err(io_err)?;
    let binary = tmp.0.join(member);
    if !binary.symlink_metadata().map_err(io_err)?.is_file() {
        return Err(format!("{}: {tool} is not a regular file", asset.name));
    }
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).map_err(io_err)?;
    fs::create_dir_all(store.version_dir(tool, &asset.version)).map_err(io_err)?;
    fs::rename(binary, store.binary(tool, &asset.version)).map_err(io_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, tool: &str, target: &str, prerelease: bool) -> Value {
        let file = format!("{tool}-{tag}-{target}.tar.gz");
        json!({"tag_name": tag, "draft": false, "prerelease": prerelease, "assets": [
            {"name": file, "browser_download_url": format!("https://x/{file}")},
            {"name": format!("{file}.sha256"), "browser_download_url": format!("https://x/{file}.sha256")},
        ]})
    }

    #[test]
    fn picks_platform_builds_newest_first() {
        let Some(&target) = targets().last() else {
            return;
        };
        let releases = json!([
            release("v0.2.0", "rsdu", target, false),
            release("rsdu-v0.2.0", "rsdu", target, false),
            release("v0.10.0", "rsdu", target, false),
            release("v1.0.0-rc.1", "rsdu", target, true),
            release("v0.3.0", "rsfind", target, false),
            release("v0.4.0", "rsdu", "mips-unknown-none", false),
            release("rsdu-vbad", "rsdu", target, false),
        ]);
        let found = assets(&releases, "rsdu");
        let versions: Vec<String> = found.iter().map(|a| a.version.to_string()).collect();
        assert_eq!(versions, ["1.0.0-rc.1", "0.10.0", "0.2.0"]);
        assert!(found[0].prerelease);
        assert_eq!(found[2].name, format!("rsdu-rsdu-v0.2.0-{target}"));
    }
}

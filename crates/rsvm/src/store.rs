//! On-disk layout: installed versions, pin files and the shim symlinks.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use semver::Version;

/// Tools managed by `rsvm`; a binary invoked under one of these names acts as a shim.
pub const TOOLS: [&str; 16] = [
    "rsdu", "rsfind", "rsgrep", "rstop", "rsnet", "rssock", "rsfetch", "rslog", "rssvc", "rsdf",
    "rsbox", "rscron", "rssens", "rsbench", "rshex", "rsjson",
];

/// Name of the per-project pin file.
pub const PROJECT_FILE: &str = ".rsvmrc";

/// Returns the `'static` tool name matching `name`.
pub fn tool_name(name: &str) -> Result<&'static str, String> {
    TOOLS
        .iter()
        .copied()
        .find(|t| *t == name)
        .ok_or_else(|| format!("unknown tool '{name}' (expected: {})", TOOLS.join(", ")))
}

/// Parses `0.1.0` or `v0.1.0`. A valid version contains no path separators.
pub fn parse_version(text: &str) -> Result<Version, String> {
    Version::parse(text.strip_prefix('v').unwrap_or(text))
        .map_err(|e| format!("invalid version '{text}': {e}"))
}

/// Parses `TOOL`, `TOOL@VERSION` or `TOOL@latest`; `None` means latest or unspecified.
pub fn parse_spec(spec: &str) -> Result<(&'static str, Option<Version>), String> {
    match spec.split_once('@') {
        None => Ok((tool_name(spec)?, None)),
        Some((name, "latest")) => Ok((tool_name(name)?, None)),
        Some((name, version)) => Ok((tool_name(name)?, Some(parse_version(version)?))),
    }
}

/// Parses a pin file: one `tool version` pair per line, `#` starts a comment.
pub fn parse_pins(text: &str) -> Result<BTreeMap<&'static str, Version>, String> {
    let mut pins = BTreeMap::new();
    for line in text.lines() {
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        let Some(name) = words.next() else { continue };
        // Unknown names are skipped so that newer pin files keep working.
        let Ok(tool) = tool_name(name) else { continue };
        let version = words
            .next()
            .ok_or_else(|| format!("missing version for {tool}"))?;
        pins.insert(tool, parse_version(version)?);
    }
    Ok(pins)
}

/// Returns `text` with the entry for `tool` replaced, appended or (`None`) removed.
pub fn edit_pins(text: &str, tool: &str, version: Option<&Version>) -> String {
    let entry = version.map(|v| format!("{tool} {v}"));
    let mut written = false;
    let mut out = String::new();
    for line in text.lines() {
        if line.split_whitespace().next() == Some(tool) {
            if let (Some(entry), false) = (&entry, written) {
                out.push_str(entry);
                out.push('\n');
                written = true;
            }
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if let (Some(entry), false) = (&entry, written) {
        out.push_str(entry);
        out.push('\n');
    }
    out
}

fn read_optional(path: &Path) -> Result<String, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn load_pins(path: &Path) -> Result<BTreeMap<&'static str, Version>, String> {
    parse_pins(&read_optional(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

/// Sets or removes one entry of a pin file, keeping every other line.
pub fn write_pin(path: &Path, tool: &str, version: Option<&Version>) -> Result<(), String> {
    let text = edit_pins(&read_optional(path)?, tool, version);
    write_atomic(path, text.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Write-then-rename: never truncates the old file and never writes through a symlink.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(format!(".tmp{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let result = fs::File::create_new(&tmp)
        .and_then(|mut f| f.write_all(bytes))
        .and_then(|()| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Returns the nearest ancestor `.rsvmrc` of `dir`.
pub fn project_file(dir: &Path) -> Option<PathBuf> {
    dir.ancestors()
        .map(|d| d.join(PROJECT_FILE))
        .find(|f| f.is_file())
}

/// Reads all pins of a project file.
pub fn project_pins(file: &Path) -> Result<BTreeMap<&'static str, Version>, String> {
    load_pins(file)
}

/// Locations used by `rsvm`.
#[derive(Debug, Clone)]
pub struct Store {
    /// Data directory holding `versions/` and `global`.
    pub home: PathBuf,
    /// Directory receiving the shim symlinks.
    pub bin_dir: PathBuf,
    /// Data directory receiving completions and man pages, if one can be determined.
    pub share_dir: Option<PathBuf>,
}

impl Store {
    /// Builds the store from `RSVM_HOME`, `RSVM_BIN_DIR`, `RSVM_SHARE_DIR`, `XDG_DATA_HOME`
    /// and `HOME`.
    pub fn from_env() -> Result<Self, String> {
        let var = |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("RSVM_HOME")
            .or_else(|| {
                var("XDG_DATA_HOME")
                    .filter(|p| p.is_absolute())
                    .map(|p| p.join("rsvm"))
            })
            .or_else(|| var("HOME").map(|p| p.join(".local/share/rsvm")))
            .ok_or("neither RSVM_HOME nor HOME is set")?;
        let bin_dir = match var("RSVM_BIN_DIR") {
            Some(dir) => dir,
            None => std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf))
                .ok_or("cannot locate the rsvm executable; set RSVM_BIN_DIR")?,
        };
        let share_dir = var("RSVM_SHARE_DIR")
            .or_else(|| var("XDG_DATA_HOME").filter(|p| p.is_absolute()))
            .or_else(|| var("HOME").map(|p| p.join(".local/share")));
        let absolute = |p: PathBuf| std::path::absolute(&p).map_err(|e| e.to_string());
        Ok(Self {
            home: absolute(home)?,
            bin_dir: absolute(bin_dir)?,
            share_dir: share_dir.map(absolute).transpose()?,
        })
    }

    /// Directory of one installed version.
    pub fn version_dir(&self, tool: &str, version: &Version) -> PathBuf {
        self.home
            .join("versions")
            .join(tool)
            .join(version.to_string())
    }

    /// Real binary of one installed version.
    pub fn binary(&self, tool: &str, version: &Version) -> PathBuf {
        self.version_dir(tool, version).join(tool)
    }

    /// Installed versions of `tool`, newest first.
    pub fn installed(&self, tool: &str) -> Vec<Version> {
        let Ok(entries) = fs::read_dir(self.home.join("versions").join(tool)) else {
            return Vec::new();
        };
        let mut versions: Vec<Version> = entries
            .flatten()
            .filter_map(|e| Version::parse(e.file_name().to_str()?).ok())
            .filter(|v| self.binary(tool, v).is_file())
            .collect();
        versions.sort_by(|a, b| b.cmp(a));
        versions
    }

    fn global_file(&self) -> PathBuf {
        self.home.join("global")
    }

    /// Global version per tool.
    pub fn global(&self) -> Result<BTreeMap<&'static str, Version>, String> {
        load_pins(&self.global_file())
    }

    /// Sets or clears the global version of `tool`.
    pub fn set_global(&self, tool: &str, version: Option<&Version>) -> Result<(), String> {
        fs::create_dir_all(&self.home)
            .map_err(|e| format!("cannot create {}: {e}", self.home.display()))?;
        write_pin(&self.global_file(), tool, version)
    }

    /// Version that applies to `tool` in `cwd`, with the project file that chose it.
    pub fn resolve(
        &self,
        tool: &str,
        cwd: Option<&Path>,
    ) -> Result<(Version, Option<PathBuf>), String> {
        for dir in cwd.iter().flat_map(|c| c.ancestors()) {
            let file = dir.join(PROJECT_FILE);
            if let Some(version) = load_pins(&file)?.remove(tool) {
                return Ok((version, Some(file)));
            }
        }
        match self.global()?.remove(tool) {
            Some(version) => Ok((version, None)),
            None => Err(format!(
                "no version of {tool} selected; run `rsvm use {tool}@latest`"
            )),
        }
    }

    fn is_shim(path: &Path) -> bool {
        fs::read_link(path).is_ok_and(|t| t.file_name() == Some(OsStr::new("rsvm")))
    }

    /// Whether `<bin_dir>/<tool>` exists and was not created by `rsvm`.
    pub fn is_foreign(&self, tool: &str) -> bool {
        let path = self.bin_dir.join(tool);
        path.symlink_metadata().is_ok() && !Self::is_shim(&path)
    }

    /// Fails if creating the shim would overwrite someone else's file.
    pub fn check_shim(&self, tool: &str, force: bool) -> Result<(), String> {
        if !force && self.is_foreign(tool) {
            return Err(format!(
                "{} exists and is not managed by rsvm; pass --force to replace it",
                self.bin_dir.join(tool).display()
            ));
        }
        Ok(())
    }

    /// Creates or refreshes the shim symlink for `tool`.
    pub fn link_shim(&self, tool: &str, force: bool) -> Result<(), String> {
        self.check_shim(tool, force)?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let target = match exe.file_name() {
            Some(name) if exe.parent() == Some(self.bin_dir.as_path()) => PathBuf::from(name),
            _ => exe,
        };
        let path = self.bin_dir.join(tool);
        let tmp = self
            .bin_dir
            .join(format!(".{tool}.tmp{}", std::process::id()));
        fs::create_dir_all(&self.bin_dir)
            .and_then(|()| symlink(&target, &tmp))
            .and_then(|()| fs::rename(&tmp, &path))
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                format!("cannot create {}: {e}", path.display())
            })
    }

    /// Removes one version, or with `None` every version, the global entry and the shim.
    pub fn uninstall(&self, tool: &str, version: Option<&Version>) -> Result<(), String> {
        let fail = |e: io::Error| format!("cannot remove {tool}: {e}");
        if let Some(version) = version {
            if !self.binary(tool, version).is_file() {
                return Err(format!("{tool} {version} is not installed"));
            }
            if self.global()?.get(tool) == Some(version) {
                return Err(format!(
                    "{tool} {version} is the global version; select another one or uninstall {tool}"
                ));
            }
            return fs::remove_dir_all(self.version_dir(tool, version)).map_err(fail);
        }
        let dir = self.home.join("versions").join(tool);
        let shim = self.bin_dir.join(tool);
        let has_shim = Self::is_shim(&shim);
        if !dir.exists() && !has_shim {
            return Err(format!("{tool} is not installed"));
        }
        if has_shim {
            fs::remove_file(&shim).map_err(fail)?;
        }
        self.set_global(tool, None)?;
        if dir.exists() {
            fs::remove_dir_all(dir).map_err(fail)?;
        }
        Ok(())
    }

    /// Another file that comes before the shim on `PATH`, if any.
    pub fn shadowed_by(&self, tool: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        let first = std::env::split_paths(&path)
            .map(|d| d.join(tool))
            .find(|p| p.is_file())?;
        (first != self.bin_dir.join(tool)).then_some(first)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_and_versions() {
        let v = Version::new(0, 2, 0);
        assert_eq!(parse_spec("rsdu@v0.2.0"), Ok(("rsdu", Some(v))));
        assert_eq!(parse_spec("rsdu@latest"), Ok(("rsdu", None)));
        assert_eq!(parse_spec("rsdu"), Ok(("rsdu", None)));
        assert!(parse_spec("nope@1.0.0").is_err());
        assert!(parse_spec("rsdu@../../etc").is_err());
        assert!(parse_version("1.0.0/..").is_err());
    }

    #[test]
    fn pins_parse_and_edit_keep_other_lines() {
        let text = "# tools\nrsdu 0.1.0 # keep\nfuture 9\nrsfind v0.2.0\n";
        let pins = parse_pins(text).unwrap();
        assert_eq!(pins.len(), 2);
        assert_eq!(pins["rsfind"], Version::new(0, 2, 0));
        assert!(parse_pins("rsdu latest").is_err());

        let v = Version::new(1, 0, 0);
        assert_eq!(
            edit_pins(text, "rsdu", Some(&v)),
            "# tools\nrsdu 1.0.0\nfuture 9\nrsfind v0.2.0\n"
        );
        assert_eq!(edit_pins("", "rsdu", Some(&v)), "rsdu 1.0.0\n");
        assert_eq!(edit_pins("rsdu 1.0.0\n", "rsdu", None), "");
    }
}

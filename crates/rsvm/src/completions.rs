//! Shell completions and man pages of each tool's global version, and of `rsvm` itself.
//!
//! `$RSVM_HOME/manifest/<tool>` lists the files `rsvm` wrote, each with a hash of what it
//! wrote. A file that is not listed, or no longer matches, belongs to someone else.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::CommandFactory;
use rs_common::generate::{Generate, generate};

use crate::cli::Args;
use crate::store::{Store, write_atomic};

const KINDS: [(Generate, &str); 4] = [
    (Generate::Bash, "bash"),
    (Generate::Zsh, "zsh"),
    (Generate::Fish, "fish"),
    (Generate::Man, "man"),
];

/// Where a file goes, relative to the data directory.
fn location(what: Generate, tool: &str) -> String {
    match what {
        Generate::Bash => format!("bash-completion/completions/{tool}"),
        Generate::Zsh => format!("zsh/site-functions/_{tool}"),
        Generate::Fish => format!("fish/vendor_completions.d/{tool}.fish"),
        Generate::Man => format!("man/man1/{tool}.1"),
    }
}

/// Output of `<binary> --generate <kind>`; `None` for releases that do not support it.
fn from_tool(binary: &Path, kind: &str) -> Option<Vec<u8>> {
    // shortcut: no timeout; add one if a release can hang on an unknown flag.
    let out = Command::new(binary)
        .args(["--generate", kind])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn own(what: Generate) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    generate(what, Args::command(), &mut out).ok()?;
    Some(out)
}

/// Makes the files of `tool` match its global version (none: removes them) and refreshes
/// those of `rsvm`. Returns warnings; a failure here never fails the calling command.
pub fn sync(store: &Store, tool: &str) -> Vec<String> {
    let Some(share) = &store.share_dir else {
        return Vec::new();
    };
    let mut warnings = Vec::new();
    match store.global() {
        Ok(global) => {
            let binary = global
                .get(tool)
                .map(|v| store.binary(tool, v))
                .filter(|b| b.is_file());
            let files = KINDS.map(|(what, kind)| {
                let content = binary.as_deref().and_then(|b| from_tool(b, kind));
                (share.join(location(what, tool)), content)
            });
            apply(
                &store.home.join("manifest").join(tool),
                files,
                &mut warnings,
            );
        }
        Err(err) => warnings.push(format!("warning: completions not updated: {err}")),
    }
    // zsh does not search user data directories by default; say so on the first install.
    let first = !share.join(location(Generate::Zsh, "rsvm")).exists();
    if first && std::env::var_os("SHELL").is_some_and(|s| Path::new(&s).ends_with("zsh")) {
        warnings.push(format!(
            "tip: zsh completions need this before compinit: fpath=({} $fpath)",
            share.join("zsh/site-functions").display()
        ));
    }
    let files = KINDS.map(|(what, _)| (share.join(location(what, "rsvm")), own(what)));
    apply(&store.home.join("manifest/rsvm"), files, &mut warnings);
    warnings
}

/// FNV-1a: stable across builds, unlike `DefaultHasher`.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn unchanged(path: &Path, written: u64) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file())
        && fs::read(path).is_ok_and(|bytes| hash(&bytes) == written)
}

fn read_manifest(path: &Path) -> io::Result<BTreeMap<PathBuf, u64>> {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    Ok(text
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let (sum, file) = line.split_at_checked(16)?;
            let sum = u64::from_str_radix(std::str::from_utf8(sum).ok()?, 16).ok()?;
            let file = file.strip_prefix(b" ")?;
            Some((PathBuf::from(OsStr::from_bytes(file)), sum))
        })
        .collect())
}

fn write_manifest(path: &Path, owned: &BTreeMap<PathBuf, u64>) -> io::Result<()> {
    if owned.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut text = Vec::new();
    for (file, sum) in owned {
        text.extend_from_slice(format!("{sum:016x} ").as_bytes());
        text.extend_from_slice(file.as_os_str().as_bytes());
        text.push(b'\n');
    }
    path.parent().map_or(Ok(()), fs::create_dir_all)?;
    write_atomic(path, &text)
}

/// Writes every file that has content and removes the others listed in `manifest`.
fn apply(manifest: &Path, files: [(PathBuf, Option<Vec<u8>>); 4], warnings: &mut Vec<String>) {
    let mut owned = match read_manifest(manifest) {
        Ok(owned) => owned,
        Err(e) => {
            warnings.push(format!("warning: cannot read {}: {e}", manifest.display()));
            return;
        }
    };
    let before = owned.clone();
    let mut wanted = Vec::new();
    for (path, content) in files {
        let Some(content) = content else { continue };
        let mine = owned.get(&path).is_some_and(|&sum| unchanged(&path, sum));
        if !mine && path.symlink_metadata().is_ok() {
            if fs::read(&path).ok().as_ref() != Some(&content) {
                warnings.push(format!(
                    "warning: {} is not managed by rsvm; left alone",
                    path.display()
                ));
            }
            owned.remove(&path);
            continue;
        }
        let written = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write_atomic(&path, &content));
        match written {
            Ok(()) => {
                owned.insert(path.clone(), hash(&content));
            }
            Err(e) => warnings.push(format!("warning: cannot write {}: {e}", path.display())),
        }
        wanted.push(path);
    }
    owned.retain(|path, &mut sum| {
        if wanted.contains(path) {
            return true;
        }
        if !unchanged(path, sum) {
            return false;
        }
        match fs::remove_file(path) {
            Ok(()) => false,
            Err(e) => {
                warnings.push(format!("warning: cannot remove {}: {e}", path.display()));
                true
            }
        }
    });
    if owned != before
        && let Err(e) = write_manifest(manifest, &owned)
    {
        warnings.push(format!("warning: cannot write {}: {e}", manifest.display()));
    }
}

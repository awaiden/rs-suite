//! Version rows for `list`.

use std::path::Path;

use semver::Version;
use serde_json::json;

use crate::remote::Remote;
use crate::store::{self, Store};

/// One version of one tool and how it is used here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub tool: &'static str,
    pub version: Version,
    pub installed: bool,
    pub global: bool,
    pub project: bool,
}

/// Rows for `tool`, newest first; `published` versions are merged with the installed ones.
pub fn rows(
    store: &Store,
    tool: &'static str,
    published: &[Version],
    cwd: Option<&Path>,
) -> Result<Vec<Row>, String> {
    let installed = store.installed(tool);
    let global = store.global()?.remove(tool);
    let project = match cwd.and_then(store::project_file) {
        Some(_) => store
            .resolve(tool, cwd)
            .ok()
            .filter(|(_, file)| file.is_some())
            .map(|(v, _)| v),
        None => None,
    };
    let mut versions = installed.clone();
    versions.extend_from_slice(published);
    versions.sort_by(|a, b| b.cmp(a));
    versions.dedup();
    Ok(versions
        .into_iter()
        .map(|version| Row {
            tool,
            installed: installed.contains(&version),
            global: global.as_ref() == Some(&version),
            project: project.as_ref() == Some(&version),
            version,
        })
        .collect())
}

/// Rows for one tool or all of them; `remote` adds published versions.
pub fn collect(
    store: &Store,
    remote: Option<&Remote>,
    tool: Option<&'static str>,
    cwd: Option<&Path>,
) -> Result<Vec<Row>, String> {
    let mut all = Vec::new();
    for name in store::TOOLS {
        if tool.is_some_and(|t| t != name) {
            continue;
        }
        let published: Vec<Version> = match remote {
            Some(r) => r.assets(name)?.into_iter().map(|a| a.version).collect(),
            None => Vec::new(),
        };
        all.extend(rows(store, name, &published, cwd)?);
    }
    Ok(all)
}

/// Human-readable markers for a row.
pub fn marks(row: &Row) -> String {
    [
        (row.installed, "installed"),
        (row.global, "global"),
        (row.project, "project"),
    ]
    .iter()
    .filter_map(|&(on, label)| on.then_some(label))
    .collect::<Vec<_>>()
    .join(", ")
}

pub fn render_table(rows: &[Row]) -> String {
    rows.iter()
        .map(|r| {
            let line = format!("{:<8} {:<12} {}", r.tool, r.version.to_string(), marks(r));
            format!("{}\n", line.trim_end())
        })
        .collect()
}

pub fn render_json(rows: &[Row]) -> Result<String, String> {
    let values: Vec<_> = rows
        .iter()
        .map(|r| {
            json!({
                "tool": r.tool,
                "version": r.version.to_string(),
                "installed": r.installed,
                "global": r.global,
                "project": r.project,
            })
        })
        .collect();
    serde_json::to_string_pretty(&values).map_err(|e| e.to_string())
}

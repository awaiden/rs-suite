//! `--list` and `--json` rendering.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::model::{Container, Stats, stats_for};

pub fn render_table(containers: &[Container], stats: &[Stats], no_color: bool) -> String {
    let rows: Vec<[&str; 6]> = containers
        .iter()
        .map(|c| {
            let usage = stats_for(stats, &c.id);
            [
                c.id.get(..12).unwrap_or(&c.id),
                &c.name,
                &c.state,
                usage.map_or("-", |s| &s.cpu),
                usage.map_or("-", |s| &s.mem),
                &c.image,
            ]
        })
        .collect();

    let header = ["ID", "NAME", "STATE", "CPU", "MEM", "IMAGE"];
    let mut widths = header.map(str::len);
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }

    let mut out = String::new();
    for (i, row) in std::iter::once(&header).chain(&rows).enumerate() {
        for (column, (cell, width)) in row.iter().zip(widths).enumerate() {
            let color = match (column, *cell) {
                _ if no_color => None,
                _ if i == 0 => Some("1"),
                (2, "running") => Some("32"),
                (2, _) => Some("2"),
                _ => None,
            };
            let width = if column + 1 == row.len() { 0 } else { width };
            let gap = if column == 0 { "" } else { "  " };
            let _ = match color {
                Some(color) => write!(out, "{gap}\x1b[{color}m{cell:<width$}\x1b[0m"),
                None => write!(out, "{gap}{cell:<width$}"),
            };
        }
        out.push('\n');
    }
    out
}

pub fn render_json(containers: &[Container], stats: &[Stats]) -> String {
    let values: Vec<Value> = containers
        .iter()
        .map(|c| {
            let usage = stats_for(stats, &c.id);
            json!({
                "id": c.id,
                "name": c.name,
                "image": c.image,
                "state": c.state,
                "status": c.status,
                "cpu_percent": usage.map(|s| &s.cpu),
                "mem_usage": usage.map(|s| &s.mem),
                "mem_percent": usage.map(|s| &s.mem_percent),
            })
        })
        .collect();
    format!("{:#}\n", Value::Array(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{parse_containers, tests::PODMAN_PS};

    fn sample() -> (Vec<Container>, Vec<Stats>) {
        let stats = Stats {
            id: "713edc98781a".into(),
            cpu: "0.26%".into(),
            mem: "1MB / 16GB".into(),
            mem_percent: "0.01%".into(),
        };
        (parse_containers(PODMAN_PS).unwrap(), vec![stats])
    }

    #[test]
    fn table_has_usage_and_no_escapes() {
        let (containers, stats) = sample();
        let out = render_table(&containers, &stats, true);
        assert!(!out.contains('\x1b'), "{out}");
        assert!(out.starts_with("ID  "));
        assert!(out.contains("713edc98781a  rsbox-test-fixture"));
        assert!(out.contains("0.26%  1MB / 16GB"));
        assert!(render_table(&containers, &stats, false).contains("\x1b[32mrunning"));
    }

    #[test]
    fn json_uses_null_without_stats() {
        let (containers, stats) = sample();
        let parsed: Value = serde_json::from_str(&render_json(&containers, &stats)).unwrap();
        assert_eq!(parsed[0]["cpu_percent"], "0.26%");
        assert_eq!(parsed[1]["cpu_percent"], Value::Null);
        assert_eq!(parsed[1]["state"], "exited");
    }
}

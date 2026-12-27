use rs_common::fmt::format_bytes;
use rs_common::sanitize_control_chars;

use crate::model::{Row, Usage};

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_RED: &str = "\x1b[31m";
const ANSI_YELLOW: &str = "\x1b[33m";

const HEADER: [&str; 9] = [
    "SOURCE",
    "TYPE",
    "SIZE",
    "USED",
    "AVAIL",
    "USE%",
    "IUSED",
    "IUSE%",
    "MOUNTED ON",
];
const USE_COLUMN: usize = 5;
const IUSE_COLUMN: usize = 7;

/// `"-"` when there is no value, else the value with a percent sign.
pub fn percent_text(value: Option<u8>) -> String {
    value.map_or_else(|| "-".into(), |p| format!("{p}%"))
}

fn cells(row: &Row) -> [String; 9] {
    let u = row.usage();
    let bytes = |f: fn(&Usage) -> u64| u.map_or_else(|| "-".into(), |u| format_bytes(f(u)));
    let mut target = sanitize_control_chars(&row.entry.target);
    if let Some(note) = row.note() {
        target = format!("{target} ({note})");
    }
    [
        sanitize_control_chars(&row.entry.source),
        sanitize_control_chars(&row.entry.fstype),
        bytes(Usage::size),
        bytes(Usage::used),
        bytes(Usage::available),
        percent_text(u.and_then(Usage::percent)),
        u.filter(|u| u.inodes > 0)
            .map_or_else(|| "-".into(), |u| u.inodes_used().to_string()),
        percent_text(u.and_then(Usage::inode_percent)),
        target,
    ]
}

/// Renders `rows` as an aligned, `df`-like table for `--list`.
pub fn render_table(rows: &[Row], no_color: bool) -> String {
    let table: Vec<[String; 9]> = rows.iter().map(cells).collect();
    let mut widths = HEADER.map(str::len);
    for line in &table {
        for (w, cell) in widths.iter_mut().zip(line) {
            *w = (*w).max(cell.chars().count());
        }
    }

    let join = |line: &[String; 9], colors: [&str; 9]| {
        let mut out = String::new();
        for (i, cell) in line.iter().enumerate() {
            let w = widths[i];
            let padded = match i {
                8 => cell.clone(),
                0 | 1 => format!("{cell:<w$}"),
                _ => format!("{cell:>w$}"),
            };
            if i > 0 {
                out.push_str("  ");
            }
            if colors[i].is_empty() {
                out.push_str(&padded);
            } else {
                out.push_str(&format!("{}{padded}{ANSI_RESET}", colors[i]));
            }
        }
        out.push('\n');
        out
    };

    let header_color = if no_color { "" } else { ANSI_BOLD };
    let mut out = join(&HEADER.map(String::from), [header_color; 9]);
    for (row, line) in rows.iter().zip(&table) {
        let mut colors = [""; 9];
        if !no_color {
            let u = row.usage();
            colors[USE_COLUMN] = percent_color(u.and_then(Usage::percent));
            colors[IUSE_COLUMN] = percent_color(u.and_then(Usage::inode_percent));
        }
        out.push_str(&join(line, colors));
    }
    out
}

// Same thresholds as `Theme::usage_style`.
fn percent_color(value: Option<u8>) -> &'static str {
    match value {
        None => "",
        Some(85..) => ANSI_RED,
        Some(50..) => ANSI_YELLOW,
        Some(_) => ANSI_GREEN,
    }
}

/// Renders `rows` as a pretty-printed JSON array for `--json`.
pub fn render_json(rows: &[Row]) -> Result<String, String> {
    let values: Vec<_> = rows.iter().map(Row::to_json_value).collect();
    serde_json::to_string_pretty(&values).map_err(|e| format!("failed to serialize JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{MountEntry, Status};

    fn rows() -> Vec<Row> {
        let entry = MountEntry {
            id: 1,
            parent: 0,
            major: 8,
            minor: 1,
            target: "/mnt/\x1b[31mx\ny".into(),
            fstype: "ext4".into(),
            source: "/dev/sda1".into(),
        };
        let usage = Usage {
            block_size: 1024,
            blocks: 2048,
            blocks_free: 205,
            blocks_available: 205,
            inodes: 0,
            inodes_free: 0,
        };
        vec![
            Row {
                entry: entry.clone(),
                status: Status::Ready { usage, dev: 1 },
                rate: None,
            },
            Row {
                entry,
                status: Status::Timeout,
                rate: None,
            },
        ]
    }

    #[test]
    fn table_is_sanitized_and_marks_hung_mounts() {
        let out = render_table(&rows(), true);
        assert!(!out.contains('\x1b'));
        assert_eq!(out.lines().count(), 3);
        assert!(out.contains("2.0M"));
        assert!(out.contains("90%"));
        assert!(out.contains("(not responding)"));
        assert!(render_table(&rows(), false).contains(ANSI_RED));
    }

    #[test]
    fn json_has_numbers_and_nulls() {
        let json: serde_json::Value = serde_json::from_str(&render_json(&rows()).unwrap()).unwrap();
        assert_eq!(json[0]["use_percent"], 90);
        assert_eq!(json[0]["size"], 2 * 1024 * 1024);
        assert!(json[0]["inode_use_percent"].is_null());
        assert_eq!(json[1]["status"], "timeout");
        assert!(!json[0]["target"].as_str().unwrap().contains('\x1b'));
    }
}

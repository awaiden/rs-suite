//! `--list` table and `--json` array.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::local::{format_rfc3339, format_time};
use crate::model::Job;

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_RED: &str = "\x1b[31m";
const ANSI_YELLOW: &str = "\x1b[33m";

/// Table columns shared with the TUI.
pub const HEADERS: [&str; 6] = ["NEXT", "LAST", "RESULT", "SOURCE", "NAME", "SCHEDULE"];

/// The cells under [`HEADERS`]; unknown values show as `-`.
pub fn cells(job: &Job) -> [String; 6] {
    let time = |t: Option<i64>| t.map_or_else(|| "-".to_string(), format_time);
    [
        time(job.next),
        time(job.last),
        job.result.clone().unwrap_or_else(|| "-".to_string()),
        job.source.clone(),
        job.name.clone(),
        job.schedule.clone(),
    ]
}

/// Aligned table with the command last, so it is never padded.
pub fn render_table(jobs: &[Job], no_color: bool) -> String {
    let rows: Vec<_> = jobs.iter().map(cells).collect();
    let mut widths = HEADERS.map(str::len);
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }

    let mut out = String::new();
    let mut header = String::new();
    for (name, width) in HEADERS.iter().zip(widths) {
        let _ = write!(header, "{name:<width$}  ");
    }
    header.push_str("COMMAND");
    if no_color {
        let _ = writeln!(out, "{header}");
    } else {
        let _ = writeln!(out, "{ANSI_BOLD}{header}{ANSI_RESET}");
    }

    for (job, row) in jobs.iter().zip(&rows) {
        for (column, (cell, width)) in row.iter().zip(widths).enumerate() {
            let padded = format!("{cell:<width$}");
            let color = match cell.as_str() {
                _ if no_color || column != 2 => None,
                "-" => None,
                "success" => Some(ANSI_GREEN),
                "running" => Some(ANSI_YELLOW),
                _ => Some(ANSI_RED),
            };
            let _ = match color {
                Some(color) => write!(out, "{color}{padded}{ANSI_RESET}  "),
                None => write!(out, "{padded}  "),
            };
        }
        let _ = writeln!(out, "{}", job.command);
    }
    let noun = if jobs.len() == 1 { "job" } else { "jobs" };
    let _ = writeln!(out, "{} {noun} listed.", jobs.len());
    out
}

fn to_json(job: &Job) -> Value {
    json!({
        "source": job.source,
        "name": job.name,
        "schedule": job.schedule,
        "next": job.next.map(format_rfc3339),
        "last": job.last.map(format_rfc3339),
        "result": job.result,
        "command": job.command,
        "unit": job.unit,
        "user": job.user,
        "description": job.description,
    })
}

/// Pretty-printed JSON array, newline terminated.
pub fn render_json(jobs: &[Job]) -> String {
    let values: Vec<Value> = jobs.iter().map(to_json).collect();
    format!("{:#}\n", Value::Array(values))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Job> {
        vec![
            Job {
                source: "system".into(),
                name: "a.timer".into(),
                schedule: "daily".into(),
                next: Some(1_798_405_200),
                result: Some("exit-code".into()),
                command: "/bin/a".into(),
                unit: Some("a.service".into()),
                ..Job::default()
            },
            Job {
                source: "crontab".into(),
                name: "crontab:1".into(),
                schedule: "@reboot".into(),
                command: "/bin/b".into(),
                ..Job::default()
            },
        ]
    }

    #[test]
    fn table() {
        let plain = render_table(&sample(), true);
        assert!(!plain.contains('\x1b'));
        assert!(plain.starts_with("NEXT"));
        assert!(plain.contains("@reboot"));
        assert!(plain.ends_with("2 jobs listed.\n"));
        assert!(render_table(&sample(), false).contains(ANSI_RED));
    }

    #[test]
    fn json_array() {
        let parsed: Value = serde_json::from_str(&render_json(&sample())).unwrap();
        assert_eq!(parsed[0]["unit"], "a.service");
        assert!(parsed[0]["next"].as_str().unwrap().contains('T'));
        assert!(parsed[1]["next"].is_null());
        assert_eq!(parsed[1]["schedule"], "@reboot");
    }
}

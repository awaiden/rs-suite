//! Read-only collection of jobs from `systemctl`, `crontab -l` and the system cron files.

use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

use rs_common::sanitize_control_chars;

use crate::cron::{Schedule, Zone};
use crate::local::LocalZone;
use crate::model::{
    Job, parse_anacrontab, parse_crontab, parse_show, parse_timers, sort_jobs, timer_job,
};

/// Everything one scan found, plus what could not be read.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub jobs: Vec<Job>,
    pub warnings: Vec<String>,
}

/// Scans every source. A source that cannot be read adds a warning.
pub fn collect() -> Snapshot {
    let mut snapshot = Snapshot::default();
    for scope in ["system", "user"] {
        if let Err(err) = timers(scope, &mut snapshot.jobs) {
            snapshot.warnings.push(format!("{scope} timers: {err}"));
        }
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    user_crontab(now, &mut snapshot);
    cron_file(Path::new("/etc/crontab"), now, &mut snapshot);
    anacrontab("/etc/anacrontab", &mut snapshot);
    match std::fs::read_dir("/etc/cron.d") {
        Ok(entries) => {
            let mut paths: Vec<_> = entries
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| is_crontab_name(p))
                .collect();
            paths.sort();
            for path in paths {
                cron_file(&path, now, &mut snapshot);
            }
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => snapshot.warnings.push(format!("/etc/cron.d: {err}")),
    }

    snapshot.jobs.iter_mut().for_each(Job::sanitize);
    for warning in &mut snapshot.warnings {
        *warning = sanitize_control_chars(warning);
    }
    sort_jobs(&mut snapshot.jobs);
    snapshot
}

/// Cron skips editor and package-manager leftovers in `/etc/cron.d`.
fn is_crontab_name(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    !(name.starts_with(['.', '#'])
        || name.ends_with('~')
        || [
            ".rpmsave",
            ".rpmorig",
            ".rpmnew",
            ".dpkg-old",
            ".dpkg-dist",
            ".dpkg-new",
        ]
        .iter()
        .any(|suffix| name.ends_with(suffix)))
}

fn run(program: &str, args: &[&str]) -> Result<Output, String> {
    Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))
}

fn systemctl(scope: &str, args: &[&str]) -> Result<String, String> {
    let scope = format!("--{scope}");
    let mut full = vec![scope.as_str(), "--no-pager"];
    full.extend_from_slice(args);
    let out = run("systemctl", &full)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = stderr.lines().next().unwrap_or("").trim();
        return Err(if first.is_empty() {
            format!("systemctl failed with {}", out.status)
        } else {
            first.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn timers(scope: &str, jobs: &mut Vec<Job>) -> Result<(), String> {
    let rows = parse_timers(&systemctl(
        scope,
        &["list-timers", "--all", "--output=json"],
    )?)?;
    if rows.is_empty() {
        return Ok(());
    }
    // One `show` for all timers, then their services: blocks come back in argument order.
    let mut args = vec![
        "show",
        "--property=Description,TimersCalendar,TimersMonotonic,Result,ActiveState,SubState,ExecStart,ExecMainStartTimestamp",
        "--",
    ];
    args.extend(rows.iter().map(|r| r.unit.as_str()));
    args.extend(
        rows.iter()
            .map(|r| r.activates.as_str())
            .filter(|a| !a.is_empty()),
    );
    let mut blocks = parse_show(&systemctl(scope, &args)?).into_iter();
    let timer_props: Vec<_> = blocks.by_ref().take(rows.len()).collect();
    for (row, timer) in rows.into_iter().zip(timer_props) {
        let service = if row.activates.is_empty() {
            Default::default()
        } else {
            blocks.next().unwrap_or_default()
        };
        jobs.push(timer_job(scope, row, &timer, &service));
    }
    Ok(())
}

fn user_crontab(now: i64, snapshot: &mut Snapshot) {
    match run("crontab", &["-l"]) {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            add_crontab(
                "crontab", "crontab", &text, false, now, &LocalZone, snapshot,
            );
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if !stderr.contains("no crontab for") {
                snapshot
                    .warnings
                    .push(format!("crontab -l: {}", stderr.trim()));
            }
        }
        Err(err) => snapshot.warnings.push(err),
    }
}

fn anacrontab(source: &str, snapshot: &mut Snapshot) {
    match std::fs::read(source) {
        Ok(bytes) => {
            let (jobs, bad) = parse_anacrontab(source, &String::from_utf8_lossy(&bytes));
            snapshot.jobs.extend(jobs);
            let bad = bad.into_iter();
            snapshot
                .warnings
                .extend(bad.map(|line| format!("{source}:{line}: not an anacron line")));
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => snapshot.warnings.push(format!("{source}: {err}")),
    }
}

fn cron_file(path: &Path, now: i64, snapshot: &mut Snapshot) {
    let source = path.display().to_string();
    // Only regular files: opening a FIFO would block.
    let bytes = match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return,
        Ok(_) => std::fs::read(path),
        Err(err) => Err(err),
    };
    match bytes {
        Ok(bytes) => {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let text = String::from_utf8_lossy(&bytes);
            add_crontab(&source, &file, &text, true, now, &LocalZone, snapshot);
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => snapshot.warnings.push(format!("{source}: {err}")),
    }
}

/// Turns the lines of one crontab into jobs with their next run.
pub fn add_crontab(
    source: &str,
    file: &str,
    text: &str,
    system: bool,
    now: i64,
    zone: &impl Zone,
    snapshot: &mut Snapshot,
) {
    let (lines, bad) = parse_crontab(text, system);
    for line in bad {
        snapshot
            .warnings
            .push(format!("{source}:{line}: not a cron line"));
    }
    for entry in lines {
        let schedule = Schedule::parse(&entry.schedule);
        let next = match (&schedule, &entry.zone) {
            (None, _) => {
                snapshot.warnings.push(format!(
                    "{source}:{}: unsupported schedule `{}`",
                    entry.line, entry.schedule
                ));
                None
            }
            (Some(_), Some(tz)) => {
                snapshot.warnings.push(format!(
                    "{source}:{}: next run not computed for CRON_TZ={tz}",
                    entry.line
                ));
                None
            }
            (Some(schedule), None) => schedule.next_after(now, zone),
        };
        snapshot.jobs.push(Job {
            source: source.to_string(),
            name: format!("{file}:{}", entry.line),
            schedule: entry.schedule,
            next,
            command: entry.command,
            user: entry.user,
            ..Job::default()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crontab_problems_warn_and_keep_the_job() {
        let mut snapshot = Snapshot::default();
        let text = "0 * * * * ok\n99 * * * * bad\nshort\nCRON_TZ=UTC\n@daily zoned\n";
        add_crontab(
            "crontab",
            "crontab",
            text,
            false,
            0,
            &LocalZone,
            &mut snapshot,
        );
        assert_eq!(snapshot.jobs.len(), 3);
        assert_eq!(snapshot.jobs[0].name, "crontab:1");
        assert!(snapshot.jobs[0].next.is_some_and(|t| t > 0));
        assert_eq!(snapshot.jobs[1].next, None);
        assert_eq!(snapshot.jobs[2].next, None);
        assert_eq!(snapshot.warnings.len(), 3);
    }

    #[test]
    fn leftover_files_are_not_crontabs() {
        for name in ["0hourly", "sysstat", "a.cron"] {
            assert!(is_crontab_name(Path::new(name)), "{name}");
        }
        for name in [".placeholder", "x~", "#x#", "x.rpmnew", "x.dpkg-old"] {
            assert!(!is_crontab_name(Path::new(name)), "{name}");
        }
    }
}

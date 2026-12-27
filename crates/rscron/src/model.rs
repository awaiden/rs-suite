//! Jobs and the parsers for `systemctl` and crontab output.

use std::collections::HashMap;

use rs_common::sanitize_control_chars;
use serde_json::Value;

/// One systemd timer or cron line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Job {
    /// `system` or `user` for timers; `crontab` or the file path for cron.
    pub source: String,
    /// Timer unit name, or `file:line` for cron.
    pub name: String,
    pub schedule: String,
    /// Unix time of the next run, when known.
    pub next: Option<i64>,
    /// Unix time of the last run; cron keeps no history.
    pub last: Option<i64>,
    pub result: Option<String>,
    pub command: String,
    /// Unit a timer activates.
    pub unit: Option<String>,
    /// Account a system cron line runs as.
    pub user: Option<String>,
    pub description: Option<String>,
}

impl Job {
    /// Strips control characters from every externally sourced string.
    pub fn sanitize(&mut self) {
        let required = [
            &mut self.source,
            &mut self.name,
            &mut self.schedule,
            &mut self.command,
        ];
        let optional = [
            &mut self.result,
            &mut self.unit,
            &mut self.user,
            &mut self.description,
        ];
        for text in required.into_iter().chain(optional.into_iter().flatten()) {
            *text = sanitize_control_chars(text);
        }
    }

    /// Case-insensitive substring match on source, name, schedule, command and unit.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.to_lowercase();
        [
            &self.source,
            &self.name,
            &self.schedule,
            &self.command,
            self.unit.as_ref().unwrap_or(&self.name),
        ]
        .iter()
        .any(|text| text.to_lowercase().contains(&query))
    }
}

/// Soonest first; jobs without a next run go last.
pub fn sort_jobs(jobs: &mut [Job]) {
    jobs.sort_by(|a, b| {
        (a.next.is_none(), a.next, &a.source, &a.name).cmp(&(
            b.next.is_none(),
            b.next,
            &b.source,
            &b.name,
        ))
    });
}

/// One row of `systemctl list-timers --output=json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimerRow {
    pub unit: String,
    pub activates: String,
    pub next: Option<i64>,
    pub last: Option<i64>,
}

/// Parses `systemctl list-timers --output=json`; its times are microseconds, 0 or null if none.
pub fn parse_timers(json: &str) -> Result<Vec<TimerRow>, String> {
    let rows: Vec<Value> =
        serde_json::from_str(json).map_err(|e| format!("unreadable list-timers output: {e}"))?;
    let seconds = |v: &Value| {
        v.as_u64()
            .filter(|&us| us > 0 && us < u64::MAX)
            .map(|us| (us / 1_000_000) as i64)
    };
    Ok(rows
        .iter()
        .filter_map(|row| {
            Some(TimerRow {
                unit: row["unit"].as_str()?.to_string(),
                activates: row["activates"].as_str().unwrap_or_default().to_string(),
                next: seconds(&row["next"]),
                last: seconds(&row["last"]),
            })
        })
        .collect())
}

/// Properties of one unit from `systemctl show`; a property may repeat.
pub type Props = HashMap<String, Vec<String>>;

/// The properties asked of `systemctl show`.
pub const PROPERTIES: &str = "Id,Description,TimersCalendar,TimersMonotonic,Result,ActiveState,\
                              SubState,ExecStart,ExecMainStartTimestamp";

/// Splits `systemctl show a b c` output into one property map per unit, in argument order.
pub fn parse_show(text: &str) -> Vec<Props> {
    let mut blocks: Vec<Props> = Vec::new();
    let mut last = "";
    let mut blank = true;
    for line in text.lines() {
        let property = line
            .split_once('=')
            .filter(|(key, _)| PROPERTIES.split(',').any(|p| p == *key));
        if let Some((key, value)) = property {
            if blank {
                blocks.push(Props::new());
            }
            if let Some(props) = blocks.last_mut() {
                props
                    .entry(key.to_string())
                    .or_default()
                    .push(value.to_string());
            }
            last = key;
            blank = false;
        } else if line.is_empty() {
            blank = true;
        } else if let Some(value) = blocks
            .last_mut()
            .and_then(|props| props.get_mut(last)?.last_mut())
        {
            // Values are printed unescaped, so a script argument can span lines.
            value.push(' ');
            value.push_str(line);
            blank = false;
        }
    }
    blocks
}

fn first<'a>(props: &'a Props, key: &str) -> &'a str {
    props
        .get(key)
        .and_then(|v| v.first())
        .map_or("", String::as_str)
}

fn all<'a>(props: &'a Props, key: &str) -> impl Iterator<Item = &'a str> {
    props.get(key).into_iter().flatten().map(String::as_str)
}

/// The text between `start` and the next ` ; ` of a `{ a=1 ; b=2 }` property value.
fn part<'a>(value: &'a str, start: &str) -> Option<&'a str> {
    let rest = &value[value.find(start)? + start.len()..];
    Some(rest.split(" ; ").next().unwrap_or(rest))
}

/// `OnCalendar=` expressions and `On*Sec=` delays of a timer.
pub fn timer_schedule(props: &Props) -> String {
    let calendar =
        all(props, "TimersCalendar").filter_map(|v| Some(part(v, "OnCalendar=")?.to_string()));
    let monotonic = all(props, "TimersMonotonic").filter_map(|v| {
        let spec = part(v, "{ ")?;
        Some(spec.replacen("USec=", "=", 1))
    });
    calendar.chain(monotonic).collect::<Vec<_>>().join(", ")
}

/// The `ExecStart=` command lines of a service.
pub fn service_command(props: &Props) -> String {
    all(props, "ExecStart")
        .filter_map(|v| {
            // The command may itself contain ` ; `, so cut at the field that follows it.
            let rest = v.split_once("argv[]=")?.1;
            Some(rest.rsplit_once(" ; ignore_errors=").map_or(rest, |r| r.0))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// Outcome of the last run. systemd reports `success` for units that never ran, so that word
/// is only trusted together with a start timestamp.
pub fn service_result(props: &Props) -> Option<String> {
    let result = first(props, "Result");
    if first(props, "ActiveState") == "activating" || first(props, "SubState") == "running" {
        Some("running".to_string())
    } else if !result.is_empty() && result != "success" {
        Some(result.to_string())
    } else if !first(props, "ExecMainStartTimestamp").is_empty() {
        Some("success".to_string())
    } else {
        None
    }
}

/// Builds the job of one timer from its list row and the `show` output of both units.
pub fn timer_job(source: &str, row: TimerRow, timer: &Props, service: &Props) -> Job {
    let command = service_command(service);
    let description = first(timer, "Description");
    Job {
        source: source.to_string(),
        name: row.unit,
        schedule: timer_schedule(timer),
        next: row.next,
        last: row.last,
        result: service_result(service),
        command: if command.is_empty() {
            row.activates.clone()
        } else {
            command
        },
        unit: Some(row.activates),
        user: None,
        description: (!description.is_empty()).then(|| description.to_string()),
    }
}

/// One job line of a crontab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronLine {
    pub line: usize,
    pub schedule: String,
    pub user: Option<String>,
    pub command: String,
    /// `CRON_TZ` in effect for this line.
    pub zone: Option<String>,
}

/// Splits off the first whitespace-separated word.
fn word(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    if text.is_empty() {
        return None;
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    Some((&text[..end], text[end..].trim_start()))
}

/// Parses a crontab; `system` files carry a user column. Returns the jobs and the numbers of
/// lines too short to be one.
pub fn parse_crontab(text: &str, system: bool) -> (Vec<CronLine>, Vec<usize>) {
    let mut jobs = Vec::new();
    let mut bad = Vec::new();
    let mut zone = None;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // `NAME = value`: a job has whitespace before any `=` of its command.
        if let Some((name, value)) = line.split_once('=') {
            let name = name.trim_end();
            if !name.contains(char::is_whitespace) {
                if name == "CRON_TZ" {
                    let value = value.trim().trim_matches(['"', '\'']);
                    zone = (!value.is_empty()).then(|| value.to_string());
                }
                continue;
            }
        }
        // A leading `-` only silences cronie's syslog entry.
        let line = line.strip_prefix('-').unwrap_or(line);
        let parsed = (|| {
            let count = if line.starts_with('@') { 1 } else { 5 };
            let mut fields = Vec::with_capacity(count);
            let mut rest = line;
            for _ in 0..count {
                let (field, tail) = word(rest)?;
                fields.push(field);
                rest = tail;
            }
            let user = if system {
                let (user, tail) = word(rest)?;
                rest = tail;
                Some(user.to_string())
            } else {
                None
            };
            (!rest.is_empty()).then(|| CronLine {
                line: index + 1,
                schedule: fields.join(" "),
                user,
                command: rest.to_string(),
                zone: zone.clone(),
            })
        })();
        match parsed {
            Some(job) => jobs.push(job),
            None => bad.push(index + 1),
        }
    }
    (jobs, bad)
}

/// `period delay job-id command` lines of an anacrontab, and the numbers of unreadable lines.
/// Anacron picks the run time itself, so there is no next or last run to report.
pub fn parse_anacrontab(source: &str, text: &str) -> (Vec<Job>, Vec<usize>) {
    let mut jobs = Vec::new();
    let mut bad = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let environment = line
            .split_once('=')
            .is_some_and(|(name, _)| !name.trim_end().contains(char::is_whitespace));
        if line.is_empty() || line.starts_with('#') || environment {
            continue;
        }
        let parsed = (|| {
            let (period, rest) = word(line)?;
            let (delay, rest) = word(rest)?;
            let (name, command) = word(rest)?;
            delay.parse::<u32>().ok()?;
            let schedule = match period {
                "@daily" | "@weekly" | "@monthly" | "@yearly" | "@annually" => period.to_string(),
                "1" => "every day".to_string(),
                days => format!(
                    "every {} days",
                    days.parse::<u32>().ok().filter(|&d| d > 0)?
                ),
            };
            (!command.is_empty()).then(|| Job {
                source: source.to_string(),
                name: name.to_string(),
                schedule,
                command: command.to_string(),
                ..Job::default()
            })
        })();
        match parsed {
            Some(job) => jobs.push(job),
            None => bad.push(index + 1),
        }
    }
    (jobs, bad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anacrontab_jobs() {
        let text = "# c\nSHELL=/bin/sh\nSTART_HOURS_RANGE=3-22\n\
                    1\t5\tcron.daily\t\tnice run-parts /etc/cron.daily\n\
                    7 25 weekly x=1\n@monthly 45 cron.monthly run\nbroken 1\n";
        let (jobs, bad) = parse_anacrontab("/etc/anacrontab", text);
        let rows: Vec<_> = jobs
            .iter()
            .map(|j| (j.name.as_str(), j.schedule.as_str(), j.command.as_str()))
            .collect();
        assert_eq!(
            rows,
            [
                ("cron.daily", "every day", "nice run-parts /etc/cron.daily"),
                ("weekly", "every 7 days", "x=1"),
                ("cron.monthly", "@monthly", "run"),
            ]
        );
        assert_eq!(bad, [7]);
        assert!(jobs.iter().all(|j| j.next.is_none() && j.last.is_none()));
    }

    const TIMERS: &str = r#"[
      {"next":1798371621994766,"left":1,"last":0,"passed":0,"unit":"a.timer","activates":"a.service"},
      {"next":null,"left":null,"last":1798370873496180,"passed":1,"unit":"b.timer","activates":"b.service"}]"#;

    const SHOW: &str = "Id=a.timer\n\
Description=Daily thing\n\
TimersMonotonic={ OnUnitActiveUSec=1d ; next_elapse=0 }\n\
TimersMonotonic={ OnBootUSec=15min ; next_elapse=15min }\n\
\n\
Id=a.service\n\
Result=success\n\
ExecMainStartTimestamp=\n\
ExecStart={ path=/bin/a ; argv[]=/bin/a --x=1 ; ignore_errors=no ; pid=0 }\n\
ExecStart={ path=/bin/b ; argv[]=/bin/b ; ignore_errors=no ; pid=0 }\n";

    #[test]
    fn list_timers_json() {
        let rows = parse_timers(TIMERS).unwrap();
        assert_eq!(rows[0].next, Some(1_798_371_621));
        assert_eq!(rows[0].last, None);
        assert_eq!(rows[1].next, None);
        assert_eq!(rows[1].last, Some(1_798_370_873));
        assert!(parse_timers("garbage").is_err());
    }

    #[test]
    fn show_output_becomes_a_timer_job() {
        let blocks = parse_show(SHOW);
        assert_eq!(blocks.len(), 2);
        let row = parse_timers(TIMERS).unwrap().remove(0);
        let job = timer_job("system", row, &blocks[0], &blocks[1]);
        assert_eq!(job.schedule, "OnUnitActive=1d, OnBoot=15min");
        assert_eq!(job.command, "/bin/a --x=1; /bin/b");
        assert_eq!(job.result, None);
        assert_eq!(job.unit.as_deref(), Some("a.service"));
        assert_eq!(job.description.as_deref(), Some("Daily thing"));
    }

    #[test]
    fn commands_with_separators_and_blank_lines_stay_whole() {
        let blocks = parse_show(
            "Id=a.service\n\
ExecStart={ path=/bin/sh ; argv[]=/bin/sh -c a ; b\n\nc ; ignore_errors=no ; pid=0 }\n\
Result=success\n\nId=b.service\n",
        );
        assert_eq!(blocks.len(), 2);
        assert_eq!(service_command(&blocks[0]), "/bin/sh -c a ; b c");
        assert_eq!(first(&blocks[0], "Result"), "success");
    }

    #[test]
    fn calendar_schedule_and_results() {
        let timer = parse_show(
            "TimersCalendar={ OnCalendar=Sun *-*-* 01:00:00 ; next_elapse=Sun 2027-01-03 }\n",
        );
        assert_eq!(timer_schedule(&timer[0]), "Sun *-*-* 01:00:00");
        let result = |text: &str| service_result(&parse_show(text)[0]);
        assert_eq!(
            result("Result=success\nExecMainStartTimestamp=Sun 2026\n").as_deref(),
            Some("success")
        );
        assert_eq!(result("Result=exit-code\n").as_deref(), Some("exit-code"));
        assert_eq!(
            result("Result=success\nActiveState=activating\n").as_deref(),
            Some("running")
        );
        assert_eq!(result("Result=success\n"), None);
    }

    #[test]
    fn system_and_user_crontabs() {
        let system = "SHELL=/bin/bash\n\
# comment\n\
MAILTO = \"\"\n\
01 * * * * root run-parts /etc/cron.hourly\n\
-*/5 * * * *\tnobody  env A=1 cmd  x\n\
@daily root /bin/true\n\
CRON_TZ=Asia/Tokyo\n\
0 1 * * * root late\n\
1 2 3 * *\n";
        let (jobs, bad) = parse_crontab(system, true);
        assert_eq!(bad, [9]);
        assert_eq!(jobs.len(), 4);
        assert_eq!(jobs[0].line, 4);
        assert_eq!(jobs[0].schedule, "01 * * * *");
        assert_eq!(jobs[0].user.as_deref(), Some("root"));
        assert_eq!(jobs[0].command, "run-parts /etc/cron.hourly");
        assert_eq!(jobs[1].schedule, "*/5 * * * *");
        assert_eq!(jobs[1].command, "env A=1 cmd  x");
        assert_eq!(jobs[2].schedule, "@daily");
        assert_eq!(jobs[2].zone, None);
        assert_eq!(jobs[3].zone.as_deref(), Some("Asia/Tokyo"));

        let (jobs, bad) = parse_crontab("@reboot /bin/start --now\n", false);
        assert!(bad.is_empty());
        assert_eq!(jobs[0].user, None);
        assert_eq!(jobs[0].command, "/bin/start --now");
    }

    #[test]
    fn sorting_filtering_and_sanitizing() {
        let job = |name: &str, next| Job {
            name: name.into(),
            next,
            ..Job::default()
        };
        let mut jobs = vec![
            job("none", None),
            job("late", Some(9)),
            job("soon", Some(1)),
        ];
        sort_jobs(&mut jobs);
        let names: Vec<&str> = jobs.iter().map(|j| j.name.as_str()).collect();
        assert_eq!(names, ["soon", "late", "none"]);

        let mut evil = Job {
            command: "a\x1b[2Jb".into(),
            description: Some("c\x07".into()),
            ..Job::default()
        };
        evil.sanitize();
        assert_eq!(evil.command, "a [2Jb");
        assert_eq!(evil.description.as_deref(), Some("c "));
        assert!(evil.matches("[2JB"));
        assert!(!evil.matches("zzz"));
    }
}

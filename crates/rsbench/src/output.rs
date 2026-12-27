//! Text and JSON rendering of results.

use std::fmt::Write as _;

use rs_common::{fmt::format_kib, sanitize_control_chars};
use serde_json::json;

use crate::model::{Summary, fastest, speedup};

/// Formats seconds with a unit that keeps the number readable.
pub fn format_time(seconds: f64) -> String {
    if seconds >= 1.0 {
        format!("{seconds:.3} s")
    } else if seconds >= 1e-3 {
        format!("{:.1} ms", seconds * 1e3)
    } else {
        format!("{:.1} µs", seconds * 1e6)
    }
}

fn paint(text: &str, code: &str, color: bool) -> String {
    if color {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// The report block of one command; `number` starts at 1.
pub fn render_summary(number: usize, s: &Summary, color: bool) -> String {
    let title = format!("Benchmark {number}: {}", sanitize_control_chars(&s.command));
    let stddev = s.stddev.map_or("n/a".to_string(), format_time);
    let runs = if s.times.len() == 1 { "run" } else { "runs" };
    let mut out = format!(
        "{}\n  Time (mean ± σ):  {} ± {stddev}    [user: {}, system: {}]\n  \
         Range (min … max): {} … {}    {} {runs}\n  Max RSS:           {}\n",
        paint(&title, "1", color),
        paint(&format_time(s.mean), "32", color),
        format_time(s.user),
        format_time(s.system),
        format_time(s.min),
        format_time(s.max),
        s.times.len(),
        format_kib(s.max_rss_kib),
    );
    if s.failures > 0 {
        let warning = format!("  Warning: {} of the runs failed", s.failures);
        let _ = writeln!(out, "{}", paint(&warning, "33", color));
    }
    out
}

/// "X is N.NN times faster" lines; empty with fewer than two results.
pub fn render_comparison(results: &[Summary], color: bool) -> String {
    let Some(best) = fastest(results).filter(|_| results.len() > 1) else {
        return String::new();
    };
    let name = sanitize_control_chars(&results[best].command);
    let mut out = format!("{}\n", paint("Summary", "1", color));
    for (i, other) in results.iter().enumerate() {
        if i == best {
            continue;
        }
        let (ratio, error) = speedup(&results[best], other);
        let error = error.map_or(String::new(), |e| format!(" ± {e:.2}"));
        let _ = writeln!(
            out,
            "  {} is {}{error} times faster than {}",
            paint(&name, "32", color),
            paint(&format!("{ratio:.2}"), "1", color),
            sanitize_control_chars(&other.command),
        );
    }
    out
}

/// All results as pretty-printed JSON. Times are in seconds.
pub fn render_json(results: &[Summary]) -> String {
    let best = fastest(results);
    let values: Vec<_> = results
        .iter()
        .map(|s| {
            json!({
                "command": sanitize_control_chars(&s.command),
                "runs": s.times.len(),
                "mean": s.mean,
                "stddev": s.stddev,
                "min": s.min,
                "max": s.max,
                "user": s.user,
                "system": s.system,
                "max_rss_kib": s.max_rss_kib,
                "failures": s.failures,
                "times": s.times,
                // Mean time divided by the fastest mean: 1.0 for the fastest.
                "relative": best.map(|b| speedup(&results[b], s).0),
            })
        })
        .collect();
    format!("{:#}", json!({ "results": values }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Sample, summarize};

    fn result(command: &str, wall: f64, failures: u32) -> Summary {
        let sample = Sample {
            wall,
            user: 0.002,
            system: 0.0000015,
            max_rss_kib: 2048,
        };
        summarize(command, &[sample, sample], failures)
    }

    #[test]
    fn time_units() {
        assert_eq!(format_time(2.5), "2.500 s");
        assert_eq!(format_time(0.1003), "100.3 ms");
        assert_eq!(format_time(0.0000015), "1.5 µs");
    }

    #[test]
    fn text_report_is_sanitized() {
        let out = render_summary(1, &result("echo \x1b[31m", 0.1, 2), false);
        assert!(!out.contains('\x1b'));
        assert!(out.contains("Benchmark 1: echo  [31m"));
        assert!(out.contains("100.0 ms ± 0.0 µs"));
        assert!(out.contains("2 runs"));
        assert!(out.contains("Max RSS:           2MiB"));
        assert!(out.contains("2 of the runs failed"));
        assert!(render_summary(1, &result("a", 0.1, 0), true).contains("\x1b[32m"));
    }

    #[test]
    fn comparison_names_the_fastest() {
        let results = [result("slow", 0.3, 0), result("fast", 0.1, 0)];
        let out = render_comparison(&results, false);
        assert!(
            out.contains("fast is 3.00 ± 0.00 times faster than slow"),
            "{out}"
        );
        assert_eq!(render_comparison(&results[..1], false), "");
    }

    #[test]
    fn json_report() {
        let results = [result("slow", 0.3, 0), result("fast\u{9b}", 0.1, 0)];
        let out = render_json(&results);
        assert!(!out.contains('\u{9b}'));
        let value: serde_json::Value = serde_json::from_str(&out).expect("valid JSON");
        assert_eq!(value["results"][0]["command"], "slow");
        assert_eq!(value["results"][0]["runs"], 2);
        assert_eq!(value["results"][0]["max_rss_kib"], 2048);
        assert_eq!(value["results"][1]["relative"], 1.0);
    }
}

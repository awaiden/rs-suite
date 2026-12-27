//! Runs the `podman` / `docker` CLI directly, never through a shell.

use std::io::{self, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use clap::ValueEnum;
use rs_common::sanitize_control_chars;

use crate::model::{Action, Container, Stats, parse_containers, parse_stats};

const LOG_LINES: &str = "200";
/// The line limit alone does not bound memory: one line can be any size.
const LOG_BYTES: usize = 256 * 1024;

/// How long `ps`, `stats` and `logs` may take. Actions are not limited: a `stop` can be slow.
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);

/// What `drain` read from `child`'s pipes, or `None` if that took longer than `limit`.
/// Not joining the reader matters: rootless podman re-executes itself, and that process keeps
/// the pipes open after the one we can kill is gone.
fn drain_within<T: Send + 'static>(
    child: &mut Child,
    limit: Duration,
    drain: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    // A send only fails after the timeout, when nobody wants the result.
    thread::spawn(move || tx.send(drain()));
    let drained = rx.recv_timeout(limit).ok();
    if drained.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    drained
}

fn no_answer(limit: Duration) -> String {
    format!("no answer in {} s", limit.as_secs())
}

/// Drops terminal escape sequences, which would otherwise show up as `[32m` litter.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        match chars.next() {
            // CSI: parameters, then one final byte.
            Some('[') => {
                chars.by_ref().find(|c| ('@'..='~').contains(c));
            }
            // OSC (titles, links): ends at BEL or ESC \.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' {
                        break;
                    }
                    if c == '\x1b' {
                        chars.next();
                        break;
                    }
                }
            }
            // Character set selection takes one more byte.
            Some('(' | ')') => {
                chars.next();
            }
            _ => {}
        }
    }
    out
}

/// Reads to the end, keeping the last `max` bytes.
fn read_tail(reader: &mut impl Read, max: usize) -> std::io::Result<Vec<u8>> {
    let mut tail = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => tail.extend_from_slice(&chunk[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
        if tail.len() > 2 * max {
            tail.drain(..tail.len() - max);
        }
    }
    tail.drain(..tail.len().saturating_sub(max));
    Ok(tail)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Engine {
    Podman,
    Docker,
}

/// Ids are passed after `--`; this additionally refuses anything shaped like a flag.
fn check_id(id: &str) -> Result<&str, String> {
    let valid = id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
    valid.then_some(id).ok_or_else(|| {
        format!(
            "refusing invalid container id `{}`",
            sanitize_control_chars(id)
        )
    })
}

pub fn action_args(action: Action, id: &str) -> Result<[&str; 3], String> {
    Ok([action.as_str(), "--", check_id(id)?])
}

fn logs_args(id: &str) -> Result<[&str; 5], String> {
    Ok(["logs", "--tail", LOG_LINES, "--", check_id(id)?])
}

impl Engine {
    pub const fn program(self) -> &'static str {
        match self {
            Self::Podman => "podman",
            Self::Docker => "docker",
        }
    }

    /// Whether the engine binary is on `PATH`.
    pub fn installed(self) -> bool {
        std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join(self.program()).is_file())
        })
    }

    /// Podman when installed, else Docker.
    pub fn detect() -> Self {
        if Self::Podman.installed() {
            Self::Podman
        } else {
            Self::Docker
        }
    }

    const fn format(self) -> &'static str {
        match self {
            Self::Podman => "json",
            Self::Docker => "{{json .}}",
        }
    }

    fn output(self, args: &[&str], limit: Duration) -> Result<String, String> {
        let program = self.program();
        let fail = |e: io::Error| format!("cannot run {program}: {e}");
        let (mut out, out_writer) = io::pipe().map_err(fail)?;
        let (mut err, err_writer) = io::pipe().map_err(fail)?;
        // The temporary Command is dropped here, closing our write ends so the reads can end.
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(out_writer)
            .stderr(err_writer)
            .spawn()
            .map_err(fail)?;
        let drain = move || {
            let errors = thread::spawn(move || read_tail(&mut err, LOG_BYTES));
            let mut bytes = Vec::new();
            let read = out.read_to_end(&mut bytes).map(|_| bytes);
            (read, errors.join())
        };
        let Some((bytes, errors)) = drain_within(&mut child, limit, drain) else {
            return Err(format!("{program} {}: {}", args[0], no_answer(limit)));
        };
        let status = child.wait().map_err(fail)?;
        if status.success() {
            return Ok(String::from_utf8_lossy(&bytes.map_err(fail)?).into_owned());
        }
        let errors = errors.ok().and_then(Result::ok).unwrap_or_default();
        Err(format!(
            "{program} {}: {}",
            args[0],
            sanitize_control_chars(String::from_utf8_lossy(&errors).trim())
        ))
    }

    /// All containers, running or not.
    pub fn list(self) -> Result<Vec<Container>, String> {
        let args = ["ps", "--all", "--no-trunc", "--format", self.format()];
        parse_containers(&self.output(&args, QUERY_TIMEOUT)?)
    }

    /// Usage of the running containers.
    pub fn stats(self) -> Result<Vec<Stats>, String> {
        let args = ["stats", "--no-stream", "--format", self.format()];
        parse_stats(&self.output(&args, QUERY_TIMEOUT)?)
    }

    /// The last log lines, stdout and stderr interleaved as written.
    pub fn logs(self, id: &str) -> Result<Vec<String>, String> {
        let program = self.program();
        let args = logs_args(id)?;
        let fail = |e: io::Error| format!("cannot run {program}: {e}");
        let (mut reader, writer) = io::pipe().map_err(fail)?;
        // The temporary Command is dropped here, closing our write ends so the read can end.
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(fail)?)
            .stderr(writer)
            .spawn()
            .map_err(fail)?;
        let drain = move || read_tail(&mut reader, LOG_BYTES);
        let Some(bytes) = drain_within(&mut child, QUERY_TIMEOUT, drain) else {
            return Err(format!("{program} logs: {}", no_answer(QUERY_TIMEOUT)));
        };
        let status = child.wait().map_err(fail)?;
        let bytes = bytes.map_err(fail)?;
        let lines = String::from_utf8_lossy(&bytes)
            .lines()
            .map(|line| sanitize_control_chars(&strip_ansi(line)))
            .collect::<Vec<_>>();
        if status.success() {
            Ok(lines)
        } else {
            Err(format!("{program} logs: {}", lines.join(" ")))
        }
    }

    pub fn run(self, action: Action, id: &str) -> Result<(), String> {
        self.output(&action_args(action, id)?, Duration::MAX)
            .map(drop)
    }

    /// The command `run` would execute, for confirmation and dry-run.
    pub fn command_line(self, action: Action, id: &str) -> Result<String, String> {
        Ok(format!(
            "{} {}",
            self.program(),
            action_args(action, id)?.join(" ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences_are_stripped() {
        let line = "\x1b[1;32mok\x1b[0m \x1b]8;;http://x\x1b\\link\x1b]8;;\x07 \x1b(Bend [1] \x1b[";
        assert_eq!(strip_ansi(line), "ok link end [1] ");
    }

    #[test]
    fn a_stuck_engine_is_given_up_on() {
        // The background sleep stands for a re-executed podman that keeps the pipe open.
        let (mut reader, writer) = io::pipe().unwrap();
        let mut child = Command::new("sh")
            .args(["-c", "sleep 5 & wait"])
            .stdout(writer)
            .spawn()
            .unwrap();
        let start = std::time::Instant::now();
        let drain = move || read_tail(&mut reader, 10);
        assert!(drain_within(&mut child, Duration::from_millis(100), drain).is_none());
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn log_tail_is_bounded() {
        let input: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        for max in [10, 9000, 200_000] {
            let tail = read_tail(&mut input.as_slice(), max).unwrap();
            assert_eq!(tail, input[input.len().saturating_sub(max)..], "{max}");
        }
    }

    #[test]
    fn ids_cannot_become_flags() {
        assert_eq!(
            action_args(Action::Remove, "0eb0c60233f1").unwrap(),
            ["rm", "--", "0eb0c60233f1"]
        );
        assert_eq!(logs_args("web_1.a-b").unwrap()[3..], ["--", "web_1.a-b"]);
        for bad in ["", "-f", "--all", "a b", "a;rm", "$(id)", "_x", "a\n-f"] {
            assert!(action_args(Action::Stop, bad).is_err(), "{bad:?}");
            assert!(logs_args(bad).is_err(), "{bad:?}");
        }
    }
}

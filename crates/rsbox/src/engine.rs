//! Runs the `podman` / `docker` CLI directly, never through a shell.

use std::io::Read;
use std::process::{Command, Stdio};

use clap::ValueEnum;
use rs_common::sanitize_control_chars;

use crate::model::{Action, Container, Stats, parse_containers, parse_stats};

const LOG_LINES: &str = "200";
/// The line limit alone does not bound memory: one line can be any size.
const LOG_BYTES: usize = 256 * 1024;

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

    fn output(self, args: &[&str]) -> Result<String, String> {
        let program = self.program();
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("cannot run {program}: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "{program} {}: {}",
            args[0],
            sanitize_control_chars(stderr.trim())
        ))
    }

    /// All containers, running or not.
    pub fn list(self) -> Result<Vec<Container>, String> {
        let args = ["ps", "--all", "--no-trunc", "--format", self.format()];
        parse_containers(&self.output(&args)?)
    }

    /// Usage of the running containers.
    pub fn stats(self) -> Result<Vec<Stats>, String> {
        let args = ["stats", "--no-stream", "--format", self.format()];
        parse_stats(&self.output(&args)?)
    }

    /// The last log lines, stdout and stderr interleaved as written.
    pub fn logs(self, id: &str) -> Result<Vec<String>, String> {
        let program = self.program();
        let args = logs_args(id)?;
        let fail = |e: std::io::Error| format!("cannot run {program}: {e}");
        let (mut reader, writer) = std::io::pipe().map_err(fail)?;
        // The temporary Command is dropped here, closing our write ends so the read can end.
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .stdout(writer.try_clone().map_err(fail)?)
            .stderr(writer)
            .spawn()
            .map_err(fail)?;
        let bytes = read_tail(&mut reader, LOG_BYTES);
        let status = child.wait().map_err(fail)?;
        let bytes = bytes.map_err(fail)?;
        let lines = String::from_utf8_lossy(&bytes)
            .lines()
            .map(sanitize_control_chars)
            .collect::<Vec<_>>();
        if status.success() {
            Ok(lines)
        } else {
            Err(format!("{program} logs: {}", lines.join(" ")))
        }
    }

    pub fn run(self, action: Action, id: &str) -> Result<(), String> {
        self.output(&action_args(action, id)?).map(drop)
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

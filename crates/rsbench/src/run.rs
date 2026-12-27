//! Spawning a command and measuring it with `wait4`.

use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicI32, Ordering::SeqCst};
use std::time::Instant;

use crate::model::Sample;

/// Process group of the running command, 0 between runs.
static GROUP: AtomicI32 = AtomicI32::new(0);
/// Signal that asked us to stop, 0 if none.
static SIGNAL: AtomicI32 = AtomicI32::new(0);

/// The signal that interrupted the benchmark, if any.
pub fn interrupted() -> Option<i32> {
    Some(SIGNAL.load(SeqCst)).filter(|&s| s != 0)
}

fn kill_group() {
    let group = GROUP.load(SeqCst);
    if group > 0 {
        // SAFETY: kill is async-signal-safe and takes plain integers.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
}

extern "C" fn on_signal(signal: libc::c_int) {
    SIGNAL.store(signal, SeqCst);
    kill_group();
}

/// Makes Ctrl-C, Ctrl-\\, SIGTERM and SIGHUP kill the running command. Ignored signals stay ignored.
pub fn install_signal_handlers() {
    let handler = on_signal as *const () as libc::sighandler_t;
    for signal in [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only touches atomics and calls kill.
        unsafe {
            if libc::signal(signal, handler) == libc::SIG_IGN {
                libc::signal(signal, libc::SIG_IGN);
            }
        }
    }
}

/// Runs `command` once through `sh -c`, discarding its output.
///
/// The command gets its own process group so that an interrupt can kill everything it spawned.
pub fn run_once(command: &str) -> io::Result<(Sample, ExitStatus)> {
    let start = Instant::now();
    let child = Command::new("sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let pid = child.id() as libc::pid_t;
    GROUP.store(pid, SeqCst);
    // A signal that arrived during spawn saw no group to kill.
    if interrupted().is_some() {
        kill_group();
    }

    let mut status = 0;
    // SAFETY: rusage is plain integers, for which all-zero is valid.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    let mut wants_terminal = false;
    let waited = loop {
        // SAFETY: both pointers are valid for the duration of the call.
        if unsafe { libc::wait4(pid, &mut status, libc::WUNTRACED, &mut usage) } == pid {
            if !libc::WIFSTOPPED(status) {
                break Ok(());
            }
            // The command is in a background group, so reading the terminal (a password
            // prompt) stops it for good.
            if matches!(libc::WSTOPSIG(status), libc::SIGTTIN | libc::SIGTTOU) {
                wants_terminal = true;
                kill_group();
            }
            continue;
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            break Err(err);
        }
    };
    let wall = start.elapsed().as_secs_f64();
    GROUP.store(0, SeqCst);
    waited?;
    if wants_terminal {
        return Err(io::Error::other(
            "it tried to use the terminal (password prompt?); make it non-interactive",
        ));
    }

    let seconds = |t: libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    let sample = Sample {
        wall,
        user: seconds(usage.ru_utime),
        system: seconds(usage.ru_stime),
        max_rss_kib: rss_kib(usage.ru_maxrss as u64),
    };
    Ok((sample, ExitStatus::from_raw(status)))
}

/// `ru_maxrss` is in bytes on macOS and in KiB elsewhere.
fn rss_kib(max_rss: u64) -> u64 {
    if cfg!(target_os = "macos") {
        max_rss / 1024
    } else {
        max_rss
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_time_memory_and_exit_status() {
        let (sample, status) = run_once("sleep 0.1").expect("sh runs");
        assert!(status.success());
        assert!(sample.wall >= 0.1, "{sample:?}");
        assert!(sample.user + sample.system < 0.1, "{sample:?}");
        // A shell needs more than 100 KiB and far less than 1 GiB: catches a unit mix-up.
        assert!((100..1 << 20).contains(&sample.max_rss_kib), "{sample:?}");

        assert_eq!(run_once("exit 3").expect("sh runs").1.code(), Some(3));
        assert_eq!(run_once("kill -9 $$").expect("sh runs").1.signal(), Some(9));
    }
}

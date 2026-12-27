//! A signal to rsbench must take down everything the benchmarked command spawned.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn termination_leaves_no_children() {
    for signal in [libc::SIGTERM, libc::SIGQUIT] {
        interrupt_with(signal);
    }
}

fn interrupt_with(signal: libc::c_int) {
    let file = std::env::temp_dir().join(format!("rsbench-test-{}-{signal}", std::process::id()));
    // `$!` is a grandchild that ignores SIGINT, as background jobs of `sh` do.
    let script = format!("sleep 30 & echo $! > '{}'; wait", file.display());
    let mut bench = Command::new(env!("CARGO_BIN_EXE_rsbench"))
        .arg(script)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn rsbench");

    let grandchild: libc::pid_t = wait_for(|| {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| s.strip_suffix('\n')?.parse().ok())
    });
    // SAFETY: signals the process spawned above.
    unsafe { libc::kill(bench.id() as libc::pid_t, signal) };
    let status = wait_for(|| bench.try_wait().expect("try_wait"));
    let _ = std::fs::remove_file(&file);

    assert_eq!(status.code(), Some(128 + signal));
    // SAFETY: signal 0 only checks that the process exists.
    wait_for(|| (unsafe { libc::kill(grandchild, 0) } != 0).then_some(()));
}

#[test]
fn a_command_that_wants_the_terminal_fails_instead_of_hanging() {
    // The same stop signal the kernel sends a background group that reads the terminal.
    let mut bench = Command::new(env!("CARGO_BIN_EXE_rsbench"))
        .args(["--runs", "1", "kill -TTIN 0; true"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn rsbench");
    wait_for(|| bench.try_wait().expect("try_wait"));
    let output = bench.wait_with_output().expect("output");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("use the terminal"));
}

//! Everything that touches the system: `/proc` reads and `statvfs` on threads.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::{stat, statvfs};
use rustix::io::Errno;

use crate::model::{
    Counters, MountEntry, Status, Usage, parse_diskstats, parse_mountinfo, probed_targets,
};

/// How long a mount may take to answer before it is reported as not responding.
pub const TIMEOUT: Duration = Duration::from_secs(2);

/// Reads and parses `/proc/self/mountinfo`.
pub fn read_mounts() -> Result<Vec<MountEntry>, String> {
    // Lossy: one mount point with invalid UTF-8 must not hide all the others.
    let bytes = fs::read("/proc/self/mountinfo")
        .map_err(|e| format!("cannot read /proc/self/mountinfo: {e}"))?;
    Ok(parse_mountinfo(&String::from_utf8_lossy(&bytes)))
}

/// Reads I/O byte counters per block device; empty if `/proc/diskstats` is unavailable.
pub fn read_diskstats() -> Vec<Counters> {
    fs::read_to_string("/proc/diskstats")
        .map(|text| parse_diskstats(&text))
        .unwrap_or_default()
}

/// Kernel block device name behind a `/dev/...` source, following symlinks like
/// `/dev/mapper/*`. Needed for btrfs, whose mountinfo device number is anonymous.
pub fn device_name(source: &str) -> Option<String> {
    if !source.starts_with("/dev/") {
        return None;
    }
    let path = fs::canonicalize(source).ok()?;
    Some(path.file_name()?.to_string_lossy().into_owned())
}

fn probe_path(path: &str) -> Status {
    let result = statvfs(path).and_then(|vfs| Ok((vfs, stat(path)?.st_dev)));
    match result {
        Ok((v, dev)) => Status::Ready {
            usage: Usage {
                block_size: v.f_frsize,
                blocks: v.f_blocks,
                blocks_free: v.f_bfree,
                blocks_available: v.f_bavail,
                inodes: v.f_files,
                inodes_free: v.f_ffree,
            },
            dev,
        },
        Err(err) => Status::Failed {
            message: std::io::Error::from(err).to_string(),
            denied: matches!(err, Errno::ACCESS | Errno::PERM),
        },
    }
}

type ProbeFn = Arc<dyn Fn(&str) -> Status + Send + Sync>;

/// Runs `statvfs` on one thread per mount so a dead network mount blocks only its own
/// thread. A mount with a probe still in flight gets no second thread.
pub struct Prober {
    probe: ProbeFn,
    tx: Sender<(String, Status)>,
    rx: Receiver<(String, Status)>,
    pending: HashMap<String, Instant>,
    results: HashMap<String, Status>,
}

impl Default for Prober {
    fn default() -> Self {
        Self::new()
    }
}

impl Prober {
    pub fn new() -> Self {
        Self::with_probe(Arc::new(probe_path))
    }

    fn with_probe(probe: ProbeFn) -> Self {
        let (tx, rx) = channel();
        Self {
            probe,
            tx,
            rx,
            pending: HashMap::new(),
            results: HashMap::new(),
        }
    }

    /// Starts a probe for every mount worth probing.
    pub fn request_all(&mut self, entries: &[MountEntry], all: bool) {
        let targets: HashSet<&str> = probed_targets(entries, all).collect();
        self.results.retain(|t, _| targets.contains(t.as_str()));
        for target in targets {
            self.request(target);
        }
    }

    fn request(&mut self, target: &str) {
        if self.pending.contains_key(target) {
            return;
        }
        let (probe, tx, target) = (self.probe.clone(), self.tx.clone(), target.to_string());
        self.pending.insert(target.clone(), Instant::now());
        let spawned = thread::Builder::new().spawn({
            let target = target.clone();
            move || {
                let status = probe(&target);
                let _ = tx.send((target, status));
            }
        });
        if let Err(err) = spawned {
            self.accept(
                target,
                Status::Failed {
                    message: err.to_string(),
                    denied: false,
                },
            );
        }
    }

    fn accept(&mut self, target: String, status: Status) {
        self.pending.remove(&target);
        self.results.insert(target, status);
    }

    /// Collects finished probes without blocking.
    pub fn poll(&mut self) {
        while let Ok((target, status)) = self.rx.try_recv() {
            self.accept(target, status);
        }
    }

    /// Blocks until every probe finished, or for at most `timeout`.
    pub fn wait(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while !self.pending.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok((target, status)) => self.accept(target, status),
                Err(_) => break,
            }
        }
    }

    /// Latest state of `target`; a probe older than `timeout` wins over an old answer.
    pub fn status(&self, target: &str, timeout: Duration) -> Status {
        if self
            .pending
            .get(target)
            .is_some_and(|since| since.elapsed() >= timeout)
        {
            return Status::Timeout;
        }
        self.results.get(target).cloned().unwrap_or(Status::Loading)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn hung_mount_times_out_without_blocking_or_stacking_threads() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let mut prober = Prober::with_probe(Arc::new(move |path| {
            seen.fetch_add(1, Ordering::SeqCst);
            if path == "/hung" {
                thread::sleep(Duration::from_secs(60));
            }
            Status::Failed {
                message: "done".into(),
                denied: false,
            }
        }));
        let timeout = Duration::from_millis(100);
        let start = Instant::now();
        prober.request("/ok");
        prober.request("/hung");
        prober.wait(timeout);
        prober.request("/hung");
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(matches!(
            prober.status("/ok", timeout),
            Status::Failed { .. }
        ));
        assert_eq!(prober.status("/hung", timeout), Status::Timeout);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn probes_a_real_directory() {
        assert!(matches!(probe_path("/"), Status::Ready { .. }));
        assert!(matches!(
            probe_path("/no/such/rsdf"),
            Status::Failed { denied: false, .. }
        ));
    }
}

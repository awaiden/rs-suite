use std::collections::HashMap;

use rs_common::proc::unescape_octal;
use rs_common::sanitize_control_chars;
use serde_json::{Value, json};

/// One line of `/proc/self/mountinfo`, with octal escapes decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub id: u64,
    pub parent: u64,
    pub major: u32,
    pub minor: u32,
    pub target: String,
    pub fstype: String,
    pub source: String,
}

/// Parses `/proc/self/mountinfo`; malformed lines are skipped.
pub fn parse_mountinfo(text: &str) -> Vec<MountEntry> {
    text.lines().filter_map(parse_mount_line).collect()
}

fn parse_mount_line(line: &str) -> Option<MountEntry> {
    // Single-space split: an empty source is a real (empty) field.
    let (head, tail) = line.split_once(" - ")?;
    let mut head = head.split(' ');
    let id = head.next()?.parse().ok()?;
    let parent = head.next()?.parse().ok()?;
    let (major, minor) = head.next()?.split_once(':')?;
    let target = unescape_octal(head.nth(1)?);
    let mut tail = tail.split(' ');
    Some(MountEntry {
        id,
        parent,
        major: major.parse().ok()?,
        minor: minor.parse().ok()?,
        target,
        fstype: unescape_octal(tail.next()?),
        source: unescape_octal(tail.next()?),
    })
}

/// Mounts not covered by another mount on the same path. `autofs` is left out unless
/// `all`, since it holds no data of its own.
fn visible(entries: &[MountEntry], all: bool) -> impl Iterator<Item = &MountEntry> {
    entries.iter().filter(move |e| {
        (all || e.fstype != "autofs")
            && !entries
                .iter()
                .any(|o| o.parent == e.id && o.id != e.id && o.target == e.target)
    })
}

/// Mount points to run `statvfs` on. Never `autofs`: probing it triggers the automount.
pub fn probed_targets(entries: &[MountEntry], all: bool) -> impl Iterator<Item = &str> {
    visible(entries, all)
        .filter(|e| e.fstype != "autofs")
        .map(|e| e.target.as_str())
}

/// Raw `statvfs` numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub block_size: u64,
    pub blocks: u64,
    pub blocks_free: u64,
    pub blocks_available: u64,
    pub inodes: u64,
    pub inodes_free: u64,
}

impl Usage {
    pub fn size(&self) -> u64 {
        self.blocks.saturating_mul(self.block_size)
    }

    pub fn used(&self) -> u64 {
        self.blocks
            .saturating_sub(self.blocks_free)
            .saturating_mul(self.block_size)
    }

    pub fn available(&self) -> u64 {
        self.blocks_available.saturating_mul(self.block_size)
    }

    /// As `df`: used of what unprivileged users can reach, rounded up.
    pub fn percent(&self) -> Option<u8> {
        percent(self.used(), self.available())
    }

    pub fn inodes_used(&self) -> u64 {
        self.inodes.saturating_sub(self.inodes_free)
    }

    /// `None` for filesystems without a fixed inode table (btrfs, vfat).
    pub fn inode_percent(&self) -> Option<u8> {
        percent(self.inodes_used(), self.inodes_free)
    }
}

fn percent(used: u64, free: u64) -> Option<u8> {
    let total = u128::from(used) + u128::from(free);
    (total > 0).then(|| (u128::from(used) * 100).div_ceil(total) as u8)
}

/// Outcome of probing one mount point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Loading,
    Ready { usage: Usage, dev: u64 },
    Failed { message: String, denied: bool },
    Timeout,
}

/// Cumulative I/O of one block device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counters {
    pub major: u32,
    pub minor: u32,
    pub name: String,
    pub read_bytes: u64,
    pub written_bytes: u64,
}

/// Parses `/proc/diskstats`, whose sector counts are always in 512-byte units.
pub fn parse_diskstats(text: &str) -> Vec<Counters> {
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let sectors = |i: usize| f.get(i)?.parse::<u64>().ok()?.checked_mul(512);
            Some(Counters {
                major: f.first()?.parse().ok()?,
                minor: f.get(1)?.parse().ok()?,
                name: (*f.get(2)?).to_string(),
                read_bytes: sectors(5)?,
                written_bytes: sectors(9)?,
            })
        })
        .collect()
}

/// Read and write bytes per second for each device name present in both samples.
pub fn rates(prev: &[Counters], now: &[Counters], secs: f64) -> HashMap<String, (f64, f64)> {
    if secs <= 0.0 {
        return HashMap::new();
    }
    let prev: HashMap<&str, &Counters> = prev.iter().map(|c| (c.name.as_str(), c)).collect();
    now.iter()
        .filter_map(|c| {
            let p = prev.get(c.name.as_str())?;
            let rate = |new: u64, old: u64| new.saturating_sub(old) as f64 / secs;
            Some((
                c.name.clone(),
                (
                    rate(c.read_bytes, p.read_bytes),
                    rate(c.written_bytes, p.written_bytes),
                ),
            ))
        })
        .collect()
}

/// Diskstats name of the device under `entry`: by device number, else by `resolve`d source.
// shortcut: a multi-device btrfs shows only the I/O of the device named as source.
pub fn device_of(
    entry: &MountEntry,
    counters: &[Counters],
    resolve: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    counters
        .iter()
        .find(|c| c.major == entry.major && c.minor == entry.minor)
        .map(|c| c.name.clone())
        .or_else(|| resolve(&entry.source).filter(|n| counters.iter().any(|c| &c.name == n)))
}

/// One displayed mount.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub entry: MountEntry,
    pub status: Status,
    /// Read and write bytes per second (TUI only).
    pub rate: Option<(f64, f64)>,
}

impl Row {
    pub fn usage(&self) -> Option<&Usage> {
        match &self.status {
            Status::Ready { usage, .. } => Some(usage),
            _ => None,
        }
    }

    /// Why there are no numbers, if the mount is in trouble.
    pub fn note(&self) -> Option<String> {
        match &self.status {
            Status::Timeout => Some("not responding".into()),
            Status::Failed { message, .. } => Some(sanitize_control_chars(message)),
            Status::Loading | Status::Ready { .. } => None,
        }
    }

    pub fn to_json_value(&self) -> Value {
        let u = self.usage();
        let state = match self.status {
            Status::Ready { .. } => "ok",
            Status::Failed { .. } => "error",
            Status::Timeout => "timeout",
            // Autofs is never probed.
            Status::Loading => "unprobed",
        };
        json!({
            "source": sanitize_control_chars(&self.entry.source),
            "target": sanitize_control_chars(&self.entry.target),
            "fstype": sanitize_control_chars(&self.entry.fstype),
            "size": u.map(Usage::size),
            "used": u.map(Usage::used),
            "available": u.map(Usage::available),
            "use_percent": u.and_then(Usage::percent),
            "inodes": u.map(|u| u.inodes),
            "inodes_used": u.map(Usage::inodes_used),
            "inodes_free": u.map(|u| u.inodes_free),
            "inode_use_percent": u.and_then(Usage::inode_percent),
            "status": state,
            "error": self.note(),
        })
    }
}

/// Builds the rows to show. Without `all`, drops what `df` drops: empty (pseudo)
/// filesystems, unreadable ones, and repeated mounts of one device.
pub fn snapshot(
    entries: &[MountEntry],
    status_of: impl Fn(&MountEntry) -> Status,
    all: bool,
) -> Vec<Row> {
    let mut rows: Vec<Row> = visible(entries, all)
        .map(|e| Row {
            entry: e.clone(),
            status: if e.fstype == "autofs" {
                Status::Loading
            } else {
                status_of(e)
            },
            rate: None,
        })
        .collect();
    if all {
        return rows;
    }
    rows.retain(|r| match &r.status {
        Status::Ready { usage, .. } => usage.blocks > 0,
        Status::Failed { denied, .. } => !denied,
        Status::Loading | Status::Timeout => true,
    });
    // Same st_dev is the same filesystem view (bind mount); keep the shortest path.
    let mut best: HashMap<u64, (usize, String)> = HashMap::new();
    for r in &rows {
        if let Status::Ready { dev, .. } = r.status {
            let found = (r.entry.target.len(), r.entry.target.clone());
            let kept = best.entry(dev).or_insert_with(|| found.clone());
            if found.0 < kept.0 {
                *kept = found;
            }
        }
    }
    rows.retain(|r| match r.status {
        Status::Ready { dev, .. } => best[&dev].1 == r.entry.target,
        _ => true,
    });
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOUNTS: &str = "\
46 1 0:38 /root / rw shared:1 - btrfs /dev/nvme0n1p2 rw
61 46 0:38 /home /home rw shared:2 - btrfs /dev/nvme0n1p2 rw
2 46 0:36 / /proc/sys/fs/binfmt_misc rw - autofs systemd-1 rw
1010 2 0:90 / /proc/sys/fs/binfmt_misc rw shared:9 - binfmt_misc binfmt_misc rw
70 46 259:3 / /mnt/my\\040disk rw - ext4 /dev/nvme0n1p3 rw
71 46 259:3 /sub /srv/bind/deeper rw - ext4 /dev/nvme0n1p3 rw
80 46 0:99 / /net rw - autofs auto.net rw
garbage line
";

    fn ready(blocks: u64, dev: u64) -> Status {
        Status::Ready {
            usage: Usage {
                block_size: 4096,
                blocks,
                ..Usage::default()
            },
            dev,
        }
    }

    fn status(e: &MountEntry) -> Status {
        match e.target.as_str() {
            "/" => ready(100, 1),
            "/home" => ready(100, 2),
            "/proc/sys/fs/binfmt_misc" => ready(0, 3),
            _ => ready(50, 4),
        }
    }

    fn targets(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.entry.target.as_str()).collect()
    }

    #[test]
    fn parses_mountinfo_with_escapes_and_optional_fields() {
        let m = parse_mountinfo(MOUNTS);
        assert_eq!(m.len(), 7);
        assert_eq!(m[4].target, "/mnt/my disk");
        assert_eq!((m[4].major, m[4].minor), (259, 3));
        assert_eq!(m[0].fstype, "btrfs");
        assert_eq!(m[0].source, "/dev/nvme0n1p2");
    }

    #[test]
    fn hides_pseudo_covered_and_bind_mounts_unless_all() {
        let m = parse_mountinfo(MOUNTS);
        let rows = snapshot(&m, status, false);
        assert_eq!(targets(&rows), ["/", "/home", "/mnt/my disk"]);
        let rows = snapshot(&m, status, true);
        assert_eq!(rows.len(), 6, "only the covered autofs is gone");
        assert!(probed_targets(&m, true).all(|t| t != "/net"));
    }

    #[test]
    fn keeps_hung_mounts_and_hides_denied_ones() {
        let m = parse_mountinfo(MOUNTS);
        let rows = snapshot(
            &m,
            |e| match e.target.as_str() {
                "/" => Status::Timeout,
                _ => Status::Failed {
                    message: "denied".into(),
                    denied: true,
                },
            },
            false,
        );
        assert_eq!(targets(&rows), ["/"]);
        assert_eq!(rows[0].note().as_deref(), Some("not responding"));
        assert_eq!(rows[0].to_json_value()["status"], "timeout");
        assert!(rows[0].to_json_value()["size"].is_null());
    }

    #[test]
    fn computes_usage_like_df() {
        // `/boot` of an ext4 disk with reserved blocks.
        let u = Usage {
            block_size: 4096,
            blocks: 498_138,
            blocks_free: 324_640,
            blocks_available: 294_330,
            inodes: 131_072,
            inodes_free: 131_034,
        };
        assert_eq!(u.size() / 1024, 1_992_552);
        assert_eq!(u.used() / 1024, 693_992);
        assert_eq!(u.available() / 1024, 1_177_320);
        assert_eq!(u.percent(), Some(38));
        assert_eq!(u.inodes_used(), 38);
        assert_eq!(u.inode_percent(), Some(1));
        assert_eq!(Usage::default().percent(), None);
        assert_eq!(Usage::default().inode_percent(), None);
    }

    #[test]
    fn diskstats_rates_and_device_lookup() {
        let before = parse_diskstats(
            " 259 2 nvme0n1p2 1 0 100 0 1 0 200 0 0 0 0\n 259 3 nvme0n1p3 0 0 0 0 0 0 0 0\nbad\n",
        );
        let after = parse_diskstats(" 259 2 nvme0n1p2 2 0 104 0 2 0 216 0 0 0 0\n");
        assert_eq!(before.len(), 2);
        assert_eq!(before[0].read_bytes, 51_200);
        let r = rates(&before, &after, 2.0);
        assert_eq!(r["nvme0n1p2"], (1024.0, 4096.0));
        assert!(rates(&before, &after, 0.0).is_empty());

        let m = parse_mountinfo(MOUNTS);
        let resolve = |s: &str| s.strip_prefix("/dev/").map(str::to_string);
        // btrfs has an anonymous device number, so the source decides.
        assert_eq!(
            device_of(&m[0], &before, resolve).as_deref(),
            Some("nvme0n1p2")
        );
        assert_eq!(
            device_of(&m[4], &before, |_| None).as_deref(),
            Some("nvme0n1p3")
        );
        assert_eq!(device_of(&m[2], &before, resolve), None);
    }
}

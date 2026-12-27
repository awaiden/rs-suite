//! Reads `<root>/class/hwmon` and `<root>/class/power_supply`.
//!
//! Missing or failing attribute files are normal and never an error.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use rs_common::sanitize_control_chars;

use crate::model::{Kind, Reading, Snapshot, Supply};

/// hwmon attribute prefix, kind and divisor to display units.
const CHANNELS: [(&str, Kind, f64); 5] = [
    ("temp", Kind::Temp, 1e3),
    ("fan", Kind::Fan, 1.0),
    ("in", Kind::Voltage, 1e3),
    ("curr", Kind::Current, 1e3),
    ("power", Kind::Power, 1e6),
];

/// Takes one snapshot of all sensors below the sysfs `root`.
pub fn collect(root: &Path) -> Snapshot {
    let mut snapshot = Snapshot::default();
    read_hwmon(&root.join("class/hwmon"), &mut snapshot.readings);
    read_supplies(&root.join("class/power_supply"), &mut snapshot);
    // Stable: channels of one kind keep their index order.
    snapshot
        .readings
        .sort_by(|a, b| (&a.chip, a.kind).cmp(&(&b.chip, b.kind)));
    snapshot
}

fn text(dir: &Path, name: &str) -> Option<String> {
    let raw = fs::read_to_string(dir.join(name)).ok()?;
    let clean = sanitize_control_chars(raw.trim());
    (!clean.is_empty()).then_some(clean)
}

fn number(dir: &Path, name: &str) -> Option<f64> {
    text(dir, name)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn entries(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut list: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    list.sort();
    list
}

/// Drops "not set" placeholders: zero, negative, or absurd temperatures (NVMe reports 65261.85).
fn threshold(kind: Kind, value: f64) -> Option<f64> {
    (value > 0.0 && (kind != Kind::Temp || value < 1000.0)).then_some(value)
}

fn read_hwmon(dir: &Path, out: &mut Vec<Reading>) {
    let chips: Vec<(String, String, PathBuf)> = entries(dir)
        .into_iter()
        .map(|(entry, path)| {
            let name = text(&path, "name").unwrap_or_else(|| sanitize_control_chars(&entry));
            let device = fs::canonicalize(path.join("device"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or(entry);
            (name, sanitize_control_chars(&device), path)
        })
        .collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for (name, ..) in &chips {
        *count.entry(name).or_default() += 1;
    }

    for (name, device, path) in &chips {
        let chip = if count[name.as_str()] > 1 {
            format!("{name} ({device})")
        } else {
            name.clone()
        };
        let files: BTreeSet<String> = entries(path).into_iter().map(|(n, _)| n).collect();
        for (prefix, kind, divisor) in CHANNELS {
            let indices: BTreeSet<u32> = files
                .iter()
                .filter_map(|file| {
                    let (index, attr) = file.strip_prefix(prefix)?.split_once('_')?;
                    let is_value = attr == "input" || (kind == Kind::Power && attr == "average");
                    is_value.then(|| index.parse().ok()).flatten()
                })
                .collect();
            for index in indices {
                let channel = format!("{prefix}{index}");
                let scaled =
                    |attr: &str| number(path, &format!("{channel}_{attr}")).map(|v| v / divisor);
                let limit = |attr: &str| scaled(attr).and_then(|v| threshold(kind, v));
                out.push(Reading {
                    id: format!("hwmon/{name}/{device}/{channel}"),
                    chip: chip.clone(),
                    label: text(path, &format!("{channel}_label")).unwrap_or(channel.clone()),
                    kind,
                    value: scaled("input").or_else(|| scaled("average")),
                    // `fanN_max` is the fan's top speed, not a warning level.
                    high: limit("max").filter(|_| kind != Kind::Fan),
                    crit: limit("crit"),
                    min: None,
                    max: None,
                });
            }
        }
    }
}

fn read_supplies(dir: &Path, out: &mut Snapshot) {
    for (entry, path) in entries(dir) {
        let name = sanitize_control_chars(&entry);
        let kind = text(&path, "type").unwrap_or_else(|| "Unknown".to_string());
        let ratio = |unit: &str| {
            let full = number(&path, &format!("{unit}_full"))?;
            let design = number(&path, &format!("{unit}_full_design"))?;
            (design > 0.0).then_some(full / design * 100.0)
        };
        out.supplies.push(Supply {
            name: name.clone(),
            kind: kind.clone(),
            status: text(&path, "status"),
            online: number(&path, "online").map(|v| v != 0.0),
            capacity: number(&path, "capacity"),
            health: ratio("energy").or_else(|| ratio("charge")),
            cycles: number(&path, "cycle_count").map(|v| v as u64),
        });

        let has = |attr: &str| path.join(attr).exists();
        let mut push = |label: &str, kind: Kind, value: Option<f64>| {
            out.readings.push(Reading {
                id: format!("supply/{name}/{label}"),
                chip: name.clone(),
                label: label.to_string(),
                kind,
                value,
                high: None,
                crit: None,
                min: None,
                max: None,
            });
        };
        if has("capacity") {
            push("charge", Kind::Charge, number(&path, "capacity"));
        }
        let volts = number(&path, "voltage_now").map(|v| v / 1e6);
        let amps = number(&path, "current_now").map(|v| v / 1e6);
        if has("power_now") {
            let watts = number(&path, "power_now").map(|v| v / 1e6);
            push("power", Kind::Power, watts);
        } else if kind == "Battery" && has("voltage_now") && has("current_now") {
            let watts = volts.zip(amps).map(|(v, a)| (v * a).abs());
            push("power", Kind::Power, watts);
        }
        // A supply with its own hwmon child already lists these under class/hwmon.
        if entries(&path).iter().any(|(n, _)| n.starts_with("hwmon")) {
            continue;
        }
        if has("voltage_now") {
            push("voltage", Kind::Voltage, volts);
        }
        if has("current_now") {
            push("current", Kind::Current, amps);
        }
        if has("temp") {
            // power_supply temperatures are in tenths of a degree.
            push("temp", Kind::Temp, number(&path, "temp").map(|v| v / 10.0));
        }
    }
}

/// A throwaway sysfs tree for tests.
#[cfg(test)]
pub(crate) mod fake {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    pub struct Tree(pub PathBuf);

    impl Tree {
        pub fn new(files: &[(&str, &str)]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let tree = Self(std::env::temp_dir().join(format!(
                "rssens-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            )));
            for (path, content) in files {
                tree.write(path, content);
            }
            tree
        }

        pub fn write(&self, path: &str, content: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, content).expect("write");
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Level;

    fn find<'a>(s: &'a Snapshot, chip: &str, label: &str) -> &'a Reading {
        s.readings
            .iter()
            .find(|r| r.chip == chip && r.label == label)
            .unwrap_or_else(|| panic!("no {chip}/{label} in {:?}", s.readings))
    }

    #[test]
    fn reads_hwmon_channels_with_thresholds_and_failures() {
        let tree = fake::Tree::new(&[
            ("class/hwmon/hwmon0/name", "nvme\n"),
            ("class/hwmon/hwmon0/temp1_input", "83000\n"),
            ("class/hwmon/hwmon0/temp1_label", "Com\x1b[31mposite\n"),
            ("class/hwmon/hwmon0/temp1_max", "82850\n"),
            ("class/hwmon/hwmon0/temp1_crit", "84850\n"),
            ("class/hwmon/hwmon0/temp2_input", "garbage\n"),
            ("class/hwmon/hwmon0/temp2_max", "65261850\n"),
            ("class/hwmon/hwmon0/temp10_input", "-5000\n"),
            ("class/hwmon/hwmon0/fan1_input", "3100\n"),
            ("class/hwmon/hwmon0/fan1_max", "3100\n"),
            ("class/hwmon/hwmon0/in0_input", "11751\n"),
            ("class/hwmon/hwmon0/in0_max", "0\n"),
            ("class/hwmon/hwmon0/curr1_input", "1500\n"),
            ("class/hwmon/hwmon0/power1_average", "12500000\n"),
            ("class/hwmon/hwmon0/pwm1_enable", "2\n"),
            ("class/hwmon/hwmon1/name", "empty\n"),
        ]);
        let s = collect(&tree.0);
        assert!(s.supplies.is_empty());
        let labels: Vec<_> = s.readings.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Com [31mposite",
                "temp2",
                "temp10",
                "fan1",
                "in0",
                "curr1",
                "power1"
            ]
        );

        let composite = find(&s, "nvme", "Com [31mposite");
        assert_eq!(composite.value, Some(83.0));
        assert_eq!(composite.level(), Level::High);
        let broken = find(&s, "nvme", "temp2");
        assert_eq!((broken.value, broken.high), (None, None));
        assert_eq!(find(&s, "nvme", "temp10").value, Some(-5.0));
        let fan = find(&s, "nvme", "fan1");
        assert_eq!((fan.value, fan.level()), (Some(3100.0), Level::Normal));
        let rail = find(&s, "nvme", "in0");
        assert_eq!((rail.value, rail.high), (Some(11.751), None));
        assert_eq!(find(&s, "nvme", "curr1").value, Some(1.5));
        assert_eq!(find(&s, "nvme", "power1").value, Some(12.5));
    }

    #[test]
    fn duplicate_chip_names_get_the_device_suffix() {
        let tree = fake::Tree::new(&[
            ("class/hwmon/hwmon0/name", "nvme"),
            ("class/hwmon/hwmon0/temp1_input", "1000"),
            ("class/hwmon/hwmon1/name", "nvme"),
            ("class/hwmon/hwmon1/temp1_input", "2000"),
            ("devices/nvme0/x", ""),
        ]);
        std::os::unix::fs::symlink(
            tree.0.join("devices/nvme0"),
            tree.0.join("class/hwmon/hwmon0/device"),
        )
        .expect("symlink");
        let s = collect(&tree.0);
        assert_eq!(find(&s, "nvme (nvme0)", "temp1").value, Some(1.0));
        assert_eq!(find(&s, "nvme (hwmon1)", "temp1").value, Some(2.0));
    }

    #[test]
    fn reads_power_supplies_without_duplicating_hwmon() {
        let bat = "class/power_supply/BAT0";
        let tree = fake::Tree::new(&[
            (&format!("{bat}/type"), "Battery"),
            (&format!("{bat}/status"), "Discharging"),
            (&format!("{bat}/capacity"), "80"),
            (&format!("{bat}/charge_full"), "2751000"),
            (&format!("{bat}/charge_full_design"), "4110000"),
            (&format!("{bat}/cycle_count"), "7"),
            (&format!("{bat}/voltage_now"), "12000000"),
            (&format!("{bat}/current_now"), "-1500000"),
            (&format!("{bat}/temp"), "312"),
            ("class/power_supply/AC/type", "Mains"),
            ("class/power_supply/AC/online", "1"),
        ]);
        let s = collect(&tree.0);
        assert_eq!(s.supplies[0].summary(), "AC  Mains  online");
        assert_eq!(
            s.supplies[1].summary(),
            "BAT0  Battery  Discharging  80%  health 67%  cycles 7"
        );
        assert_eq!(find(&s, "BAT0", "charge").value, Some(80.0));
        assert_eq!(find(&s, "BAT0", "power").value, Some(18.0));
        assert_eq!(find(&s, "BAT0", "voltage").value, Some(12.0));
        assert_eq!(find(&s, "BAT0", "current").value, Some(-1.5));
        assert_eq!(find(&s, "BAT0", "temp").value, Some(31.2));

        tree.write(&format!("{bat}/hwmon2/name"), "BAT0");
        let labels: Vec<_> = collect(&tree.0)
            .readings
            .into_iter()
            .map(|r| r.label)
            .collect();
        assert_eq!(labels, ["power", "charge"]);
    }

    #[test]
    fn missing_tree_is_empty() {
        let s = collect(Path::new("/nonexistent-rssens"));
        assert!(s.readings.is_empty() && s.supplies.is_empty());
    }
}

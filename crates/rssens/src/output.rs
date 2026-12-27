use std::fmt::Write as _;

use serde_json::json;

use crate::model::{Level, Snapshot};

const ANSI_RESET: &str = "\x1b[0m";
const ANSI_BOLD: &str = "\x1b[1m";
const ANSI_GREEN: &str = "\x1b[32m";
const ANSI_YELLOW: &str = "\x1b[33m";
const ANSI_RED: &str = "\x1b[31m";

/// Renders the aligned table for `--list`. Strings were sanitized when read.
pub fn render_table(snapshot: &Snapshot, no_color: bool) -> String {
    let paint = |code: &str, text: String| {
        if no_color {
            text
        } else {
            format!("{code}{text}{ANSI_RESET}")
        }
    };
    let width = |title: &str, values: &mut dyn Iterator<Item = &String>| {
        values
            .map(|v| v.chars().count())
            .fold(title.len(), usize::max)
    };
    let chip = width("CHIP", &mut snapshot.readings.iter().map(|r| &r.chip));
    let label = width("SENSOR", &mut snapshot.readings.iter().map(|r| &r.label));

    let mut out = String::new();
    let header = format!(
        "{:<chip$}  {:<label$}  {:>10}  {:>10}  {:>10}  STATE",
        "CHIP", "SENSOR", "VALUE", "HIGH", "CRIT"
    );
    let _ = writeln!(out, "{}", paint(ANSI_BOLD, header));
    for r in &snapshot.readings {
        let color = match r.level() {
            Level::Normal => ANSI_GREEN,
            Level::High => ANSI_YELLOW,
            Level::Critical => ANSI_RED,
        };
        let value = paint(color, format!("{:>10}", r.kind.format(r.value)));
        let line = format!(
            "{:<chip$}  {:<label$}  {value}  {:>10}  {:>10}  {}",
            r.chip,
            r.label,
            r.kind.format(r.high),
            r.kind.format(r.crit),
            r.level().marker(),
        );
        let _ = writeln!(out, "{}", line.trim_end());
    }
    if snapshot.readings.is_empty() {
        let _ = writeln!(out, "No sensors found.");
    }
    if !snapshot.supplies.is_empty() {
        let _ = writeln!(out, "\n{}", paint(ANSI_BOLD, "POWER SUPPLIES".to_string()));
        for supply in &snapshot.supplies {
            let _ = writeln!(out, "{}", supply.summary());
        }
    }
    out
}

/// Renders the snapshot as a pretty-printed JSON object for `--json`.
pub fn render_json(snapshot: &Snapshot) -> Result<String, String> {
    let sensors: Vec<_> = snapshot
        .readings
        .iter()
        .map(|r| {
            json!({
                "chip": r.chip,
                "label": r.label,
                "kind": r.kind.name(),
                "unit": r.kind.unit(),
                "value": r.value,
                "high": r.high,
                "critical": r.crit,
                "state": match r.level() {
                    Level::Normal => "normal",
                    Level::High => "high",
                    Level::Critical => "critical",
                },
            })
        })
        .collect();
    let supplies: Vec<_> = snapshot
        .supplies
        .iter()
        .map(|s| {
            json!({
                "name": s.name,
                "type": s.kind,
                "status": s.status,
                "online": s.online,
                "capacity_percent": s.capacity,
                "health_percent": s.health,
                "cycle_count": s.cycles,
            })
        })
        .collect();
    serde_json::to_string_pretty(&json!({ "sensors": sensors, "power_supplies": supplies }))
        .map(|text| text + "\n")
        .map_err(|e| format!("failed to serialize JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::{collect, fake};

    fn sample() -> Snapshot {
        let tree = fake::Tree::new(&[
            ("class/hwmon/hwmon0/name", "coretemp"),
            ("class/hwmon/hwmon0/temp1_input", "90000"),
            ("class/hwmon/hwmon0/temp1_max", "80000"),
            ("class/hwmon/hwmon0/temp1_crit", "100000"),
            ("class/power_supply/AC/type", "Mains"),
            ("class/power_supply/AC/online", "0"),
        ]);
        collect(&tree.0)
    }

    #[test]
    fn table_plain_and_colored() {
        let plain = render_table(&sample(), true);
        assert!(!plain.contains('\x1b'));
        assert!(plain.contains("coretemp  temp1      90.0 °C     80.0 °C    100.0 °C  HIGH"));
        assert!(plain.contains("AC  Mains  offline"));
        assert!(render_table(&sample(), false).contains(ANSI_YELLOW));
        assert!(render_table(&Snapshot::default(), true).contains("No sensors found."));
    }

    #[test]
    fn json_has_sensors_and_supplies() {
        let text = render_json(&sample()).expect("serialize");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
        assert_eq!(value["sensors"][0]["value"], 90.0);
        assert_eq!(value["sensors"][0]["state"], "high");
        assert_eq!(value["power_supplies"][0]["online"], false);
    }
}

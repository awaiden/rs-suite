//! Sensor readings, thresholds and min/max tracking.

use std::collections::HashMap;

/// What a reading measures; the order is the display order within a chip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Temp,
    Fan,
    Voltage,
    Current,
    Power,
    Charge,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Temp => "temperature",
            Self::Fan => "fan",
            Self::Voltage => "voltage",
            Self::Current => "current",
            Self::Power => "power",
            Self::Charge => "charge",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Self::Temp => "°C",
            Self::Fan => "RPM",
            Self::Voltage => "V",
            Self::Current => "A",
            Self::Power => "W",
            Self::Charge => "%",
        }
    }

    /// Formats `value` with its unit, or `-` when there is none.
    pub fn format(self, value: Option<f64>) -> String {
        let Some(value) = value else {
            return "-".to_string();
        };
        let decimals = match self {
            Self::Temp => 1,
            Self::Voltage | Self::Current | Self::Power => 2,
            Self::Fan | Self::Charge => 0,
        };
        format!("{value:.decimals$} {}", self.unit())
    }
}

/// Position of a value relative to its thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Normal,
    High,
    Critical,
}

impl Level {
    /// Text marker, so the level is visible without color.
    pub fn marker(self) -> &'static str {
        match self {
            Self::Normal => "",
            Self::High => "HIGH",
            Self::Critical => "CRIT",
        }
    }
}

/// One sensor value in display units.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Stable key for min/max tracking.
    pub id: String,
    pub chip: String,
    pub label: String,
    pub kind: Kind,
    /// `None` when the attribute exists but cannot be read.
    pub value: Option<f64>,
    pub high: Option<f64>,
    pub crit: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Reading {
    /// Level of `value` against this sensor's thresholds.
    pub fn level_of(&self, value: Option<f64>) -> Level {
        let reached = |limit: Option<f64>| value.zip(limit).is_some_and(|(v, l)| v >= l);
        if reached(self.crit) {
            Level::Critical
        } else if reached(self.high) {
            Level::High
        } else {
            Level::Normal
        }
    }

    pub fn level(&self) -> Level {
        self.level_of(self.value)
    }
}

/// Textual state of one `power_supply` device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Supply {
    pub name: String,
    pub kind: String,
    pub status: Option<String>,
    pub online: Option<bool>,
    pub capacity: Option<f64>,
    /// Full charge as a percentage of the design capacity.
    pub health: Option<f64>,
    pub cycles: Option<u64>,
}

impl Supply {
    /// One line: `BAT1  Battery  Discharging  80%  health 67%  cycles 12`.
    pub fn summary(&self) -> String {
        let parts = [
            Some(self.name.clone()),
            Some(self.kind.clone()),
            self.status.clone(),
            self.online
                .map(|on| if on { "online" } else { "offline" }.to_string()),
            self.capacity.map(|c| format!("{c:.0}%")),
            self.health.map(|h| format!("health {h:.0}%")),
            self.cycles.map(|c| format!("cycles {c}")),
        ];
        parts.into_iter().flatten().collect::<Vec<_>>().join("  ")
    }
}

/// Everything read from sysfs in one pass.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub readings: Vec<Reading>,
    pub supplies: Vec<Supply>,
}

/// Minimum and maximum of every sensor seen since start.
#[derive(Debug, Default)]
pub struct Tracker(HashMap<String, (f64, f64)>);

impl Tracker {
    /// Records the current values and fills each reading's `min` and `max`.
    pub fn apply(&mut self, readings: &mut [Reading]) {
        for r in readings {
            if let Some(v) = r.value {
                let range = self.0.entry(r.id.clone()).or_insert((v, v));
                *range = (range.0.min(v), range.1.max(v));
            }
            (r.min, r.max) = self.0.get(&r.id).copied().unzip();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(value: Option<f64>) -> Reading {
        Reading {
            id: "a".into(),
            chip: "chip".into(),
            label: "temp1".into(),
            kind: Kind::Temp,
            value,
            high: Some(80.0),
            crit: Some(100.0),
            min: None,
            max: None,
        }
    }

    #[test]
    fn levels_follow_thresholds() {
        assert_eq!(reading(Some(79.9)).level(), Level::Normal);
        assert_eq!(reading(Some(80.0)).level(), Level::High);
        assert_eq!(reading(Some(100.0)).level(), Level::Critical);
        assert_eq!(reading(None).level(), Level::Normal);
    }

    #[test]
    fn tracker_keeps_range_across_failed_reads() {
        let mut tracker = Tracker::default();
        for (value, min, max) in [
            (None, None, None),
            (Some(50.0), Some(50.0), Some(50.0)),
            (Some(70.0), Some(50.0), Some(70.0)),
            (Some(40.0), Some(40.0), Some(70.0)),
            (None, Some(40.0), Some(70.0)),
        ] {
            let mut list = [reading(value)];
            tracker.apply(&mut list);
            assert_eq!((list[0].min, list[0].max), (min, max));
        }
    }

    #[test]
    fn formats_values_and_supply_summary() {
        assert_eq!(Kind::Temp.format(Some(40.0)), "40.0 °C");
        assert_eq!(Kind::Fan.format(Some(3100.0)), "3100 RPM");
        assert_eq!(Kind::Voltage.format(Some(11.751)), "11.75 V");
        assert_eq!(Kind::Power.format(None), "-");
        let supply = Supply {
            name: "BAT1".into(),
            kind: "Battery".into(),
            status: Some("Discharging".into()),
            capacity: Some(80.0),
            health: Some(66.9),
            cycles: Some(12),
            ..Supply::default()
        };
        assert_eq!(
            supply.summary(),
            "BAT1  Battery  Discharging  80%  health 67%  cycles 12"
        );
    }
}

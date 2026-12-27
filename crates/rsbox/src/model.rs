//! Containers, stats and actions; parsers for Podman and Docker JSON.

use rs_common::sanitize_control_chars;
use serde_json::{Deserializer, Value};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
}

/// Resource usage as formatted by the engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub id: String,
    pub cpu: String,
    pub mem: String,
    pub mem_percent: String,
}

/// Finds the stats of the container `id`; engines report full or shortened ids.
pub fn stats_for<'a>(stats: &'a [Stats], id: &str) -> Option<&'a Stats> {
    stats
        .iter()
        .find(|s| !s.id.is_empty() && (id.starts_with(&s.id) || s.id.starts_with(id)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Start,
    Stop,
    Restart,
    Remove,
}

impl Action {
    /// The engine subcommand.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
            Self::Remove => "rm",
        }
    }
}

/// Accepts an array (Podman) as well as one object per line (Docker).
fn json_objects(input: &str) -> Result<Vec<Value>, String> {
    let mut objects = Vec::new();
    for value in Deserializer::from_str(input).into_iter::<Value>() {
        match value.map_err(|e| format!("invalid engine JSON: {e}"))? {
            Value::Array(items) => objects.extend(items),
            item => objects.push(item),
        }
    }
    Ok(objects)
}

/// First of `keys` that holds a string, sanitized.
fn text(object: &Value, keys: &[&str]) -> String {
    keys.iter()
        .find_map(|key| object.get(key)?.as_str())
        .map(|s| sanitize_control_chars(s.trim()))
        .unwrap_or_default()
}

/// Parses `ps --format json` output of either engine.
pub fn parse_containers(input: &str) -> Result<Vec<Container>, String> {
    let containers = json_objects(input)?.into_iter().map(|object| {
        // Podman: an array. Docker: a comma-separated string that also lists link aliases.
        let name = match &object["Names"] {
            Value::Array(names) => names.first().and_then(Value::as_str),
            Value::String(names) => names.split(',').find(|n| !n.contains('/')),
            _ => None,
        };
        Container {
            id: text(&object, &["Id", "ID"]),
            name: sanitize_control_chars(name.unwrap_or_default()),
            image: text(&object, &["Image"]),
            state: text(&object, &["State"]),
            status: text(&object, &["Status"]),
        }
    });
    Ok(containers.filter(|c| !c.id.is_empty()).collect())
}

/// Parses `stats --no-stream --format json` output of either engine.
pub fn parse_stats(input: &str) -> Result<Vec<Stats>, String> {
    let stats = json_objects(input)?.into_iter().map(|object| Stats {
        id: text(&object, &["id", "ID"]),
        cpu: text(&object, &["cpu_percent", "CPUPerc"]),
        mem: text(&object, &["mem_usage", "MemUsage"]),
        mem_percent: text(&object, &["mem_percent", "MemPerc"]),
    });
    Ok(stats.collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Trimmed from `podman ps -a --no-trunc --format json` (5.8).
    pub(crate) const PODMAN_PS: &str = r#"[
      {"Id": "713edc98781a3b4ede2687f70103b1700e1c2d04ae44f09c88f4828d65947463",
       "Image": "docker.io/library/debian:bookworm-slim", "Names": ["rsbox-test-fixture"],
       "Ports": null, "State": "running", "Status": "Up 3 seconds"},
      {"Id": "82c8601fb6d6a7e0ddeef2336e6606b961b7605532ffb87e0ac80f364b20c09b",
       "Image": "docker.io/library/postgres:16", "Names": ["db\u001b[2J"],
       "State": "exited", "Status": "Exited (0) 3 months ago"}
    ]"#;

    const PODMAN_STATS: &str = r#"[
      {"id": "713edc98781a", "name": "rsbox-test-fixture", "cpu_percent": "0.26%",
       "mem_usage": "1.155MB / 16.46GB", "mem_percent": "0.01%", "pids": "2"}
    ]"#;

    const DOCKER_PS: &str = concat!(
        r#"{"Command":"\"nginx -g\"","ID":"4f1c2a9b8d7e","Image":"nginx:alpine","Names":"other/alias,web","Ports":"80/tcp","State":"running","Status":"Up 2 hours"}"#,
        "\n",
        r#"{"Command":"\"sh\"","ID":"aa11bb22cc33","Image":"alpine","Names":"job","Ports":"","State":"exited","Status":"Exited (1) 1 day ago"}"#,
        "\n",
    );

    const DOCKER_STATS: &str = concat!(
        r#"{"BlockIO":"0B / 0B","CPUPerc":"1.50%","Container":"4f1c2a9b8d7e","ID":"4f1c2a9b8d7e","MemPerc":"0.05%","MemUsage":"3.5MiB / 7.6GiB","Name":"web","PIDs":"2"}"#,
        "\n",
    );

    #[test]
    fn parses_podman_output() {
        let containers = parse_containers(PODMAN_PS).unwrap();
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].name, "rsbox-test-fixture");
        assert_eq!(containers[0].state, "running");
        assert_eq!(containers[1].name, "db [2J");
        let stats = parse_stats(PODMAN_STATS).unwrap();
        let usage = stats_for(&stats, &containers[0].id).expect("short id matches");
        assert_eq!(usage.cpu, "0.26%");
        assert_eq!(usage.mem, "1.155MB / 16.46GB");
        assert!(stats_for(&stats, &containers[1].id).is_none());
    }

    #[test]
    fn parses_docker_output() {
        let containers = parse_containers(DOCKER_PS).unwrap();
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].id, "4f1c2a9b8d7e");
        assert_eq!(containers[0].name, "web");
        assert_eq!(containers[1].status, "Exited (1) 1 day ago");
        let stats = parse_stats(DOCKER_STATS).unwrap();
        let usage = stats_for(&stats, &containers[0].id).unwrap();
        assert_eq!(
            (usage.cpu.as_str(), usage.mem_percent.as_str()),
            ("1.50%", "0.05%")
        );
    }

    #[test]
    fn empty_and_broken_output() {
        for empty in ["", "\n", "[]\n"] {
            assert!(parse_containers(empty).unwrap().is_empty());
            assert!(parse_stats(empty).unwrap().is_empty());
        }
        assert!(parse_containers("Cannot connect to the daemon").is_err());
        assert!(parse_containers("[{\"Id\":").is_err());
    }
}

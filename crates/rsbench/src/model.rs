//! Statistics over measured runs.

/// One measured run of a command.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sample {
    /// Wall-clock, user CPU and system CPU time in seconds.
    pub wall: f64,
    pub user: f64,
    pub system: f64,
    pub max_rss_kib: u64,
}

/// Summary of all measured runs of one command.
#[derive(Debug, Clone)]
pub struct Summary {
    pub command: String,
    pub times: Vec<f64>,
    pub mean: f64,
    /// Sample standard deviation; `None` with a single run.
    pub stddev: Option<f64>,
    pub min: f64,
    pub max: f64,
    /// Mean user and system CPU time per run.
    pub user: f64,
    pub system: f64,
    /// Largest peak resident set size of any run.
    pub max_rss_kib: u64,
    /// Runs that exited unsuccessfully (only non-zero with `--ignore-failure`).
    pub failures: u32,
}

/// Summarizes `samples`, which must not be empty.
pub fn summarize(command: &str, samples: &[Sample], failures: u32) -> Summary {
    let n = samples.len() as f64;
    let avg = |f: fn(&Sample) -> f64| samples.iter().map(f).sum::<f64>() / n;
    let times: Vec<f64> = samples.iter().map(|s| s.wall).collect();
    let mean = avg(|s| s.wall);
    let stddev = (times.len() > 1)
        .then(|| (times.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt());
    Summary {
        command: command.to_string(),
        mean,
        stddev,
        min: times.iter().copied().fold(f64::INFINITY, f64::min),
        max: times.iter().copied().fold(0.0, f64::max),
        user: avg(|s| s.user),
        system: avg(|s| s.system),
        max_rss_kib: samples.iter().map(|s| s.max_rss_kib).max().unwrap_or(0),
        failures,
        times,
    }
}

/// Index of the command with the lowest mean time.
pub fn fastest(results: &[Summary]) -> Option<usize> {
    (0..results.len()).min_by(|&a, &b| results[a].mean.total_cmp(&results[b].mean))
}

/// How many times faster `fast` is than `other`, with the propagated standard deviation.
pub fn speedup(fast: &Summary, other: &Summary) -> (f64, Option<f64>) {
    let ratio = other.mean / fast.mean;
    let error = fast
        .stddev
        .zip(other.stddev)
        .map(|(a, b)| ratio * (a / fast.mean).hypot(b / other.mean));
    (ratio, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walls(command: &str, walls: &[f64]) -> Summary {
        let samples: Vec<Sample> = walls
            .iter()
            .map(|&wall| Sample {
                wall,
                user: wall / 2.0,
                system: wall / 4.0,
                max_rss_kib: (wall * 100.0) as u64,
            })
            .collect();
        summarize(command, &samples, 0)
    }

    #[test]
    fn summary_statistics() {
        let s = walls("a", &[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        assert_eq!(s.mean, 5.0);
        assert!((s.stddev.unwrap() - (32.0_f64 / 7.0).sqrt()).abs() < 1e-12);
        assert_eq!((s.min, s.max), (2.0, 9.0));
        assert_eq!((s.user, s.system), (2.5, 1.25));
        assert_eq!(s.max_rss_kib, 900);
        assert_eq!(walls("b", &[1.0]).stddev, None);
    }

    #[test]
    fn comparison_picks_fastest_and_propagates_error() {
        let results = [walls("slow", &[3.0, 5.0]), walls("fast", &[1.0, 3.0])];
        assert_eq!(fastest(&results), Some(1));
        let (ratio, error) = speedup(&results[1], &results[0]);
        assert_eq!(ratio, 2.0);
        // Relative deviations: sqrt(2)/2 and sqrt(2)/4.
        assert!((error.unwrap() - 2.0 * (0.5_f64 + 0.125).sqrt()).abs() < 1e-12);
        assert_eq!(speedup(&walls("x", &[1.0]), &results[0]).1, None);
    }
}

use clap::Parser;

/// Command-line benchmarking tool.
#[derive(Debug, Clone, Parser)]
#[command(name = "rsbench", version, about = "Command-line benchmarking tool")]
pub struct Args {
    /// Commands to benchmark, each run through `sh -c`
    #[arg(required = true, value_name = "COMMAND")]
    pub commands: Vec<String>,

    /// Number of measured runs per command
    #[arg(short, long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..))]
    pub runs: u32,

    /// Number of unmeasured runs before measuring
    #[arg(short, long, default_value_t = 0)]
    pub warmup: u32,

    /// Keep benchmarking when a command exits with a failure
    #[arg(short, long)]
    pub ignore_failure: bool,

    /// Emit results as JSON
    #[arg(long)]
    pub json: bool,

    /// Disable ANSI colors
    #[arg(long)]
    pub no_color: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_flags() {
        let args = Args::try_parse_from([
            "rsbench",
            "-r",
            "3",
            "--warmup",
            "2",
            "-i",
            "--json",
            "--no-color",
            "true",
            "sleep 1",
        ])
        .expect("should parse all flags");
        assert_eq!(args.commands, ["true", "sleep 1"]);
        assert_eq!((args.runs, args.warmup), (3, 2));
        assert!(args.ignore_failure && args.json && args.no_color);
    }

    #[test]
    fn rejects_no_command_and_zero_runs() {
        assert!(Args::try_parse_from(["rsbench"]).is_err());
        assert!(Args::try_parse_from(["rsbench", "--runs", "0", "true"]).is_err());
    }
}

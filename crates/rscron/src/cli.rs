use clap::Parser;

/// Read-only viewer of systemd timers and cron jobs.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "rscron",
    version,
    about = "Read-only viewer of systemd timers and cron jobs"
)]
pub struct Args {
    /// Print the job table to stdout and exit instead of launching the TUI
    #[arg(long, visible_alias = "no-tui")]
    pub list: bool,

    /// Emit JSON output and exit instead of launching the TUI
    #[arg(long)]
    pub json: bool,

    /// Disable ANSI colors in CLI output and TUI
    #[arg(long)]
    pub no_color: bool,
}

impl Args {
    /// Returns `true` when non-interactive CLI output was requested.
    pub fn is_cli_mode(&self) -> bool {
        self.list || self.json
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args = Args::try_parse_from(["rscron", "--no-tui", "--json", "--no-color"]).unwrap();
        assert!(args.list && args.json && args.no_color);
        assert!(args.is_cli_mode());
        assert!(!Args::try_parse_from(["rscron"]).unwrap().is_cli_mode());
    }
}

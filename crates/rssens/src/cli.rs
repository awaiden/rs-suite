use clap::Parser;

/// Temperature, fan, voltage and battery monitor.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "rssens",
    version,
    about = "Temperature, fan, voltage and battery monitor"
)]
pub struct Args {
    /// Print sensor table to stdout and exit instead of launching the TUI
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
    fn parses_flags_and_alias() {
        let args = Args::try_parse_from(["rssens", "--no-tui", "--json", "--no-color"])
            .expect("should parse all flags");
        assert!(args.list && args.json && args.no_color && args.is_cli_mode());

        let args = Args::try_parse_from(["rssens"]).expect("should parse empty args");
        assert!(!args.is_cli_mode());
    }
}

use clap::Parser;

/// Disk and mount viewer with live I/O rates.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "rsdf",
    version,
    about = "Disk and mount viewer with live I/O rates"
)]
pub struct Args {
    /// Also show pseudo, duplicate and inaccessible filesystems
    #[arg(short = 'a', long)]
    pub all: bool,

    /// Print the mount table to stdout and exit instead of launching the TUI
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
        let args =
            Args::try_parse_from(["rsdf", "-a", "--no-tui", "--json", "--no-color"]).unwrap();
        assert!(args.all && args.list && args.json && args.no_color);
        assert!(args.is_cli_mode());
        assert!(!Args::try_parse_from(["rsdf"]).unwrap().is_cli_mode());
    }
}

use clap::Parser;

use crate::engine::Engine;

/// Interactive Podman and Docker container manager.
#[derive(Debug, Clone, Parser)]
#[command(name = "rsbox", version, about)]
pub struct Args {
    /// Container engine [default: podman if installed, else docker]
    #[arg(short, long, value_enum)]
    pub engine: Option<Engine>,

    /// Print container table to stdout and exit instead of launching the TUI
    #[arg(long, visible_alias = "no-tui")]
    pub list: bool,

    /// Emit JSON output and exit instead of launching the TUI
    #[arg(long)]
    pub json: bool,

    /// Preview start/stop/restart/rm in the TUI without executing them
    #[arg(short = 'n', long)]
    pub dry_run: bool,

    /// Disable ANSI colors in CLI output and TUI
    #[arg(long)]
    pub no_color: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags() {
        let args = Args::try_parse_from([
            "rsbox",
            "--engine",
            "docker",
            "--no-tui",
            "--json",
            "-n",
            "--no-color",
        ])
        .expect("should parse");
        assert_eq!(args.engine, Some(Engine::Docker));
        assert!(args.list && args.json && args.dry_run && args.no_color);
    }

    #[test]
    fn rejects_other_engines() {
        assert!(Args::try_parse_from(["rsbox", "--engine", "sh"]).is_err());
    }
}

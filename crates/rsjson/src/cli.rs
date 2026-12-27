use std::path::PathBuf;

use clap::Parser;

/// Interactive JSON explorer.
#[derive(Debug, Clone, Parser)]
#[command(name = "rsjson", version, about = "Interactive JSON explorer")]
pub struct Args {
    /// JSON file to explore; `-` or nothing reads standard input
    pub file: Option<PathBuf>,

    /// Pretty-print the document and exit instead of launching the TUI
    #[arg(long, visible_alias = "no-tui")]
    pub list: bool,

    /// Emit the reformatted document without colors and exit
    #[arg(long)]
    pub json: bool,

    /// Disable ANSI colors in CLI output and TUI
    #[arg(long)]
    pub no_color: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_flags_and_alias() {
        let args = Args::try_parse_from(["rsjson", "--no-tui", "--json", "--no-color", "a.json"])
            .expect("should parse");
        assert!(args.list && args.json && args.no_color);
        assert_eq!(args.file, Some(PathBuf::from("a.json")));
        assert!(Args::try_parse_from(["rsjson"]).unwrap().file.is_none());
    }
}

use std::path::PathBuf;

use clap::Parser;

use crate::model::parse_offset;

/// Read-only interactive hex viewer.
#[derive(Debug, Clone, Parser)]
#[command(name = "rshex", version, about = "Read-only interactive hex viewer")]
pub struct Args {
    /// File to view; `-` or nothing reads stdin (with --plain or --json)
    pub file: Option<PathBuf>,

    /// Start at this byte offset (decimal or 0x hex)
    #[arg(short = 's', long, value_parser = parse_offset)]
    pub offset: Option<u64>,

    /// Stop after this many bytes, with --plain or --json (decimal or 0x hex)
    #[arg(short = 'l', long, value_parser = parse_offset)]
    pub length: Option<u64>,

    /// Print an xxd-style dump to stdout and exit instead of launching the TUI
    #[arg(long, visible_aliases = ["list", "no-tui"])]
    pub plain: bool,

    /// Emit offset and bytes as JSON (at most 1 MiB of input) and exit
    #[arg(long)]
    pub json: bool,

    /// Disable ANSI colors in the TUI (CLI output never has any)
    #[arg(long)]
    pub no_color: bool,
}

impl Args {
    /// Returns `true` when non-interactive CLI output was requested.
    pub fn is_cli_mode(&self) -> bool {
        self.plain || self.json
    }

    /// The input path, or `None` for stdin.
    pub fn input_path(&self) -> Option<&PathBuf> {
        self.file.as_ref().filter(|path| path.as_os_str() != "-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_flags() {
        let args = Args::try_parse_from([
            "rshex",
            "-s",
            "0x10",
            "--length",
            "32",
            "--plain",
            "--json",
            "--no-color",
            "f",
        ])
        .expect("should parse all flags");
        assert_eq!(args.offset, Some(16));
        assert_eq!(args.length, Some(32));
        assert!(args.plain && args.json && args.no_color);
        assert_eq!(args.input_path(), Some(&PathBuf::from("f")));
    }

    #[test]
    fn list_aliases_and_stdin() {
        for flag in ["--list", "--no-tui"] {
            let args = Args::try_parse_from(["rshex", flag, "-"]).expect("should parse alias");
            assert!(args.plain && args.is_cli_mode());
            assert_eq!(args.input_path(), None);
        }
        let args = Args::try_parse_from(["rshex"]).expect("should parse empty args");
        assert!(!args.is_cli_mode());
        assert!(Args::try_parse_from(["rshex", "-s", "zz"]).is_err());
    }
}

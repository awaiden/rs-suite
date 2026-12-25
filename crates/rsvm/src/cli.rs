use clap::{Parser, Subcommand};
use rs_common::generate::GenerateArgs;

/// Installer and version manager for the rs-suite tools.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "rsvm",
    version,
    about = "Installer and version manager for the rs-suite tools",
    after_help = "Run without a command to open the TUI."
)]
pub struct Args {
    /// Disable colors in the TUI
    #[arg(long, global = true)]
    pub no_color: bool,

    #[command(flatten)]
    pub generate: GenerateArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Install tools (default: the .rsvmrc entries, else every available tool)
    Install {
        /// TOOL or TOOL@VERSION
        tools: Vec<String>,
        /// Replace files that rsvm does not manage
        #[arg(long)]
        force: bool,
    },
    /// Select the version of a tool, installing it if needed
    Use {
        /// TOOL@VERSION or TOOL@latest
        spec: String,
        /// Write ./.rsvmrc instead of the global selection
        #[arg(long)]
        local: bool,
        /// Replace files that rsvm does not manage
        #[arg(long)]
        force: bool,
    },
    /// Install the latest version and make it global
    Update {
        /// Tools to update (default: all installed)
        tools: Vec<String>,
        /// Replace files that rsvm does not manage
        #[arg(long)]
        force: bool,
    },
    /// Remove TOOL@VERSION, or a whole TOOL
    Uninstall {
        /// TOOL or TOOL@VERSION
        spec: String,
    },
    /// List installed or published versions
    List {
        tool: Option<String>,
        /// List published versions
        #[arg(long)]
        remote: bool,
        /// Emit JSON
        #[arg(long)]
        json: bool,
    },
    /// Print the binary that would run here
    Which { tool: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        let args = Args::try_parse_from(["rsvm", "use", "rsdu@0.1.0", "--local"]).unwrap();
        assert!(matches!(
            args.command,
            Some(Command::Use {
                local: true,
                force: false,
                ..
            })
        ));
        assert!(Args::try_parse_from(["rsvm"]).unwrap().command.is_none());
    }
}

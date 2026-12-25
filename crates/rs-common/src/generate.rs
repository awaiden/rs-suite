//! Shell completions and man page, from a tool's own `clap` definition.

use std::io::{self, ErrorKind, Write};

use clap::{Command, CommandFactory, ValueEnum};
use clap_complete::Shell;

/// What `--generate` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Generate {
    Bash,
    Zsh,
    Fish,
    Man,
}

// No doc comment here: clap would use it as the `about` of the tool that flattens this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, clap::Args)]
pub struct GenerateArgs {
    /// Write shell completions or the man page to stdout
    #[arg(long, value_name = "WHAT", hide = true, global = true)]
    pub generate: Option<Generate>,
}

impl GenerateArgs {
    /// If `--generate` was given, writes the file for `C` to stdout and exits the process.
    pub fn exit_if_requested<C: CommandFactory>(&self) {
        let Some(what) = self.generate else {
            return;
        };
        match generate(what, C::command(), &mut io::stdout().lock()) {
            Err(err) if err.kind() != ErrorKind::BrokenPipe => {
                eprintln!("--generate: {err}");
                std::process::exit(1);
            }
            _ => std::process::exit(0),
        }
    }
}

/// Writes the completion script or man page of `command` to `out`.
pub fn generate(what: Generate, mut command: Command, out: &mut dyn Write) -> io::Result<()> {
    let shell = match what {
        Generate::Bash => Shell::Bash,
        Generate::Zsh => Shell::Zsh,
        Generate::Fish => Shell::Fish,
        Generate::Man => {
            clap_mangen::Man::new(command).render(out)?;
            return out.flush();
        }
    };
    // Buffered because clap_complete panics when a write fails.
    let mut script = Vec::new();
    let name = command.get_name().to_owned();
    clap_complete::generate(shell, &mut command, name, &mut script);
    out.write_all(&script)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    /// A demo tool.
    #[derive(Parser)]
    #[command(name = "demo", version, about)]
    struct Demo {
        #[arg(long)]
        verbose: bool,
        #[command(flatten)]
        generate: GenerateArgs,
        #[command(subcommand)]
        sub: Option<Sub>,
    }

    #[derive(clap::Subcommand)]
    enum Sub {
        List,
    }

    #[test]
    fn every_format_is_generated() {
        for what in Generate::value_variants() {
            let mut out = Vec::new();
            generate(*what, Demo::command(), &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(
                text.contains("demo") && text.contains("verbose"),
                "{what:?}"
            );
        }
    }

    #[test]
    fn flag_is_hidden_global_and_leaves_about_alone() {
        let parse = |args: &[&str]| Demo::try_parse_from(args).unwrap().generate.generate;
        assert_eq!(parse(&["demo"]), None);
        assert_eq!(parse(&["demo", "--generate", "man"]), Some(Generate::Man));
        assert_eq!(
            parse(&["demo", "list", "--generate=zsh"]),
            Some(Generate::Zsh)
        );
        let help = Demo::command().render_long_help().to_string();
        assert!(help.starts_with("A demo tool") && !help.contains("--generate"));
    }
}

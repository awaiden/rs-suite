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

/// Handles `<tool> --generate <bash|zsh|fish|man>`: writes the file for `C` and exits.
///
/// Call it before `C::parse()`. The flag is for packaging, so it is deliberately not part of
/// the clap definition: it would show up in the generated completions and man page.
pub fn exit_if_requested<C: CommandFactory>() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != "--generate") {
        return;
    }
    let value = args.next().unwrap_or_default();
    let what = match Generate::from_str(&value.to_string_lossy(), false) {
        Ok(what) if args.next().is_none() => what,
        _ => {
            eprintln!("usage: --generate <bash|zsh|fish|man>");
            std::process::exit(2);
        }
    };
    match generate(what, C::command(), &mut io::stdout().lock()) {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => {
            eprintln!("--generate: {err}");
            std::process::exit(1);
        }
        _ => std::process::exit(0),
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
    fn output_does_not_mention_the_generate_flag() {
        for what in Generate::value_variants() {
            let mut out = Vec::new();
            generate(*what, Demo::command(), &mut out).unwrap();
            assert!(!String::from_utf8(out).unwrap().contains("--generate"));
        }
    }
}

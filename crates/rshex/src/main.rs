use std::fs::File;
use std::io::{self, BufWriter, ErrorKind, IsTerminal, Write};
use std::os::fd::AsFd;
use std::process::ExitCode;

use clap::Parser;
use rs_common::sanitize_control_chars;
use rshex::cli::Args;
use rshex::output::{DumpError, dump, render_json, skip};
use rshex::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();
    let name = match args.input_path() {
        Some(path) => sanitize_control_chars(&path.to_string_lossy()),
        None => "stdin".to_string(),
    };

    let result = if args.is_cli_mode() {
        run_cli(&args)
    } else if args.length.is_some() {
        Err(io::Error::other("--length needs --plain or --json"))
    } else if let Some(path) = args.input_path() {
        run_tui(path, args.offset.unwrap_or(0), args.no_color)
    } else {
        eprintln!("rshex: the viewer needs a file; use --plain or --json to read stdin");
        return ExitCode::from(2);
    };

    match result {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => {
            eprintln!(
                "rshex: {name}: {}",
                sanitize_control_chars(&err.to_string())
            );
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

fn run_cli(args: &Args) -> io::Result<()> {
    let mut input = match args.input_path() {
        Some(path) => File::open(path)?,
        // As a `File`, a redirected stdin can seek.
        None => File::from(io::stdin().as_fd().try_clone_to_owned()?),
    };
    let offset = args.offset.unwrap_or(0);
    skip(&mut input, offset)?;

    if args.json {
        let json = render_json(input, offset, args.length)?;
        return writeln!(io::stdout(), "{json}");
    }
    let stdout = io::stdout().lock();
    let mut out: Box<dyn Write> = if stdout.is_terminal() {
        Box::new(stdout)
    } else {
        Box::new(BufWriter::new(stdout))
    };
    dump(input, offset, args.length, &mut out).map_err(|err| match err {
        DumpError::Read(err) | DumpError::Write(err) => err,
    })
}

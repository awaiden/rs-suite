use std::io::{self, ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;
use rsdf::cli::Args;
use rsdf::model::snapshot;
use rsdf::output::{render_json, render_table};
use rsdf::probe::{Prober, TIMEOUT, read_mounts};
use rsdf::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();

    let result = if args.is_cli_mode() {
        print_mounts(&args)
    } else {
        run_tui(args.all, args.no_color)
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rsdf: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_mounts(args: &Args) -> Result<(), String> {
    let entries = read_mounts()?;
    let mut prober = Prober::new();
    prober.request_all(&entries, args.all);
    prober.wait(TIMEOUT);
    let rows = snapshot(&entries, |e| prober.status(&e.target, TIMEOUT), args.all);

    let text = if args.json {
        render_json(&rows)? + "\n"
    } else {
        render_table(&rows, args.no_color)
    };
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => Err(err.to_string()),
        _ => Ok(()),
    }
}

use std::io::{self, ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;
use rscron::cli::Args;
use rscron::output::{render_json, render_table};
use rscron::sources::collect;
use rscron::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();

    let result = if args.is_cli_mode() {
        let snapshot = collect();
        for warning in &snapshot.warnings {
            eprintln!("rscron: {warning}");
        }
        let text = if args.json {
            render_json(&snapshot.jobs)
        } else {
            render_table(&snapshot.jobs, args.no_color)
        };
        let mut out = io::stdout().lock();
        match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
            Err(err) if err.kind() != ErrorKind::BrokenPipe => Err(err.to_string()),
            _ => Ok(()),
        }
    } else {
        run_tui(args.no_color)
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rscron: {err}");
            ExitCode::FAILURE
        }
    }
}

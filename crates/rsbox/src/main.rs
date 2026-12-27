use std::io::{self, ErrorKind, Write};
use std::process::ExitCode;

use clap::Parser;
use rsbox::cli::Args;
use rsbox::engine::Engine;
use rsbox::output::{render_json, render_table};
use rsbox::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rsbox: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let engine = args.engine.unwrap_or_else(Engine::detect);
    if !engine.installed() {
        return Err(format!("{} not found in PATH", engine.program()));
    }
    if !args.list && !args.json {
        return run_tui(engine, args.dry_run, args.no_color);
    }

    let containers = engine.list()?;
    let stats = engine.stats().unwrap_or_else(|err| {
        eprintln!("rsbox: {err}");
        Vec::new()
    });
    let text = if args.json {
        render_json(&containers, &stats)
    } else {
        render_table(&containers, &stats, args.no_color)
    };
    match io::stdout().write_all(text.as_bytes()) {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => Err(err.to_string()),
        _ => Ok(()),
    }
}

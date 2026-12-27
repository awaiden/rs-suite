use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use clap::Parser;
use rs_common::sanitize_control_chars;
use rsbench::cli::Args;
use rsbench::model::{Summary, summarize};
use rsbench::output::{render_comparison, render_json, render_summary};
use rsbench::run::{install_signal_handlers, interrupted, run_once};

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();
    install_signal_handlers();
    let result = bench_all(&args);
    if let Some(signal) = interrupted() {
        eprintln!("rsbench: interrupted");
        return ExitCode::from(128 + signal as u8);
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rsbench: {err}");
            ExitCode::FAILURE
        }
    }
}

fn bench_all(args: &Args) -> Result<(), String> {
    let color = !args.no_color && io::stdout().is_terminal();
    let mut results = Vec::new();
    for (i, command) in args.commands.iter().enumerate() {
        let summary = bench(command, args)?;
        if !args.json {
            let block = render_summary(i + 1, &summary, color);
            if !emit(&format!("{block}\n"))? {
                return Ok(());
            }
        }
        results.push(summary);
    }
    let report = if args.json {
        format!("{}\n", render_json(&results))
    } else {
        render_comparison(&results, color)
    };
    emit(&report).map(drop)
}

fn bench(command: &str, args: &Args) -> Result<Summary, String> {
    let name = sanitize_control_chars(command);
    let mut samples = Vec::new();
    let mut failures = 0;
    for i in 0..u64::from(args.warmup) + u64::from(args.runs) {
        if interrupted().is_some() {
            return Err("interrupted".into());
        }
        let (sample, status) =
            run_once(command).map_err(|e| format!("cannot run `{name}`: {e}"))?;
        // An interrupted run is not a failed one; main reports it.
        if interrupted().is_some() {
            return Err("interrupted".into());
        }
        if !status.success() && !args.ignore_failure {
            return Err(format!(
                "`{name}` failed ({status}); use --ignore-failure to continue"
            ));
        }
        if i >= u64::from(args.warmup) {
            samples.push(sample);
            failures += u32::from(!status.success());
        }
    }
    Ok(summarize(command, &samples, failures))
}

/// Writes to stdout. `Ok(false)` means the reader has closed the pipe.
fn emit(text: &str) -> Result<bool, String> {
    match io::stdout().write_all(text.as_bytes()) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(err) => Err(format!("cannot write output: {err}")),
    }
}

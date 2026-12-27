use std::io::{self, ErrorKind, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use rssens::cli::Args;
use rssens::output::{render_json, render_table};
use rssens::sysfs::collect;
use rssens::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();
    let root = PathBuf::from("/sys");

    let result = if args.is_cli_mode() {
        let snapshot = collect(&root);
        let text = if args.json {
            render_json(&snapshot)
        } else {
            Ok(render_table(&snapshot, args.no_color))
        };
        text.and_then(|text| match io::stdout().write_all(text.as_bytes()) {
            Err(err) if err.kind() != ErrorKind::BrokenPipe => Err(err.to_string()),
            _ => Ok(()),
        })
    } else {
        run_tui(root, args.no_color)
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rssens: {err}");
            ExitCode::FAILURE
        }
    }
}

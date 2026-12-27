use std::io::{self, BufWriter, ErrorKind, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use rs_common::sanitize_control_chars;
use rsjson::cli::Args;
use rsjson::model::Document;
use rsjson::output::write_pretty;
use rsjson::tui::run_tui;

fn main() -> ExitCode {
    rs_common::generate::exit_if_requested::<Args>();
    let args = Args::parse();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rsjson: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: Args) -> Result<(), String> {
    let file = args.file.filter(|f| f.as_os_str() != "-");
    if file.is_none() && io::stdin().is_terminal() {
        return Err("no input: give a file or pipe a document to stdin".to_string());
    }
    let name = file.as_ref().map_or_else(
        || "(stdin)".to_string(),
        |f| sanitize_control_chars(&f.to_string_lossy()),
    );
    let doc = read(file)
        .map_err(|e| format!("{name}: {e}"))
        .and_then(|bytes| Document::parse(bytes).map_err(|e| format!("{name}: {e}")))?;

    let terminal = io::stdout().is_terminal();
    if args.list || args.json || !terminal {
        let color = terminal && !args.json && !args.no_color;
        let mut out = BufWriter::new(io::stdout().lock());
        return written(write_pretty(&mut out, &doc, color));
    }

    let path = run_tui(doc, &name, args.no_color).map_err(|e| format!("TUI error: {e}"))?;
    match path {
        Some(path) => written(writeln!(io::stdout(), "{path}")),
        None => Ok(()),
    }
}

fn read(file: Option<PathBuf>) -> io::Result<Vec<u8>> {
    match file {
        Some(file) => std::fs::read(file),
        None => {
            let mut bytes = Vec::new();
            // One byte past the parser's limit is enough for it to refuse the document.
            io::stdin()
                .lock()
                .take(u64::from(u32::MAX) + 1)
                .read_to_end(&mut bytes)?;
            Ok(bytes)
        }
    }
}

/// A reader that went away (`| head`) is not an error.
fn written(result: io::Result<()>) -> Result<(), String> {
    match result {
        Err(err) if err.kind() != ErrorKind::BrokenPipe => Err(err.to_string()),
        _ => Ok(()),
    }
}

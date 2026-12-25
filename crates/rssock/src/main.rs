use std::io::{self, Write};
use std::time::{Duration, Instant};

use clap::Parser;
use ratatui::crossterm::event::{self, Event};
use rs_common::config::Config;
use rs_common::term;

use rssock::app::{AppState, InputMode};
use rssock::cli::CliArgs;
use rssock::model::{SummaryStats, filter_and_sort};
use rssock::output::{format_json_sockets, format_json_summary, format_summary, format_table};
use rssock::procfs::{CollectOptions, collect_system_sockets};
use rssock::ui;

fn run_tui_mode(args: &CliArgs) -> io::Result<()> {
    let config = Config::load("rssock");
    for warning in &config.warnings {
        eprintln!("rssock: {warning}");
    }
    let mut app = AppState::from_cli(args);
    app.config = config;
    let mut guard = term::enter()?;

    let collect_opts = CollectOptions {
        tcp: true,
        udp: true,
        unix: true,
        with_processes: true,
    };

    let tick_rate = Duration::from_millis(args.delay);
    let mut next_tick = Instant::now() + tick_rate;

    app.update_records(collect_system_sockets(collect_opts));

    while !app.should_quit {
        guard.draw(|frame| {
            app.page_size = frame.area().height.saturating_sub(6).max(1) as usize;
            ui::render(frame, &app);
        })?;

        let timeout = next_tick.saturating_duration_since(Instant::now());
        if event::poll(timeout)?
            && let Event::Key(key) = event::read()?
        {
            let key = if app.input_mode == InputMode::Filter {
                app.config.translate_typing(key)
            } else {
                app.config.translate(key)
            };
            if app.handle_key(key) {
                break;
            }
        }

        let now = Instant::now();
        if now >= next_tick {
            if !app.paused {
                app.update_records(collect_system_sockets(collect_opts));
            }
            next_tick = now + tick_rate;
        }
    }

    guard.restore()
}

fn run_oneshot_mode(args: &CliArgs) -> io::Result<()> {
    let records = collect_system_sockets(args.collect_options());
    let filtered = filter_and_sort(
        &records,
        &args.socket_filter(),
        args.sort.into(),
        args.reverse,
    );

    let output = if args.summary {
        let stats = SummaryStats::from_records(&filtered);
        if args.json {
            format_json_summary(&stats)
        } else {
            format_summary(&stats, args.no_color)
        }
    } else if args.json {
        format_json_sockets(&filtered, args.numeric)
    } else {
        format_table(&filtered, args.processes, args.numeric, args.no_color)
    };

    let mut stdout = io::stdout().lock();
    if let Err(err) = writeln!(stdout, "{output}").and_then(|()| stdout.flush()) {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(err);
    }

    Ok(())
}

fn main() {
    rs_common::generate::exit_if_requested::<CliArgs>();
    let args = CliArgs::parse();

    let result = if args.tui {
        run_tui_mode(&args)
    } else {
        run_oneshot_mode(&args)
    };

    if let Err(err) = result {
        eprintln!("rssock: {err}");
        std::process::exit(1);
    }
}

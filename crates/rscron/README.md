# rscron

Read-only viewer of systemd timers and cron jobs: schedule, next run, last run, last result and command, in one list.

## Features

- **Every source in one list**: System and user systemd timers, `crontab -l`, `/etc/crontab` and `/etc/cron.d`, sorted by next run.
- **Next run for cron jobs**: Ranges, steps, lists, month and weekday names, `@daily` and friends, and cron's day-of-month OR day-of-week rule, in local time. Across DST changes it follows cronie: fixed-time jobs skipped by a spring-forward run right after it, and run once in the repeated autumn hour.
- **TUI**: Job list with a detail pane (full command, activated unit, user, description) and a filter.
- **CLI & JSON modes**: Print an aligned table (`--list` / `--no-tui`) or structured JSON (`--json`), with `--no-color` support and control-character sanitization.
- **Read-only**: Never edits a crontab or a unit. A source that cannot be read produces a warning, and the rest is still listed.

## Requirements

- Linux; `systemctl` (with JSON output for `list-timers`) for timers and `crontab` for the user crontab. Either may be missing.
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## What is not shown

- Cron keeps no history, so cron jobs have no last run or result (`-`).
- systemd forgets a service's outcome on reboot: a timer that has a last run can still show `-` as result.
- Other users' crontabs.
- Next and last runs of `/etc/anacrontab` jobs: they are listed, but anacron picks the time itself.
- Next run of cron lines under `CRON_TZ` or with cronie's random `~` ranges (a warning says so). `RANDOM_DELAY` is not added.

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rscron
./target/release/rscron
```

## Usage

```text
Usage: rscron [OPTIONS]

Options:
      --list      Print the job table to stdout and exit instead of launching the TUI [alias: --no-tui]
      --json      Emit JSON output and exit instead of launching the TUI
      --no-color  Disable ANSI colors in CLI output and TUI
  -h, --help      Print help
  -V, --version   Print version
```

### TUI Keybindings

- `q` / `F10` / `Ctrl+C`: Quit
- `j` / `k` or `Up` / `Down`: Move selection
- `PageUp` / `PageDown`, `g` / `G`: Move by page or jump to top / bottom
- `/`: Filter by source, name, schedule, command or unit (`Enter` to keep, `Esc` to clear)
- `R` / `F5`: Reload all sources
- `?` / `F1`: Toggle help overlay

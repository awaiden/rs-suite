# rssens

Temperature, fan, voltage, current, power and battery monitor with a live TUI and scriptable CLI modes.

## Features

- **hwmon sensors**: Temperatures, fan speeds, voltages, currents and power from `/sys/class/hwmon`.
- **Power supplies**: Charge, power draw, status, health and cycle count from `/sys/class/power_supply`.
- **Live TUI**: Refreshes every second and tracks the minimum and maximum of every sensor since start.
- **Thresholds**: Values are colored green, yellow (at or above `high`) or red (at or above `crit`), with a `HIGH` / `CRIT` marker that also works without color.
- **Tolerant of broken sensors**: An attribute that cannot be read is shown as `-`.
- **CLI & JSON modes**: Print an aligned table (`--list` / `--no-tui`) or structured JSON (`--json`), with `--no-color` support and control-character sanitization.

## Requirements

- Linux with sysfs mounted at `/sys` (`lm-sensors` is not needed)
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rssens
./target/release/rssens
```

## Usage

```text
Usage: rssens [OPTIONS]

Options:
      --list      Print sensor table to stdout and exit instead of launching the TUI [alias: --no-tui]
      --json      Emit JSON output and exit instead of launching the TUI
      --no-color  Disable ANSI colors in CLI output and TUI
  -h, --help      Print help
  -V, --version   Print version
```

### TUI Keybindings

- `q` / `F10` / `Ctrl+C`: Quit
- `j` / `k` or `Up` / `Down`: Move selection
- `PageUp` / `PageDown`: Move by 10
- `g` / `G` or `Home` / `End`: Jump to top / bottom
- `?` / `F1`: Toggle help overlay

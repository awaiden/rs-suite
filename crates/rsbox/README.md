# rsbox

Interactive Podman and Docker container manager with a TUI and scriptable CLI modes.

## Features

- **Podman and Docker**: Talks to the `podman` or `docker` CLI (`--engine`), never through a shell.
- **Live overview**: All containers, running or not, with state, CPU and memory usage, refreshed every 3 seconds.
- **Logs**: The last 200 log lines of the selected container, stdout and stderr together.
- **Safe actions**: Start, stop, restart and remove behind a confirmation modal that shows the exact command; `--dry-run` previews it without executing. Removal is never forced and keeps volumes.
- **Non-blocking**: Engine commands run in the background, so a slow stop does not freeze the UI.
- **CLI & JSON modes**: Print a table (`--list` / `--no-tui`) or JSON (`--json`), with `--no-color` support and control-character sanitization.

## Requirements

- Linux with `podman` or `docker` in `PATH`
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rsbox
./target/release/rsbox
```

## Usage

```text
Usage: rsbox [OPTIONS]

Options:
  -e, --engine <ENGINE>  Container engine [default: podman if installed, else docker] [possible values: podman, docker]
      --list             Print container table to stdout and exit instead of launching the TUI [alias: --no-tui]
      --json             Emit JSON output and exit instead of launching the TUI
  -n, --dry-run          Preview start/stop/restart/rm in the TUI without executing them
      --no-color         Disable ANSI colors in CLI output and TUI
  -h, --help             Print help
  -V, --version          Print version
```

### TUI Keybindings

- `q` / `F10` / `Ctrl+C`: Quit
- `j` / `k` or `Up` / `Down`: Select a container or scroll the logs
- `PageUp` / `PageDown`, `g` / `G`: Scroll by page or jump to top / bottom
- `Tab`: Switch between the container list and the logs
- `R` / `F5`: Refresh now
- `s`: Start the selected container (with confirmation)
- `x` / `S`: Stop the selected container (with confirmation)
- `r`: Restart the selected container (with confirmation)
- `d` / `Delete`: Remove the selected, stopped container (with confirmation)
- `y` / `Enter`, `n` / `Esc`: Confirm or cancel in the modal
- `Esc`: Dismiss the message line
- `?` / `F1`: Toggle help

Theme and key rebinds come from the shared rs-suite `config.toml` (`[rsbox.keys]`).

`ps`, `stats` and `logs` are given up after 10 s. Actions are not limited.

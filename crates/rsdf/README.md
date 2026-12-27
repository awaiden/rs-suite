# rsdf

Disk and mount viewer with live I/O rates, as a TUI or a scriptable `df`-like table.

## Features

- **Mount table**: size, used, available, use %, inode use, filesystem type and source, computed the way `df` and `df -i` compute them.
- **Live I/O rates**: read and write throughput of the device behind each mount, sampled from `/proc/diskstats` once a second (TUI).
- **Hung mounts do not freeze it**: every `statvfs` runs on its own thread. A mount that has not answered within 2 seconds is listed as `not responding`.
- **Less noise**: pseudo (zero-sized) filesystems, unreadable mounts and repeated mounts of the same device are hidden unless `--all`. `autofs` mount points are never probed, so nothing gets automounted.
- **CLI & JSON modes**: aligned table (`--list` / `--no-tui`) or JSON with exact byte counts (`--json`), with `--no-color` and control-character sanitization.

## Requirements

- Linux with `/proc` mounted
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rsdf
./target/release/rsdf
```

## Usage

```text
Usage: rsdf [OPTIONS]

Options:
  -a, --all       Also show pseudo, duplicate and inaccessible filesystems
      --list      Print the mount table to stdout and exit instead of launching the TUI [alias: --no-tui]
      --json      Emit JSON output and exit instead of launching the TUI
      --no-color  Disable ANSI colors in CLI output and TUI
  -h, --help      Print help
  -V, --version   Print version
```

`IUSE%` is `-` on filesystems without a fixed inode table (btrfs, vfat, exfat). On a multi-device btrfs, the I/O rates cover only the device named as the source. The source and type columns of the TUI need a terminal at least 100 columns wide; the line under the table always shows them for the selected mount.

### TUI Keybindings

- `q` / `Esc` / `F10` / `Ctrl+C`: Quit
- `j` / `k` or `Up` / `Down`: Move selection
- `PageUp` / `PageDown`, `g` / `G`: Scroll by page or jump to top / bottom
- `a`: Toggle `--all`
- `R` / `F5`: Refresh now
- `?` / `F1`: Toggle help overlay

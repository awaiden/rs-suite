# rshex

Read-only interactive hex viewer with a scriptable `xxd`-style dump and JSON output.

## Features

- **Read-only viewer**: Scroll, move a byte cursor and jump to any offset (decimal or `0x` hex). Only the visible page is held in memory, so file size does not matter.
- **Search**: Text or hex bytes, with next/previous match. Long searches show progress and can be cancelled with `Esc`.
- **Special files**: Works on `/proc`, `/sys`, block devices and `/dev/zero`, whose size may be unknown.
- **Plain dump**: `--plain` (aliases `--list`, `--no-tui`) prints the default `xxd` layout, from a file or stdin, with `--offset` and `--length`.
- **JSON**: `--json` prints `{"offset", "length", "bytes", "truncated"}`, where `bytes` is a hex string. At most 1 MiB of input is emitted; `truncated` says whether the cap cut data off.

## Requirements

- Linux or macOS
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rshex
./target/release/rshex FILE
```

## Usage

```text
Read-only interactive hex viewer

Usage: rshex [OPTIONS] [FILE]

Arguments:
  [FILE]  File to view; `-` or nothing reads stdin (with --plain or --json)

Options:
  -s, --offset <OFFSET>  Start at this byte offset (decimal or 0x hex)
  -l, --length <LENGTH>  Stop after this many bytes, with --plain or --json (decimal or 0x hex)
      --plain            Print an xxd-style dump to stdout and exit instead of launching the TUI [aliases: --list, --no-tui]
      --json             Emit offset and bytes as JSON (at most 1 MiB of input) and exit
      --no-color         Disable ANSI colors in the TUI (CLI output never has any)
  -h, --help             Print help
  -V, --version          Print version
```

```bash
rshex /usr/bin/true                  # viewer
rshex -s 0x1000 disk.img             # viewer, starting at an offset
rshex --plain -s 16 -l 0x40 file     # dump 64 bytes from offset 16
head -c 32 /dev/urandom | rshex --plain
rshex --json -l 16 /proc/version
```

Like `xxd`, `--plain` without `--length` streams an endless input such as `/dev/zero` until the pipe closes.
The viewer needs a file: it cannot scroll a pipe.

### TUI Keybindings

- `q` / `F10` / `Ctrl+C`: Quit
- `h` `j` `k` `l` or arrows: Move the cursor
- `PageUp` / `PageDown`: Move one page
- `Home` / `End`: Start / end of the line
- `g` / `G`: First / last byte (`G` reads at most 64 MiB to find the end of an input that reports no size)
- `:` or `o`: Jump to an offset
- `/`: Search text (case-sensitive)
- `x`: Search bytes, e.g. `de ad be ef`
- `n` / `N`: Next / previous match
- `Esc`: Cancel a prompt or a running search
- `?` / `F1`: Toggle help overlay

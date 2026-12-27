# rsjson

Interactive JSON explorer with a foldable tree, search, jq paths, and a pretty-printer mode.

## Features

- **Tree view**: Fold and unfold objects and arrays; each folded container shows its size.
- **Search**: Case-insensitive search over keys and values (escapes decoded), with next/previous match. Matches inside folded containers are unfolded.
- **jq paths**: The path of the selected value is always shown; `p` quits and prints it.
- **Faithful output**: Key order, duplicate keys, number text, and string escapes are kept exactly as written. Literal DEL and C1 characters are written as `\u00XX`.
- **Strict parser**: Only one valid RFC 8259 document is accepted (a leading byte order mark is skipped). Errors report line and column. Nesting is limited to 512 levels.
- **Large files**: A 46 MB document opens in well under a second.

## Differences from jq

- `jq` may rewrite numbers and string escapes; `rsjson` does not.
- With duplicate keys, `jq` keeps only the last one, so a printed path selects the last one.
- Concatenated documents (JSON Lines), `NaN`, and `Infinity` are rejected.

## Requirements

- Linux or macOS. On macOS the TUI may fail to read the keyboard when the document comes from stdin; pass a file instead.
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rsjson
./target/release/rsjson file.json
```

## Usage

```text
Usage: rsjson [OPTIONS] [FILE]

Arguments:
  [FILE]  JSON file to explore; `-` or nothing reads standard input

Options:
      --list      Pretty-print the document and exit instead of launching the TUI [alias: --no-tui]
      --json      Emit the reformatted document without colors and exit
      --no-color  Disable ANSI colors in CLI output and TUI
  -h, --help      Print help
  -V, --version   Print version
```

The document is pretty-printed instead of opening the TUI when stdout is not a terminal:

```bash
rsjson data.json                 # explore
curl -s https://... | rsjson     # explore a document from stdin
rsjson data.json | less          # pretty-print
```

### TUI Keybindings

- `q` / `F10` / `Ctrl+C`: Quit
- `j` / `k` or `Up` / `Down`: Move
- `PageUp` / `PageDown`, `g` / `G`: Scroll by page or jump to top / bottom
- `Enter` / `Space`: Fold or unfold
- `l` / `Right`: Unfold, then go to the first child
- `h` / `Left`: Fold, or go to the parent
- `E` / `C`: Expand all / collapse all
- `/`: Search keys and values (`Enter` to find, `Esc` to cancel)
- `n` / `N`: Next / previous match
- `Esc`: Clear the search
- `p`: Quit and print the selected path
- `?` / `F1`: Toggle help overlay

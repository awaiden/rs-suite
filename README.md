# rs-suite

A Cargo workspace monorepo for fast Rust CLI and TUI system utilities.

## Workspace Crates

- **[`rsdu`](crates/rsdu/README.md)** — Fast disk usage analyzer (`rsdu` binary). See [crates/rsdu/README.md](crates/rsdu/README.md).
- **[`rsfetch`](crates/rsfetch/README.md)** — Fast native Linux system information fetcher (`rsfetch` binary). See [crates/rsfetch/README.md](crates/rsfetch/README.md).
- **[`rsfind`](crates/rsfind/README.md)** — Fast parallel file finder with interactive fuzzy TUI (`rsfind` binary). See [crates/rsfind/README.md](crates/rsfind/README.md).
- **[`rsgrep`](crates/rsgrep/README.md)** — Fast parallel content search with interactive split-pane TUI (`rsgrep` binary). See [crates/rsgrep/README.md](crates/rsgrep/README.md).
- **[`rslog`](crates/rslog/README.md)** — Interactive Linux log and systemd `journald` viewer (`rslog` binary). See [crates/rslog/README.md](crates/rslog/README.md).
- **[`rsnet`](crates/rsnet/README.md)** — Interactive Linux network bandwidth and connection-per-process monitor (`rsnet` binary). See [crates/rsnet/README.md](crates/rsnet/README.md).
- **[`rssock`](crates/rssock/README.md)** — Interactive Linux socket and connection explorer (`rssock` binary). See [crates/rssock/README.md](crates/rssock/README.md).
- **[`rssvc`](crates/rssvc/README.md)** — Interactive systemd service manager and inspector (`rssvc` binary). See [crates/rssvc/README.md](crates/rssvc/README.md).
- **[`rstop`](crates/rstop/README.md)** — Interactive system and process monitor (`rstop` binary). See [crates/rstop/README.md](crates/rstop/README.md).
- **[`rsvm`](crates/rsvm/README.md)** — Installer and version manager for the tools above (`rsvm` binary). See [crates/rsvm/README.md](crates/rsvm/README.md).
- **[`rsdf`](crates/rsdf/README.md)** — Disk and mount viewer with live I/O rates (`rsdf` binary). See [crates/rsdf/README.md](crates/rsdf/README.md).
- **[`rsbox`](crates/rsbox/README.md)** — Interactive Podman and Docker container manager (`rsbox` binary). See [crates/rsbox/README.md](crates/rsbox/README.md).
- **[`rscron`](crates/rscron/README.md)** — Viewer for systemd timers and cron jobs (`rscron` binary). See [crates/rscron/README.md](crates/rscron/README.md).
- **[`rssens`](crates/rssens/README.md)** — Temperature, fan, voltage and battery monitor (`rssens` binary). See [crates/rssens/README.md](crates/rssens/README.md).
- **[`rsbench`](crates/rsbench/README.md)** — Command-line benchmarking tool (`rsbench` binary). See [crates/rsbench/README.md](crates/rsbench/README.md).
- **[`rshex`](crates/rshex/README.md)** — Interactive hex viewer (`rshex` binary). See [crates/rshex/README.md](crates/rshex/README.md).
- **[`rsjson`](crates/rsjson/README.md)** — Interactive JSON explorer (`rsjson` binary). See [crates/rsjson/README.md](crates/rsjson/README.md).
- **[`rs-common`](crates/rs-common/)** — Shared internal library for size/rate/duration formatting, TUI color palettes, terminal setup, the config file, completion and man page generation, and `/proc` parsing utilities.

## Installation

```sh
curl -fsSL https://raw.githubusercontent.com/awaiden/rs-suite/main/install.sh | sh
```

The script installs [`rsvm`](crates/rsvm/README.md) into `~/.local/bin` (override with
`INSTALL_DIR`), then runs `rsvm install`: every tool available for your platform (all sixteen on
Linux; `rsdu`, `rsfind`, `rsgrep`, `rsbench`, `rshex`, `rsjson` on macOS arm64). Arguments are passed to `rsvm install`:

```sh
curl -fsSL https://raw.githubusercontent.com/awaiden/rs-suite/main/install.sh | sh -s -- rsdu rstop@0.2.0

# replace binaries that rsvm did not install (for example from an older installer)
curl -fsSL https://raw.githubusercontent.com/awaiden/rs-suite/main/install.sh | sh -s -- --force
```

### Managing Versions

```sh
rsvm                          # TUI
rsvm use rsdu@0.1.0 --local   # pin a version for this directory in ./.rsvmrc
rsvm update                   # latest version of every installed tool
rsvm list --remote
rsvm uninstall rsdu
```

`rsvm` also sets up shell completions and man pages. Run the install script again to update
`rsvm` itself. See [crates/rsvm/README.md](crates/rsvm/README.md) for all commands.

### Supported Prebuilt Targets

| Tool | Linux `x86_64` | Linux `aarch64` | macOS `arm64` |
|---|---|---|---|
| `rsdu` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rsfind` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rsgrep` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rsvm` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rstop` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rsnet` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rssock` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rsfetch` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rslog` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rssvc` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rsdf` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rsbox` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rscron` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rssens` | `x86_64-unknown-linux-musl` | `aarch64-unknown-linux-gnu` | — (Linux only) |
| `rsbench` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rshex` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |
| `rsjson` | `x86_64-unknown-linux-gnu` | `aarch64-unknown-linux-gnu` | `aarch64-apple-darwin` |

All release archives are verified against their `.sha256` checksums before extraction.

### Install via Cargo (From Source)

Requires Rust **1.88+** (edition 2024):

```sh
cargo install --git https://github.com/awaiden/rs-suite rsdu
cargo install --git https://github.com/awaiden/rs-suite rsfetch
cargo install --git https://github.com/awaiden/rs-suite rsfind
cargo install --git https://github.com/awaiden/rs-suite rsgrep
cargo install --git https://github.com/awaiden/rs-suite rslog
cargo install --git https://github.com/awaiden/rs-suite rsnet
cargo install --git https://github.com/awaiden/rs-suite rssock
cargo install --git https://github.com/awaiden/rs-suite rssvc
cargo install --git https://github.com/awaiden/rs-suite rstop
cargo install --git https://github.com/awaiden/rs-suite rsvm
cargo install --git https://github.com/awaiden/rs-suite rsdf
cargo install --git https://github.com/awaiden/rs-suite rsbox
cargo install --git https://github.com/awaiden/rs-suite rscron
cargo install --git https://github.com/awaiden/rs-suite rssens
cargo install --git https://github.com/awaiden/rs-suite rsbench
cargo install --git https://github.com/awaiden/rs-suite rshex
cargo install --git https://github.com/awaiden/rs-suite rsjson
```

### Post-Install: `rsnet` Live Packet Capture (Optional)

`rsnet` works out of the box in `PROCFS-ONLY` fallback mode. To enable live `AF_PACKET` per-packet capture without `sudo`:

```sh
# set it on the real binary, again after each update
sudo setcap cap_net_raw,cap_net_admin=eip "$(rsvm which rsnet)"
```

## Configuration

The TUIs read `~/.config/rs-suite/config.toml` (or `$XDG_CONFIG_HOME/rs-suite/config.toml`,
or the file named by `$RS_SUITE_CONFIG`):

```toml
[theme]
accent = "magenta"
selected_row = { fg = "#ffffff", bg = "blue", bold = true }

[keys]              # pressing the left key acts as the right one
"ctrl+n" = "down"

[rsdu.keys]         # wins over [keys]
"ctrl+n" = "pgdn"
```

Theme names are the fields of `Theme` in [`crates/rs-common/src/tui.rs`](crates/rs-common/src/tui.rs).
`--no-color` wins over the theme. Ctrl-C cannot be remapped.

## Shell Completions and Man Pages

`rsvm` installs them with each tool. By hand, every binary can print its own:

```sh
rsdu --generate bash   # or zsh, fish, man
```

## Build & Test

```bash
# Check, test, and lint the entire workspace
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets

# Build individual binaries
cargo build --release -p rsdu
cargo build --release -p rsfetch
cargo build --release -p rsfind
cargo build --release -p rsgrep
cargo build --release -p rslog
cargo build --release -p rsnet
cargo build --release -p rssock
cargo build --release -p rssvc
cargo build --release -p rstop
cargo build --release -p rsvm
cargo build --release -p rsdf
cargo build --release -p rsbox
cargo build --release -p rscron
cargo build --release -p rssens
cargo build --release -p rsbench
cargo build --release -p rshex
cargo build --release -p rsjson
```

## Releases

All crates share one version, set in the root [`Cargo.toml`](Cargo.toml). A `vX.Y.Z` tag releases
every tool and `<tool>-vX.Y.Z` releases one; the release workflow fails if the tag and the crate
version differ. Changes are listed in [CHANGELOG.md](CHANGELOG.md).

## License

MIT, see [LICENSE](LICENSE).

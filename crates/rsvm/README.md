# rsvm

Installer and version manager for the rs-suite tools.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/awaiden/rs-suite/main/install.sh | sh -s -- rsvm
# or
cargo install --git https://github.com/awaiden/rs-suite rsvm
```

Prebuilt `rsvm` binaries exist from the first release that includes it.
Needs `curl` or `wget`, `tar`, and `sha256sum` or `shasum` at runtime.

## Usage

```sh
rsvm                          # TUI
rsvm install                  # .rsvmrc entries, else every available tool
rsvm install rsdu rsfind@0.1.0
rsvm use rsdu@0.1.0           # global version
rsvm use rsdu@0.1.0 --local   # write ./.rsvmrc
rsvm update                   # latest version of every installed tool
rsvm list --remote
rsvm which rsdu
rsvm uninstall rsdu@0.1.0     # or `rsvm uninstall rsdu` for all of it
```

## Completions and man pages

`install`, `use`, `update` and `uninstall` write bash, zsh and fish completions and man pages
for the global version of each tool, and for `rsvm` itself. `use --local` does not change them.
Releases up to v0.1.0 cannot generate them.

They go under `$RSVM_SHARE_DIR`, else `$XDG_DATA_HOME`, else `~/.local/share`:

- `bash-completion/completions/<tool>`
- `zsh/site-functions/_<tool>`
- `fish/vendor_completions.d/<tool>.fish`
- `man/man1/<tool>.1`

zsh needs one line in `~/.zshrc`, before `compinit`:

```sh
fpath=(~/.local/share/zsh/site-functions $fpath)
```

A file that `rsvm` did not write, or that was changed afterwards, is left alone.

## Configuration

The TUI reads theme and key settings from `~/.config/rs-suite/config.toml`
(override: `RS_SUITE_CONFIG`), shared with the other rs-suite tools; `[rsvm.keys]` applies to
`rsvm` only.

## How it works

- Versions live in `$RSVM_HOME/versions/<tool>/<version>/` (default `~/.local/share/rsvm`).
- Each tool is a symlink to `rsvm`, next to the `rsvm` binary (override: `RSVM_BIN_DIR`).
- Run under a tool's name, `rsvm` executes the version from the nearest `.rsvmrc`, else the
  global one. It never downloads at that point.
- `.rsvmrc` holds one `tool version` pair per line; `#` starts a comment.
- Every download is checked against its published SHA-256.

A file that `rsvm` did not create (for example one from `install.sh`) is only replaced with
`--force`, or after confirming in the TUI.

`rsnet` live capture needs the capability on the real binary, and again after each update:

```sh
sudo setcap cap_net_raw,cap_net_admin=eip "$(rsvm which rsnet)"
```

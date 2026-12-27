# Changelog

All notable changes to this project are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `rsdf`: disk and mount viewer with live I/O rates.
- `rsbox`: interactive Podman and Docker container manager.
- `rscron`: viewer for systemd timers and cron jobs.
- `rssens`: temperature, fan, voltage and battery monitor.
- `rsbench`: command-line benchmarking tool.
- `rshex`: interactive hex viewer.
- `rsjson`: interactive JSON explorer.

### Changed

- `install.sh` only bootstraps `rsvm` and passes its arguments to `rsvm install`. Its
  `--dir`, `--version`, `--from-source`, `--no-verify` and `--dry-run` options are gone; use
  `INSTALL_DIR`, `rsvm install TOOL@VERSION` or `cargo install`.

## [0.2.0] - 2026-12-25

### Added

- `rsvm`, an installer and version manager for the rs-suite tools, with a CLI and a TUI.
  It keeps several versions side by side, selects one globally or per project through
  `.rsvmrc`, and checks every download against its SHA-256 checksum.
- Shell completions and man pages (`<tool> --generate`), set up through `rsvm`.
- Persistent theme and key configuration in `~/.config/rs-suite/config.toml`.
- `install.sh` can install `rsvm` (only when named explicitly), pinned with `RSVM_VERSION`.

### Changed

- All crates share one version, set in the workspace `Cargo.toml`.
- The minimum supported Rust version is 1.88.
- Terminal setup and restore handling is shared between the tools.
- `install.sh --from-source` now installs into `~/.local/bin` (or `--dir` / `INSTALL_DIR`)
  instead of Cargo's bin directory, and honors pinned release tags.
- The release workflow builds every tool from one matrix.
- macOS CI covers `rsfind`, `rsgrep` and `rsvm` in addition to `rs-common` and `rsdu`.

### Fixed

- `install.sh` picks the newest release that has an archive for the requested tool and
  platform, instead of the newest matching tag.
- `install.sh` with a tool-specific tag such as `rsdu-v0.2.0` installs only that tool and
  rejects other tool names.
- `install.sh` removes its temporary directory and exits with a failure status when
  interrupted.
- Releases are no longer published when a build fails or is cancelled.
- Releases are rejected when the tag does not match the Cargo version.
- Prerelease tags are published as prereleases, and `install.sh` does not pick them.
- `rsdu`, `rsfind` and `rsgrep` are tested before their release binaries are built.
- Release archives of `rsfind`, `rsgrep`, `rssock`, `rsfetch`, `rslog` and `rssvc` include
  the crate's own `LICENSE` file.

## [0.1.0] - 2026-11-16

### Added

- First release of the suite: `rsdu`, `rsfind`, `rsgrep`, `rstop`, `rsnet`, `rssock`,
  `rsfetch`, `rslog` and `rssvc`, plus the shared `rs-common` library.
- `install.sh`, which installs prebuilt binaries or builds from source.
- Prebuilt archives with SHA-256 checksums: Linux x86_64 and aarch64 for all tools, and
  macOS arm64 for `rsdu`, `rsfind` and `rsgrep`.

Crate versions were not unified in this release: `rsdu` reported 0.2.0, `rstop` 0.1.1,
and the others 0.1.0.

[Unreleased]: https://github.com/awaiden/rs-suite/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/awaiden/rs-suite/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/awaiden/rs-suite/releases/tag/v0.1.0

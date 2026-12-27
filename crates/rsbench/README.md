# rsbench

Command-line benchmarking tool: run one or more commands repeatedly and compare their time and memory.

## Features

- **Repeated runs**: `--runs` measured runs per command, after `--warmup` unmeasured ones.
- **Statistics**: mean, standard deviation, min and max wall-clock time, mean user and system CPU time, and peak resident set size (`wait4` / `ru_maxrss`).
- **Comparison**: with several commands, reports how many times faster the fastest one is.
- **Failures**: a command that exits unsuccessfully aborts the benchmark unless `--ignore-failure` is given.
- **Safe interrupts**: Ctrl-C, Ctrl-\, `SIGTERM` and `SIGHUP` kill the running command and everything in its process group.
- **JSON output**: `--json` (times in seconds, memory in KiB), with `--no-color` support and control-character sanitization.

## Requirements

- Linux or macOS with `sh` in `PATH`
- Rust toolchain (edition 2024, MSRV 1.88) — only needed if building from source

## Build from Source

```bash
git clone https://github.com/awaiden/rs-suite.git
cd rs-suite
cargo build --release -p rsbench
./target/release/rsbench 'sleep 0.1' 'sleep 0.2'
```

## Usage

```text
Usage: rsbench [OPTIONS] <COMMAND>...

Arguments:
  <COMMAND>...  Commands to benchmark, each run through `sh -c`

Options:
  -r, --runs <RUNS>      Number of measured runs per command [default: 10]
  -w, --warmup <WARMUP>  Number of unmeasured runs before measuring [default: 0]
  -i, --ignore-failure   Keep benchmarking when a command exits with a failure
      --json             Emit results as JSON
      --no-color         Disable ANSI colors
  -h, --help             Print help
  -V, --version          Print version
```

### Example

```text
Benchmark 1: sleep 0.1
  Time (mean ± σ):  101.8 ms ± 899.8 µs    [user: 269.5 µs, system: 1.0 ms]
  Range (min … max): 101.2 ms … 104.3 ms    10 runs
  Max RSS:           4MiB

Benchmark 2: sleep 0.2
  Time (mean ± σ):  201.9 ms ± 397.1 µs    [user: 730.2 µs, system: 1.0 ms]
  Range (min … max): 201.5 ms … 202.5 ms    10 runs
  Max RSS:           4MiB

Summary
  sleep 0.1 is 1.98 ± 0.02 times faster than sleep 0.2
```

## Notes

- Commands run through `sh -c` with stdin, stdout and stderr connected to `/dev/null`. The shell's own startup (under a few milliseconds) is included in every measurement and is not subtracted.
- CPU time and memory cover the shell and the descendants it waited for. Very small programs report the shell's or `rsbench`'s own footprint as their Max RSS.
- A process that leaves the command's process group (for example with `setsid`) is not killed on interrupt.
- A command that needs the terminal (a `sudo` password prompt) fails with an error: run it non-interactively.

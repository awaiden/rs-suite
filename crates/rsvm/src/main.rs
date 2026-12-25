use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitCode};

use clap::Parser;
use rs_common::sanitize_control_chars;
use rsvm::cli::{Args, Command};
use rsvm::remote::Remote;
use rsvm::store::{self, Store, TOOLS, parse_spec, tool_name};
use rsvm::{Installed, output, tui};
use semver::Version;

fn main() -> ExitCode {
    let mut argv = std::env::args_os();
    let invoked = argv.next().unwrap_or_default();
    let name = Path::new(&invoked).file_name().and_then(|n| n.to_str());
    let result = match name.and_then(|n| tool_name(n).ok()) {
        Some(tool) => Err(shim(tool, argv.collect())),
        None => {
            rs_common::generate::exit_if_requested::<Args>();
            let args = Args::parse();
            run(args)
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("rsvm: {}", sanitize_control_chars(&err));
            ExitCode::FAILURE
        }
    }
}

/// Replaces this process with the selected version of `tool`; returns only on failure.
fn shim(tool: &str, args: Vec<OsString>) -> String {
    match locate(tool) {
        Ok(binary) => {
            let err = Process::new(&binary).arg0(tool).args(args).exec();
            format!("cannot run {}: {err}", binary.display())
        }
        Err(err) => err,
    }
}

/// Binary that applies in the current directory. Never touches the network.
fn locate(tool: &str) -> Result<PathBuf, String> {
    let store = Store::from_env()?;
    let cwd = std::env::current_dir().ok();
    let (version, file) = store.resolve(tool, cwd.as_deref())?;
    let binary = store.binary(tool, &version);
    if binary.is_file() {
        return Ok(binary);
    }
    let source = file.map_or_else(String::new, |f| format!(" (required by {})", f.display()));
    Err(format!(
        "{tool} {version} is not installed{source}; run `rsvm install {tool}@{version}`"
    ))
}

fn report(store: &Store, tool: &str, done: &Installed, what: &str) {
    let state = if done.downloaded {
        "installed"
    } else {
        "already installed"
    };
    println!("{tool} {} {state}{what}", done.version);
    for note in done
        .warnings
        .iter()
        .cloned()
        .chain(rsvm::notes(store, tool))
    {
        eprintln!("{note}");
    }
}

fn run(args: Args) -> Result<(), String> {
    let store = Store::from_env()?;
    let remote = Remote::default();
    let cwd = std::env::current_dir().ok();
    let Some(command) = args.command else {
        return tui::run_tui(store, args.no_color);
    };

    match command {
        Command::Install { tools, force } => {
            let wanted = wanted(&remote, &tools, cwd.as_deref())?;
            // Report every conflict before anything is downloaded.
            let conflicts: Vec<String> = wanted
                .iter()
                .filter_map(|(tool, _)| store.check_shim(tool, force).err())
                .collect();
            if !conflicts.is_empty() {
                return Err(conflicts.join("; "));
            }
            for (tool, version) in wanted {
                let done = rsvm::install(&store, &remote, tool, version.as_ref(), force)?;
                let other = store.global()?.remove(tool).filter(|g| *g != done.version);
                let what = other.map_or_else(String::new, |g| format!(" (global stays {g})"));
                report(&store, tool, &done, &what);
            }
        }
        Command::Use { spec, local, force } => {
            let (tool, version) = parse_spec(&spec)?;
            if !spec.contains('@') {
                return Err(format!(
                    "specify a version: {tool}@VERSION or {tool}@latest"
                ));
            }
            let file = local
                .then(|| cwd.as_ref().map(|d| d.join(store::PROJECT_FILE)))
                .map(|f| f.ok_or("cannot determine the current directory"))
                .transpose()?;
            let done = rsvm::select(
                &store,
                &remote,
                tool,
                version.as_ref(),
                file.as_deref(),
                force,
            )?;
            let what = match &file {
                Some(f) => format!(", pinned in {}", f.display()),
                None => ", now global".to_string(),
            };
            report(&store, tool, &done, &what);
        }
        Command::Update { tools, force } => {
            let tools: Vec<&str> = if tools.is_empty() {
                TOOLS
                    .into_iter()
                    .filter(|t| !store.installed(t).is_empty())
                    .collect()
            } else {
                tools
                    .iter()
                    .map(|t| tool_name(t))
                    .collect::<Result<_, _>>()?
            };
            if tools.is_empty() {
                return Err("nothing installed; run `rsvm install`".to_string());
            }
            for tool in tools {
                let done = rsvm::select(&store, &remote, tool, None, None, force)?;
                report(&store, tool, &done, ", now global");
            }
        }
        Command::Uninstall { spec } => {
            let (tool, version) = parse_spec(&spec)?;
            // `@latest` must not widen into removing the whole tool.
            if version.is_none() && spec.contains('@') {
                return Err("uninstall needs a concrete version".to_string());
            }
            let warnings = rsvm::uninstall(&store, tool, version.as_ref())?;
            println!("removed {spec}");
            for warning in warnings {
                eprintln!("{warning}");
            }
        }
        Command::List {
            tool,
            remote: published,
            json,
        } => {
            let tool = tool.as_deref().map(tool_name).transpose()?;
            let rows = output::collect(&store, published.then_some(&remote), tool, cwd.as_deref())?;
            if json {
                println!("{}", output::render_json(&rows)?);
            } else {
                print!("{}", output::render_table(&rows));
            }
        }
        Command::Which { tool } => {
            println!("{}", locate(tool_name(&tool)?)?.display());
        }
    }
    Ok(())
}

/// What `install` should install: the arguments, else the project pins, else everything.
fn wanted(
    remote: &Remote,
    specs: &[String],
    cwd: Option<&Path>,
) -> Result<Vec<(&'static str, Option<Version>)>, String> {
    if !specs.is_empty() {
        return specs.iter().map(|s| parse_spec(s)).collect();
    }
    if let Some(file) = cwd.and_then(store::project_file) {
        let pins = store::project_pins(&file)?;
        if !pins.is_empty() {
            return Ok(pins.into_iter().map(|(t, v)| (t, Some(v))).collect());
        }
    }
    let mut all = Vec::new();
    for tool in TOOLS {
        if remote.assets(tool)?.iter().any(|a| !a.prerelease) {
            all.push((tool, None));
        }
    }
    if all.is_empty() {
        return Err("no builds for this platform".to_string());
    }
    Ok(all)
}

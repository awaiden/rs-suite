//! Offline end-to-end tests: releases are `file://` fixtures.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use rsvm::remote::targets;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Env {
    dir: TempDir,
}

impl Env {
    /// Publishes rsfind 0.1.0 and 0.2.0; each prints its version and arguments.
    /// Only 0.2.0 knows `--generate`; 0.1.0 rejects it like the real old releases.
    fn new() -> Self {
        let env = Self {
            dir: TempDir::new().unwrap(),
        };
        fs::create_dir_all(env.path("work")).unwrap();
        let releases: Vec<Value> = ["0.1.0", "0.2.0"].map(|v| env.publish(v)).into();
        fs::write(env.path("releases.json"), json!(releases).to_string()).unwrap();
        env
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn publish(&self, version: &str) -> Value {
        let tag = format!("v{version}");
        let target = targets()[0];
        let name = format!("rsfind-{tag}-{target}");
        let staging = self.path("fixtures").join(&name);
        fs::create_dir_all(&staging).unwrap();
        let generate = match version {
            "0.1.0" => "exit 2".to_string(),
            _ => format!("echo \"{version} $2\"; exit 0"),
        };
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = --generate ] && {{ {generate}; }}\n\
             echo {version} \"$@\"\nexit ${{FAKE_EXIT:-0}}\n"
        );
        fs::write(staging.join("rsfind"), script).unwrap();
        fs::set_permissions(staging.join("rsfind"), fs::Permissions::from_mode(0o755)).unwrap();

        let fixtures = self.path("fixtures");
        let archive = format!("{name}.tar.gz");
        let status = Command::new("tar")
            .args(["-czf", &archive, &name])
            .current_dir(&fixtures)
            .status()
            .unwrap();
        assert!(status.success());
        let sum = Command::new("sh")
            .args(["-c", "sha256sum \"$1\" || shasum -a 256 \"$1\"", "sh"])
            .arg(&archive)
            .current_dir(&fixtures)
            .output()
            .unwrap();
        assert!(sum.status.success());
        fs::write(fixtures.join(format!("{archive}.sha256")), sum.stdout).unwrap();

        let asset = |file: String| {
            json!({
                "name": file,
                "browser_download_url": format!("file://{}", fixtures.join(&file).display()),
            })
        };
        json!({
            "tag_name": tag,
            "assets": [asset(archive.clone()), asset(format!("{archive}.sha256"))],
        })
    }

    fn command(&self, program: &Path, cwd: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(cwd)
            .stdin(Stdio::null())
            // Not the developer's shell: rsvm prints an extra tip under zsh.
            .env("SHELL", "/bin/sh")
            .env("RSVM_HOME", self.path("home"))
            .env("RSVM_BIN_DIR", self.path("bin"))
            .env("RSVM_SHARE_DIR", self.path("share"))
            .env(
                "RSVM_RELEASES_URL",
                format!("file://{}", self.path("releases.json").display()),
            );
        command
    }

    fn rsvm(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_rsvm")), &self.path("work"))
            .args(args)
            .output()
            .unwrap()
    }

    /// Runs the rsfind shim from `cwd`.
    fn shim(&self, cwd: &Path, args: &[&str]) -> Output {
        self.command(&self.path("bin/rsfind"), cwd)
            .args(args)
            .output()
            .unwrap()
    }
}

fn ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn error(output: Output) -> String {
    assert!(!output.status.success());
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn install_switch_and_project_pin() {
    let env = Env::new();
    let work = env.path("work");
    ok(env.rsvm(&["install", "rsfind@0.1.0"]));
    assert_eq!(ok(env.shim(&work, &["a", "-b"])), "0.1.0 a -b\n");

    // A second version does not change the global one.
    ok(env.rsvm(&["install", "rsfind"]));
    assert_eq!(ok(env.shim(&work, &[])), "0.1.0\n");
    ok(env.rsvm(&["update"]));
    assert_eq!(ok(env.shim(&work, &[])), "0.2.0\n");

    // The nearest .rsvmrc wins, also from a subdirectory.
    ok(env.rsvm(&["use", "rsfind@0.1.0", "--local"]));
    let sub = work.join("a/b");
    fs::create_dir_all(&sub).unwrap();
    assert_eq!(ok(env.shim(&sub, &[])), "0.1.0\n");
    assert_eq!(ok(env.shim(env.dir.path(), &[])), "0.2.0\n");
    assert!(ok(env.rsvm(&["which", "rsfind"])).contains("versions/rsfind/0.1.0/rsfind"));

    let list: Value =
        serde_json::from_str(&ok(env.rsvm(&["list", "rsfind", "--remote", "--json"]))).unwrap();
    assert_eq!(list[0]["version"], "0.2.0");
    assert_eq!(list[0]["global"], true);
    assert_eq!(list[1]["project"], true);

    // Exit codes pass through the shim.
    let status = env
        .command(&env.path("bin/rsfind"), &work)
        .env("FAKE_EXIT", "3")
        .output()
        .unwrap()
        .status;
    assert_eq!(status.code(), Some(3));
}

#[test]
fn uninstall_protects_the_global_version() {
    let env = Env::new();
    ok(env.rsvm(&["install", "rsfind@0.1.0"]));
    ok(env.rsvm(&["install", "rsfind@0.2.0"]));
    assert!(error(env.rsvm(&["uninstall", "rsfind@0.1.0"])).contains("global version"));
    assert!(error(env.rsvm(&["uninstall", "rsfind@latest"])).contains("concrete"));
    ok(env.rsvm(&["uninstall", "rsfind@0.2.0"]));
    ok(env.rsvm(&["uninstall", "rsfind"]));
    assert!(env.path("bin/rsfind").symlink_metadata().is_err());
    assert!(!env.path("home/versions/rsfind").exists());
}

#[test]
fn keeps_foreign_files_unless_forced() {
    let env = Env::new();
    fs::create_dir_all(env.path("bin")).unwrap();
    fs::write(env.path("bin/rsfind"), "mine").unwrap();
    assert!(error(env.rsvm(&["install", "rsfind"])).contains("--force"));
    assert_eq!(fs::read_to_string(env.path("bin/rsfind")).unwrap(), "mine");
    assert!(!env.path("home/versions").exists());

    ok(env.rsvm(&["install", "rsfind", "--force"]));
    assert_eq!(ok(env.shim(&env.path("work"), &[])), "0.2.0\n");
}

#[test]
fn rejects_bad_checksum_and_hostile_pins() {
    let env = Env::new();
    let sum = fs::read_dir(env.path("fixtures"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("v0.1.0") && p.extension().unwrap() == "sha256")
        .unwrap();
    fs::write(sum, format!("{}  x\n", "0".repeat(64))).unwrap();
    assert!(error(env.rsvm(&["install", "rsfind@0.1.0"])).contains("checksum mismatch"));
    assert!(env.path("bin/rsfind").symlink_metadata().is_err());
    assert!(!env.path("home/versions/rsfind/0.1.0").exists());

    ok(env.rsvm(&["install", "rsfind"]));
    let work = env.path("work");
    fs::write(work.join(".rsvmrc"), "rsfind ../../../bin\n").unwrap();
    assert!(error(env.shim(&work, &[])).contains("invalid version"));

    fs::write(work.join(".rsvmrc"), "rsfind 9.9.9\n").unwrap();
    assert!(error(env.shim(&work, &[])).contains("rsvm install rsfind@9.9.9"));
}

/// rsfind's completion files and man page, with the kind each one asks the tool for.
const SHARED: [(&str, &str); 4] = [
    ("share/bash-completion/completions/rsfind", "bash"),
    ("share/zsh/site-functions/_rsfind", "zsh"),
    ("share/fish/vendor_completions.d/rsfind.fish", "fish"),
    ("share/man/man1/rsfind.1", "man"),
];

fn assert_shared(env: &Env, version: Option<&str>) {
    for (file, kind) in SHARED {
        assert_eq!(
            fs::read_to_string(env.path(file)).ok(),
            version.map(|v| format!("{v} {kind}\n")),
            "{file}"
        );
    }
}

#[test]
fn zsh_users_get_the_fpath_line_once() {
    let env = Env::new();
    let install = |version: &str| {
        let out = env
            .command(Path::new(env!("CARGO_BIN_EXE_rsvm")), &env.path("work"))
            .env("SHELL", "/usr/bin/zsh")
            .args(["install", version])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    assert!(install("rsfind@0.1.0").contains("fpath=("));
    assert!(!install("rsfind@0.2.0").contains("fpath=("));
}

#[test]
fn completions_follow_the_global_version() {
    let env = Env::new();

    // A release without `--generate` installs silently and writes nothing for the tool.
    let out = env.rsvm(&["install", "rsfind@0.1.0"]);
    assert!(!String::from_utf8_lossy(&out.stderr).contains("share/"));
    ok(out);
    assert_shared(&env, None);
    let own = env.path("share/zsh/site-functions/_rsvm");
    assert!(fs::read_to_string(&own).unwrap().contains("#compdef rsvm"));
    assert!(env.path("share/man/man1/rsvm.1").is_file());

    ok(env.rsvm(&["use", "rsfind@0.2.0"]));
    assert_shared(&env, Some("0.2.0"));
    ok(env.rsvm(&["use", "rsfind@0.1.0", "--local"]));
    assert_shared(&env, Some("0.2.0"));
    // The shim hands `--generate` to the tool itself.
    let shimmed = ok(env.shim(env.dir.path(), &["--generate", "man"]));
    assert_eq!(shimmed, "0.2.0 man\n");

    ok(env.rsvm(&["use", "rsfind@0.1.0"]));
    assert_shared(&env, None);
    ok(env.rsvm(&["update"]));
    assert_shared(&env, Some("0.2.0"));
    ok(env.rsvm(&["uninstall", "rsfind"]));
    assert_shared(&env, None);
    assert!(own.is_file());
}

#[test]
fn completions_keep_files_rsvm_did_not_write() {
    let env = Env::new();
    let foreign = env.path(SHARED[1].0);
    fs::create_dir_all(foreign.parent().unwrap()).unwrap();
    fs::write(&foreign, "mine").unwrap();

    let out = env.rsvm(&["install", "rsfind@0.2.0"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("not managed by rsvm"));
    ok(out);
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "mine");

    // A file rsvm wrote and somebody changed afterwards is theirs too.
    let edited = env.path(SHARED[0].0);
    fs::write(&edited, "edited").unwrap();
    ok(env.rsvm(&["uninstall", "rsfind"]));
    assert_eq!(fs::read_to_string(&foreign).unwrap(), "mine");
    assert_eq!(fs::read_to_string(&edited).unwrap(), "edited");
    assert!(!env.path(SHARED[2].0).exists());
    assert!(!env.path(SHARED[3].0).exists());
}

#[test]
fn unwritable_share_dir_only_warns() {
    let env = Env::new();
    fs::write(env.path("share"), "not a directory").unwrap();
    let out = env.rsvm(&["install", "rsfind@0.2.0"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot write"));
    ok(out);
    assert_eq!(ok(env.shim(&env.path("work"), &[])), "0.2.0\n");
}

#[test]
fn generates_its_own_completions() {
    let env = Env::new();
    assert!(ok(env.rsvm(&["--generate", "bash"])).contains("rsvm"));
}

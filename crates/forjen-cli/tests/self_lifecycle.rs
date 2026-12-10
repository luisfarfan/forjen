//! `forjen self check|update|rollback` against a release kept in a directory (`file://`), with FORJEN
//! installed in the standalone layout `<prefix>/lib/forjen/<version>/forjen` behind `<prefix>/bin/forjen`.
//! Nothing here reaches the network or the machine's own installation.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NEXT: &str = "0.99.1";

struct World {
    dir: tempfile::TempDir,
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-gnu"),
        _ => None,
    }
}

fn sha256(path: &Path) -> String {
    let out = Command::new("shasum").args(["-a", "256"]).arg(path).output().or_else(|_| Command::new("sha256sum").arg(path).output()).unwrap();
    String::from_utf8_lossy(&out.stdout).split_whitespace().next().unwrap().to_string()
}

impl World {
    /// FORJEN (this build) installed as `current` in the standalone layout, and a release of `NEXT` whose
    /// binary is a script that answers `--version`.
    fn new() -> World {
        let w = World { dir: tempfile::tempdir().unwrap() };
        let current = w.version_dir(env!("CARGO_PKG_VERSION"));
        fs::create_dir_all(&current).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_forjen"), current.join("forjen")).unwrap();
        fs::create_dir_all(w.bin()).unwrap();
        std::os::unix::fs::symlink(current.join("forjen"), w.link()).unwrap();
        fs::create_dir_all(w.path("api")).unwrap();
        fs::write(w.path("api/latest"), format!("{{\"tag_name\": \"v{NEXT}\"}}")).unwrap();
        w.release(NEXT, true);
        w
    }

    /// Resolved: the links `self update` writes point at resolved paths.
    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().canonicalize().unwrap().join(rel)
    }

    fn root(&self) -> PathBuf {
        self.path("prefix/lib/forjen")
    }

    fn version_dir(&self, version: &str) -> PathBuf {
        self.root().join(version)
    }

    fn bin(&self) -> PathBuf {
        self.path("prefix/bin")
    }

    fn link(&self) -> PathBuf {
        self.bin().join("forjen")
    }

    fn archive(version: &str) -> String {
        format!("forjen-v{version}-{}.tar.gz", target().unwrap())
    }

    /// Publishes `version` in `rel/v<version>/`: its archive and SHA256SUMS (or, without `sums`, the
    /// archive's own `.sha256`, as releases before 0.7.0 did).
    fn release(&self, version: &str, sums: bool) {
        let name = Self::archive(version);
        let stem = name.trim_end_matches(".tar.gz");
        let build = self.path(&format!("build-{version}"));
        fs::create_dir_all(build.join(stem)).unwrap();
        let script = build.join(stem).join("forjen");
        fs::write(&script, format!("#!/bin/sh\necho \"forjen {version}\"\n")).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let dir = self.path(&format!("rel/v{version}"));
        fs::create_dir_all(&dir).unwrap();
        let status = Command::new("tar").arg("-czf").arg(dir.join(&name)).arg("-C").arg(&build).arg(stem).status().unwrap();
        assert!(status.success());
        let line = format!("{}  {name}\n", sha256(&dir.join(&name)));
        let _ = fs::remove_file(dir.join("SHA256SUMS"));
        if sums {
            fs::write(dir.join("SHA256SUMS"), line).unwrap();
        } else {
            fs::write(dir.join(format!("{name}.sha256")), line).unwrap();
        }
    }

    fn run_with(&self, program: &Path, args: &[&str], envs: &[(&str, String)]) -> Ran {
        let out = Command::new(program)
            .args(args)
            .current_dir(self.dir.path())
            .env_clear()
            .env("HOME", self.path("home"))
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin().display()))
            .env("FORJEN_HOME", self.path("state"))
            .env("FORJEN_ISOLATED_ENGINE", self.path("engine"))
            .env("FORJEN_RELEASE_API", format!("file://{}", self.path("api").display()))
            .env("FORJEN_RELEASE_DOWNLOAD", format!("file://{}", self.path("rel").display()))
            .envs(envs.iter().map(|(k, v)| (*k, v.as_str())))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    /// Through the link, as a person would type it.
    fn forjen(&self, args: &[&str]) -> Ran {
        self.run_with(&self.link(), args, &[])
    }

    fn points_to(&self) -> PathBuf {
        fs::read_link(self.link()).unwrap()
    }

    fn json(ran: &Ran) -> serde_json::Value {
        serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{e}: {}{}", ran.out, ran.err))
    }
}

#[test]
fn check_reads_the_layout_and_the_latest_release_then_answers_from_its_cache() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let first = w.forjen(&["self", "check", "--json"]);
    assert_eq!(first.code, 0, "{}{}", first.out, first.err);
    let doc = World::json(&first);
    assert_eq!(doc["schema"], "forjen.self-check.v1");
    assert_eq!(doc["tool"], "forjen");
    assert_eq!(doc["installed"], env!("CARGO_PKG_VERSION"));
    assert_eq!(doc["latest"], NEXT);
    assert_eq!(doc["update_available"], true);
    assert_eq!(doc["method"], "standalone");
    assert_eq!(doc["update_command"], "forjen self update");
    assert_eq!(doc["cached"], false);
    let again = World::json(&w.forjen(&["self", "check", "--json"]));
    assert_eq!(again["cached"], true, "the second answer comes from the cache");
    let fresh = World::json(&w.forjen(&["self", "check", "--json", "--refresh"]));
    assert_eq!(fresh["cached"], false);
    let doctor = w.forjen(&["doctor"]);
    assert!(doctor.out.contains("installed by standalone") && doctor.out.contains("leads to it"), "{}", doctor.out);
}

#[test]
fn offline_is_exit_2_with_a_clear_error() {
    let w = World::new();
    let ran = w.run_with(&w.link(), &["self", "check", "--refresh"], &[("FORJEN_RELEASE_API", "https://127.0.0.1:9/releases".into())]);
    assert_eq!(ran.code, 2, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("could not be looked up"), "{}", ran.err);
}

#[test]
fn update_downloads_checks_tries_and_links_the_new_version_and_rollback_goes_back() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let before = w.points_to();
    let dry = w.forjen(&["self", "update", "--dry-run"]);
    assert_eq!(dry.code, 0, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains(&format!("-> {NEXT}")) && w.points_to() == before && !w.version_dir(NEXT).exists(), "{}", dry.out);

    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(w.points_to(), w.version_dir(NEXT).join("forjen"));
    assert!(w.forjen(&["--version"]).out.contains(NEXT));
    assert!(w.version_dir(env!("CARGO_PKG_VERSION")).join("forjen").is_file(), "the previous version is kept");
    let history: serde_json::Value = serde_json::from_slice(&fs::read(w.path("state/self/history.json")).unwrap()).unwrap();
    assert_eq!(history["previous"], env!("CARGO_PKG_VERSION"));
    assert_eq!(history["current"], NEXT);
    let leftovers: Vec<String> =
        fs::read_dir(w.root()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
    assert!(leftovers.is_empty(), "nothing is left half-done: {leftovers:?}");

    // The version that runs now is the script: rollback is asked of the binary that was replaced.
    let old = w.version_dir(env!("CARGO_PKG_VERSION")).join("forjen");
    let back = w.run_with(&old, &["self", "rollback", "--yes"], &[]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    assert_eq!(w.points_to(), old);
    assert!(w.forjen(&["--version"]).out.contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn a_gh_that_is_not_signed_in_checks_nothing_and_refuses_nothing() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    // What a CI runner has: `gh` installed, no token.
    let gh = w.bin().join("gh");
    fs::write(&gh, "#!/bin/sh\necho 'gh auth login' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("not signed in"), "{}", ran.out);
    let old = w.version_dir(env!("CARGO_PKG_VERSION")).join("forjen");
    let back = w.run_with(&old, &["self", "rollback", "--yes"], &[]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    let refused = w.run_with(&w.link(), &["self", "update", "--yes"], &[("FORJEN_REQUIRE_ATTESTATION", "1".into())]);
    assert_eq!(refused.code, 126, "required, it refuses: {}{}", refused.out, refused.err);
}

#[test]
fn update_to_the_installed_version_changes_nothing() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let before = w.points_to();
    let ran = w.forjen(&["self", "update", "--version", env!("CARGO_PKG_VERSION"), "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("up to date"), "{}", ran.out);
    assert_eq!(w.points_to(), before);
    assert!(!w.path("state/self/history.json").exists());
    assert_eq!(fs::read_dir(w.root()).unwrap().count(), 1);
}

#[test]
fn an_archive_whose_checksum_does_not_match_is_refused_and_nothing_changes() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let sums = w.path(&format!("rel/v{NEXT}/SHA256SUMS"));
    fs::write(&sums, format!("{}  {}\n", "0".repeat(64), World::archive(NEXT))).unwrap();
    let before = w.points_to();
    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("SHA-256") && ran.err.contains("refused"), "{}", ran.err);
    assert_eq!(w.points_to(), before);
    assert!(!w.version_dir(NEXT).exists());
    assert_eq!(fs::read_dir(w.root()).unwrap().count(), 1, "no work directory is left behind");
}

#[test]
fn a_release_before_sha256sums_is_checked_by_its_own_sha256_file() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    // 0.6.0 was published with a `.sha256` per archive and no attestation: a signed-in `gh` that would
    // refuse any attestation must not be asked for one.
    let gh = w.bin().join("gh");
    fs::write(&gh, "#!/bin/sh\n[ \"$1\" = auth ] && exit 0\necho 'no attestations found' >&2\nexit 1\n").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    w.release("0.6.0", false);
    let ran = w.forjen(&["self", "update", "--version", "0.6.0", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("before 0.7.0 carry no attestation"), "{}", ran.out);
    assert_eq!(w.points_to(), w.version_dir("0.6.0").join("forjen"));
}

#[test]
fn rollback_without_an_update_has_nothing_to_go_back_to() {
    let w = World::new();
    let ran = w.forjen(&["self", "rollback", "--yes"]);
    assert_eq!(ran.code, 126, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("nothing to roll back"), "{}", ran.err);
}

#[test]
fn rollback_after_an_install_script_upgrade_goes_back_to_the_version_it_left_in_place() {
    // scripts/install.sh moves the link and keeps every version, but writes no self/history.json.
    let w = World::new();
    let current = env!("CARGO_PKG_VERSION");
    let older = w.version_dir("0.0.1");
    fs::create_dir_all(&older).unwrap();
    let script = older.join("forjen");
    fs::write(&script, "#!/bin/sh\necho \"forjen 0.0.1\"\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let dry = w.forjen(&["self", "rollback", "--dry-run"]);
    assert_eq!(dry.code, 0, "{}{}", dry.out, dry.err);
    assert!(dry.out.contains(&format!("{current} -> 0.0.1")), "{}", dry.out);
    assert_eq!(w.points_to(), w.version_dir(current).join("forjen"), "a dry run moves nothing");
    let back = w.forjen(&["self", "rollback", "--yes"]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    assert_eq!(w.points_to(), script);
    // The way forward again is recorded: the version left is rolled back to from the one it went to.
    let again = w.run_with(&w.version_dir(current).join("forjen"), &["self", "rollback", "--yes"], &[]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert_eq!(w.points_to(), w.version_dir(current).join("forjen"));
}

#[test]
fn update_never_removes_a_version_another_installer_put_in_the_layout() {
    if target().is_none() {
        return;
    }
    // An organization pins its own versions in the same layout (scripts of its own, no history).
    let w = World::new();
    let pinned = w.version_dir("0.0.2");
    fs::create_dir_all(&pinned).unwrap();
    fs::write(pinned.join("forjen"), "#!/bin/sh\necho \"forjen 0.0.2\"\n").unwrap();
    fs::set_permissions(pinned.join("forjen"), fs::Permissions::from_mode(0o755)).unwrap();
    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(pinned.join("forjen").is_file(), "the pinned version was pruned: {}", ran.out);
    // A second update, from the script NEXT, prunes only what self update itself installed.
    w.release("9.9.9", true);
    let next = w.version_dir(NEXT).join("forjen");
    let old = w.version_dir(env!("CARGO_PKG_VERSION")).join("forjen");
    let back = w.run_with(&old, &["self", "rollback", "--yes"], &[]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    let again = w.forjen(&["self", "update", "--version", "9.9.9", "--yes"]);
    assert_eq!(again.code, 0, "{}{}", again.out, again.err);
    assert!(pinned.join("forjen").is_file(), "the pinned version was pruned on the second update");
    assert!(!next.exists(), "the version self update installed and no longer needs is pruned");
}

#[test]
fn another_installers_copy_of_the_target_version_is_never_replaced() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let theirs = w.version_dir(NEXT);
    fs::create_dir_all(&theirs).unwrap();
    let body = format!("#!/bin/sh\n# theirs\necho \"forjen {NEXT}\"\n");
    fs::write(theirs.join("forjen"), &body).unwrap();
    fs::set_permissions(theirs.join("forjen"), fs::Permissions::from_mode(0o755)).unwrap();
    let before = w.points_to();
    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_ne!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("another installer"), "{}", ran.err);
    assert_eq!(fs::read_to_string(theirs.join("forjen")).unwrap(), body, "their copy is untouched");
    assert_eq!(w.points_to(), before, "the link did not move");
}

#[test]
fn a_package_manager_installation_is_left_to_the_manager() {
    let w = World::new();
    let cellar = w.path("homebrew/Cellar/forjen/0.6.0/bin");
    fs::create_dir_all(&cellar).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_forjen"), cellar.join("forjen")).unwrap();
    let before = w.points_to();
    let ran = w.run_with(&cellar.join("forjen"), &["self", "update"], &[]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("brew upgrade luisfarfan/tools/forjen"), "{}", ran.out);
    let back = w.run_with(&cellar.join("forjen"), &["self", "rollback"], &[]);
    assert_eq!(back.code, 0, "{}{}", back.out, back.err);
    assert!(back.out.contains("Homebrew keeps no previous version"), "{}", back.out);
    assert_eq!(w.points_to(), before);
}

#[test]
fn update_is_refused_while_the_engine_has_a_run_open() {
    if target().is_none() {
        return;
    }
    let w = World::new();
    let sleeper = Command::new(w.link())
        .args(["run", "--light", "--", "sleep", "30"])
        .current_dir(w.dir.path())
        .env_clear()
        .env("HOME", w.path("home"))
        .env("PATH", "/usr/bin:/bin")
        .env("FORJEN_HOME", w.path("state"))
        .env("FORJEN_ISOLATED_ENGINE", w.path("engine"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    struct Stop(std::process::Child);
    impl Drop for Stop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let _stop = Stop(sleeper);
    let open = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let snapshot = w.forjen(&["engine", "snapshot"]);
        serde_json::from_str::<serde_json::Value>(&snapshot.out).is_ok_and(|v| v["active"].as_array().is_some_and(|a| !a.is_empty()))
    });
    assert!(open, "the run never showed in the engine");
    let before = w.points_to();
    let ran = w.forjen(&["self", "update", "--yes"]);
    assert_eq!(ran.code, 3, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("open run"), "{}", ran.err);
    assert_eq!(w.points_to(), before);
    assert!(!w.version_dir(NEXT).exists());
}

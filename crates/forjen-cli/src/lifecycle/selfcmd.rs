//! `forjen self check|update|rollback`: the life cycle of the FORJEN binary itself, apart from the files it
//! manages in repositories (`forjen update`, `forjen harness update`).
//!
//! An installation a package manager owns (Homebrew, cargo) is never touched: its command is printed and,
//! with `--yes`, run. A standalone one (`<root>/<version>/forjen` behind a symbolic link) is updated by
//! downloading the release archive, checking its SHA-256 (and its provenance, with `gh`), unpacking it
//! beside the current version, trying it, and moving the link in one rename. Nothing of FORJEN's state,
//! configuration, evidence or logs is read or written, except `self/history.json` and the check's cache.

use std::path::{Path, PathBuf};
use std::time::Duration;

use forjen_contract::exit;
use forjen_contract::lifecycle::{SELF_CHECK_SCHEMA, SelfCheck, Version};

use super::release::{self, Fetch};
use super::{Install, Method, detect, which};
use crate::context::{self, VERSION};

/// The network could not be reached: the check did not happen.
pub const OFFLINE: i32 = 2;
/// The engine has work open: the binary is not replaced under it.
pub const BUSY: i32 = 3;

/// The versions `self update` moved between, and the link it moved: what `self rollback` reads.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
struct History {
    previous: String,
    current: String,
    at: String,
    link: PathBuf,
    previous_path: PathBuf,
    current_path: PathBuf,
}

fn history_file() -> PathBuf {
    context::machine_home().join("self").join("history.json")
}

fn read_history() -> Option<History> {
    serde_json::from_slice(&std::fs::read(history_file()).ok()?).ok()
}

fn write_history(history: &History) -> Result<(), String> {
    let file = history_file();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(history).map_err(|e| e.to_string())?;
    crate::materialize::write_atomic(&file, format!("{text}\n").as_bytes())
}

// --- check -------------------------------------------------------------------------------------------------

pub fn check(json: bool, refresh: bool) -> Result<i32, String> {
    let install = detect();
    let (latest, at, cached) = match release::latest(refresh) {
        Ok(found) => found,
        Err(Fetch::Offline(why)) => {
            eprintln!("forjen: the latest release could not be looked up (offline?): {why}");
            return Ok(OFFLINE);
        }
        Err(other) => return Err(format!("the latest release could not be looked up: {}", other.into_message())),
    };
    let update_available = newer(&latest, VERSION);
    let report = SelfCheck {
        schema: SELF_CHECK_SCHEMA.into(),
        tool: "forjen".into(),
        installed: VERSION.into(),
        latest: latest.clone(),
        update_available,
        method: install.method.name().into(),
        update_command: install.method.update_command(),
        checked_at: context::stamp(at as f64),
        cached,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    println!("forjen {VERSION}, installed by {} at {}", report.method, install.exe.display());
    if update_available {
        println!("forjen {latest} is available: {}", report.update_command);
    } else {
        println!("up to date (latest release: {latest}{})", if cached { ", checked within the hour" } else { "" });
    }
    Ok(exit::PASS)
}

fn newer(candidate: &str, than: &str) -> bool {
    matches!((Version::parse(candidate), Version::parse(than)), (Some(a), Some(b)) if a > b)
}

// --- the guard ---------------------------------------------------------------------------------------------

/// Work the engine of this machine holds open, said in a sentence: the binary is not replaced under it.
fn open_work() -> Result<Option<String>, String> {
    let queue = context::queue()?;
    let config = forjen_engine::config::Config::load(&queue.dir)?;
    let picture = forjen_engine::control::snapshot(&queue, &config, 0)?;
    let live = picture.active.iter().filter(|run| run.kind != forjen_contract::run::RunKind::Observed && run.supervised != Some(false)).count();
    let foreign = picture.queue.foreign.len();
    if live == 0 && foreign == 0 {
        return Ok(None);
    }
    Ok(Some(format!(
        "the engine holds {live} open run(s){} (`forjen engine status`): wait for them to end, or cancel them, then run this again. Nothing was changed",
        if foreign > 0 { format!(" and {foreign} other queue(s) run work on this machine") } else { String::new() }
    )))
}

fn refuse_while_busy() -> Result<Option<i32>, String> {
    match open_work()? {
        Some(why) => {
            eprintln!("forjen: {why}");
            Ok(Some(BUSY))
        }
        None => Ok(None),
    }
}

// --- update ------------------------------------------------------------------------------------------------

pub struct UpdateArgs {
    pub version: Option<String>,
    pub dry_run: bool,
    pub yes: bool,
}

pub fn update(args: &UpdateArgs) -> Result<i32, String> {
    let install = detect();
    match &install.method {
        Method::Standalone { root } => standalone_update(&install, root, args),
        Method::Unknown => Err(format!(
            "{} was not installed in a way `self update` manages ({}): {}",
            install.exe.display(),
            "neither Homebrew, cargo nor the standalone layout <root>/<version>/forjen",
            install.method.update_command()
        )),
        managed => managed_update(managed, args.yes),
    }
}

/// Homebrew or cargo own the files: their command, run only when asked.
fn managed_update(method: &Method, yes: bool) -> Result<i32, String> {
    let command = method.update_command();
    if !yes {
        println!("forjen was installed by {}: update it with\n  {command}\n(`forjen self update --yes` runs it)", method.name());
        return Ok(exit::PASS);
    }
    println!("Running: {command}");
    let words: Vec<&str> = command.split_whitespace().collect();
    let status = std::process::Command::new(words[0]).args(&words[1..]).status().map_err(|e| format!("{}: {e}", words[0]))?;
    Ok(status.code().unwrap_or(exit::UNABLE))
}

/// The symbolic link in a directory of programs that leads to `exe`: the one `self update` moves.
fn bin_link(exe: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = std::env::var_os("FORJEN_BIN_DIR") {
        candidates.push(PathBuf::from(dir).join("forjen"));
    }
    candidates.extend(read_history().map(|h| h.link));
    candidates.extend(std::env::current_exe().ok());
    candidates.extend(super::home_dir().map(|h| h.join(".local/bin/forjen")));
    if let Some(paths) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&paths).map(|dir| dir.join("forjen")));
    }
    candidates
        .into_iter()
        .find(|link| link.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()) && link.canonicalize().ok().as_deref() == Some(exe))
}

fn wanted_version(given: Option<&str>) -> Result<String, String> {
    let version = match given {
        Some(given) => given.trim_start_matches('v').to_string(),
        None => release::latest(true)
            .map(|(latest, ..)| latest)
            .map_err(|e| format!("the latest release could not be looked up: {}", e.into_message()))?,
    };
    match Version::parse(&version) {
        Some(_) if version.contains('.') => Ok(version),
        _ => Err(format!("{version:?} is not a version (0.6.0)")),
    }
}

fn standalone_update(install: &Install, root: &Path, args: &UpdateArgs) -> Result<i32, String> {
    let target = wanted_version(args.version.as_deref())?;
    if Version::parse(&target) == Version::parse(VERSION) {
        println!("forjen {VERSION} is up to date ({}): nothing to do", install.exe.display());
        return Ok(exit::PASS);
    }
    let link = bin_link(&install.exe).ok_or_else(|| {
        format!(
            "no symbolic link to {} was found (FORJEN_BIN_DIR, ~/.local/bin, PATH): `self update` moves that link, so it updates nothing without it",
            install.exe.display()
        )
    })?;
    if let Some(code) = refuse_while_busy()? {
        return Ok(code);
    }
    let archive = release::archive_name(&target, release::target()?);
    println!("Update forjen {VERSION} -> {target} (standalone):");
    println!("  download   {archive}, checked against the SHA-256 its release publishes");
    println!("  install    {}", root.join(&target).join("forjen").display());
    println!("  link       {} -> it (forjen {VERSION} stays in {}, for `forjen self rollback`)", link.display(), install.exe.display());
    if args.dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(exit::PASS);
    }
    if !crate::harness::confirm("Apply?", args.yes)? {
        println!("Nothing was changed.");
        return Ok(exit::PASS);
    }
    let installed = install_version(root, &target, &archive)?;
    swap_link(&link, &installed)?;
    let history = History {
        previous: VERSION.into(),
        current: target.clone(),
        at: context::now(),
        link: link.clone(),
        previous_path: install.exe.clone(),
        current_path: installed.clone(),
    };
    write_history(&history)?;
    prune(root, &[&installed, &install.exe]);
    println!("forjen {target} installed: {} -> {}. Undo with `forjen self rollback`.", link.display(), installed.display());
    Ok(exit::PASS)
}

/// Downloads, checks and unpacks `version` into `<root>/<version>/forjen`, tried before it is put there.
fn install_version(root: &Path, version: &str, archive: &str) -> Result<PathBuf, String> {
    let work = tempdir_in(root, &format!(".forjen-{version}.work"))?;
    let result = (|| {
        let file = work.join(archive);
        release::fetch_asset(version, archive, &file).map_err(|e| format!("{archive} could not be downloaded: {}", e.into_message()))?;
        let wanted = release::published_sha256(version, archive, &work)?;
        let got = release::sha256_file(&file)?;
        if got != wanted {
            return Err(format!("{archive} has SHA-256 {got}, and its release publishes {wanted}: it was refused and nothing was installed"));
        }
        attest(&file, version)?;
        let unpacked = work.join("unpacked");
        std::fs::create_dir_all(&unpacked).map_err(|e| e.to_string())?;
        let tar = std::process::Command::new("tar").arg("-xzf").arg(&file).arg("-C").arg(&unpacked).status().map_err(|e| format!("tar: {e}"))?;
        if !tar.success() {
            return Err(format!("{archive} could not be unpacked"));
        }
        let binary = [unpacked.join(archive.trim_end_matches(".tar.gz")).join("forjen"), unpacked.join("forjen")]
            .into_iter()
            .find(|p| p.is_file() && !p.symlink_metadata().is_ok_and(|m| m.file_type().is_symlink()))
            .ok_or_else(|| format!("{archive} holds no forjen binary"))?;
        smoke(&binary, version)?;
        place(root, version, &binary)
    })();
    let _ = std::fs::remove_dir_all(&work);
    result
}

fn tempdir_in(root: &Path, name: &str) -> Result<PathBuf, String> {
    let dir = root.join(format!("{name}.{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// The provenance of the archive, with `gh attestation verify`, when `gh` is there. Required with
/// `FORJEN_REQUIRE_ATTESTATION=1`. Releases before 0.7.0 were published without one.
fn attest(archive: &Path, version: &str) -> Result<(), String> {
    let required = std::env::var("FORJEN_REQUIRE_ATTESTATION").is_ok_and(|v| v == "1");
    let attested = Version::parse(version).is_some_and(|v| v >= Version::parse("0.7.0").expect("a version"));
    let Some(gh) = which("gh") else {
        return if required { Err("FORJEN_REQUIRE_ATTESTATION=1 and `gh` is not on PATH: the provenance cannot be checked".into()) } else { Ok(()) };
    };
    if !attested && !required {
        println!("  note       releases before 0.7.0 carry no attestation: checked by SHA-256 only");
        return Ok(());
    }
    // `gh` installed but signed in nowhere cannot ask for the attestation: that is not a refusal of the archive.
    let signed_in = super::run_within(&gh, &["auth", "status"], Duration::from_secs(20)).is_ok_and(|ran| ran.code == Some(0));
    if !signed_in && !required {
        println!("  note       `gh` is not signed in (gh auth login): the attestation was not checked, the SHA-256 was");
        return Ok(());
    }
    let archive_arg = archive.to_string_lossy();
    let ran = super::run_within(&gh, &["attestation", "verify", &archive_arg, "--repo", release::REPO], Duration::from_secs(120))?;
    if ran.code == Some(0) {
        println!("  verified   build provenance (gh attestation verify)");
        return Ok(());
    }
    Err(format!("gh attestation verify refused the archive: {}{}. Nothing was installed", ran.stdout.trim(), ran.stderr.trim()))
}

/// The binary answers `--version` with the version it is said to be.
fn smoke(binary: &Path, version: &str) -> Result<(), String> {
    let ran = super::run_within(binary, &["--version"], Duration::from_secs(20))?;
    let said = forjen_contract::lifecycle::version_in(&ran.stdout);
    if ran.code == Some(0) && said.is_some() && said == Version::parse(version) {
        return Ok(());
    }
    Err(format!("{} does not answer `--version` with {version} (it said {:?}): it was not installed", binary.display(), ran.stdout.trim()))
}

/// Puts the tried binary at `<root>/<version>/forjen` by renames: a copy already there is replaced whole.
/// The mark `self update` leaves in each version directory it writes: only those are ever pruned. A
/// version another installer put in the same layout (an organization's pinned one) is never removed.
const MARK: &str = ".installed-by-forjen-self";

fn ours(dir: &Path) -> bool {
    dir.join(MARK).is_file()
}

fn place(root: &Path, version: &str, binary: &Path) -> Result<PathBuf, String> {
    let dir = root.join(version);
    // Another installer's copy of this version is never replaced or removed: it may be pinned. It is used
    // only when it is the very binary just downloaded and checked.
    if dir.exists() && !ours(&dir) {
        let same = std::fs::read(dir.join("forjen")).ok().is_some_and(|there| std::fs::read(binary).ok().as_deref() == Some(&there[..]));
        return if same {
            Ok(dir.join("forjen"))
        } else {
            Err(format!(
                "{} was put there by another installer and is not the binary of the {version} release: it was not replaced. Remove it, or install {version} with that installer",
                dir.display()
            ))
        };
    }
    let staged = tempdir_in(root, &format!(".{version}.new"))?;
    std::fs::rename(binary, staged.join("forjen")).map_err(|e| format!("{}: {e}", staged.display()))?;
    std::fs::write(staged.join(MARK), b"").map_err(|e| format!("{}: {e}", staged.display()))?;
    let aside = root.join(format!(".{version}.old.{}", std::process::id()));
    if dir.exists() {
        std::fs::rename(&dir, &aside).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::rename(&staged, &dir).map_err(|e| format!("{}: {e}", staged.display()))?;
    let _ = std::fs::remove_dir_all(&aside);
    Ok(dir.join("forjen"))
}

/// Points `link` at `to` in one rename: a reader sees the old target or the new one, never none.
fn swap_link(link: &Path, to: &Path) -> Result<(), String> {
    let dir = link.parent().ok_or_else(|| format!("{} has no directory", link.display()))?;
    let temporary = dir.join(format!(".forjen.link.{}", std::process::id()));
    let _ = std::fs::remove_file(&temporary);
    std::os::unix::fs::symlink(to, &temporary).map_err(|e| format!("{}: {e}", temporary.display()))?;
    std::fs::rename(&temporary, link).map_err(|e| {
        let _ = std::fs::remove_file(&temporary);
        format!("{}: {e}", link.display())
    })
}

/// Keeps the current and the previous version under `root`, and removes the other version directories that
/// `self update` itself installed. One it did not install is left where it is.
fn prune(root: &Path, keep: &[&Path]) {
    let kept: Vec<PathBuf> = keep.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let a_version = name.contains('.') && !name.starts_with('.') && Version::parse(&name).is_some();
        if a_version && path.join("forjen").is_file() && ours(&path) && !kept.contains(&path) {
            let _ = std::fs::remove_dir_all(&path);
        }
    }
}

// --- rollback ----------------------------------------------------------------------------------------------

pub fn rollback(dry_run: bool, yes: bool) -> Result<i32, String> {
    let install = detect();
    match &install.method {
        Method::Standalone { .. } => {}
        Method::Homebrew => {
            println!(
                "Homebrew keeps no previous version to go back to: install the one you need with scripts/install.sh <tag> (standalone), or reinstall with brew"
            );
            return Ok(exit::PASS);
        }
        Method::Cargo => {
            println!(
                "cargo keeps no previous version: cargo install --locked --git https://github.com/luisfarfan/forjen --tag v<version> forjen-cli"
            );
            return Ok(exit::PASS);
        }
        Method::Unknown => return Err(format!("{} was not installed by `self update`: there is nothing to roll back", install.exe.display())),
    }
    let history = match read_history() {
        // The history describes the version the link leads to: it was written by the last move of the link.
        Some(h) if h.link.canonicalize().ok().is_some_and(|to| Some(to) == h.current_path.canonicalize().ok()) => h,
        _ => from_layout(&install)?,
    };
    if !history.previous_path.is_file() {
        return Err(format!("forjen {} is no longer at {}: there is nothing to roll back to", history.previous, history.previous_path.display()));
    }
    smoke(&history.previous_path, &history.previous)?;
    if let Some(code) = refuse_while_busy()? {
        return Ok(code);
    }
    println!("Roll back forjen {} -> {}:", history.current, history.previous);
    println!("  link       {} -> {}", history.link.display(), history.previous_path.display());
    if dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(exit::PASS);
    }
    if !crate::harness::confirm("Apply?", yes)? {
        println!("Nothing was changed.");
        return Ok(exit::PASS);
    }
    swap_link(&history.link, &history.previous_path)?;
    write_history(&History {
        previous: history.current.clone(),
        current: history.previous.clone(),
        at: context::now(),
        link: history.link.clone(),
        previous_path: history.current_path.clone(),
        current_path: history.previous_path.clone(),
    })?;
    println!("forjen {} is back: {} -> {}", history.previous, history.link.display(), history.previous_path.display());
    Ok(exit::PASS)
}

/// What `self rollback` goes back to when the link was last moved by something other than `self update`
/// (scripts/install.sh keeps every version in the layout and writes no history): the newest version older
/// than the one that runs, kept beside it under the same root.
fn from_layout(install: &Install) -> Result<History, String> {
    let nothing = "no update is recorded (self/history.json) and no older version is kept beside this one: there is nothing to roll back to";
    let Method::Standalone { root } = &install.method else {
        return Err(nothing.into());
    };
    let link = bin_link(&install.exe).ok_or(nothing)?;
    let running = Version::parse(VERSION).ok_or(nothing)?;
    let previous = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // A pre-release is never chosen on its own: going back means the last release before this one.
            let version =
                Version::parse(&name).filter(|v| name.contains('.') && !name.contains(['-', '+']) && !name.starts_with('.') && *v < running)?;
            e.path().join("forjen").is_file().then_some((version, name))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .ok_or(nothing)?;
    Ok(History {
        previous: previous.1.clone(),
        current: VERSION.into(),
        at: context::now(),
        link,
        previous_path: root.join(&previous.1).join("forjen"),
        current_path: install.exe.clone(),
    })
}

// --- doctor ------------------------------------------------------------------------------------------------

/// What `doctor` says about this installation, without the network: each line and whether it is fine.
pub fn installation() -> Vec<(bool, String)> {
    let install = detect();
    let mut lines = vec![(true, format!("forjen {VERSION} installed by {} at {}", install.method.name(), install.exe.display()))];
    match &install.method {
        Method::Standalone { .. } => match bin_link(&install.exe) {
            Some(link) => lines.push((true, format!("{} leads to it: `forjen self update` can replace it", link.display()))),
            None => lines.push((false, "standalone layout without a symbolic link leading to it: `forjen self update` cannot move it".into())),
        },
        Method::Unknown => lines.push((true, "not installed by Homebrew, cargo or install.sh: `forjen self update` does not manage it".into())),
        _ => {}
    }
    if let Some(history) = read_history().filter(|h| h.current == VERSION) {
        let kept = history.previous_path.is_file();
        lines.push((
            true,
            format!("previous version {}{}", history.previous, if kept { " kept for `forjen self rollback`" } else { " no longer kept" }),
        ));
    }
    lines
}

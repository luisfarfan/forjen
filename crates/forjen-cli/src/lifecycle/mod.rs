//! The life cycle of binaries: how this FORJEN is installed (`forjen self`) and whether the tools a harness
//! requires are there (`forjen tools`). Native first: the network is `curl`, archives are `tar`, provenance
//! is `gh`; FORJEN adds no client of its own for any of them.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub mod release;
pub mod selfcmd;
pub mod tools;

#[derive(clap::Subcommand)]
pub enum SelfCommand {
    /// Whether a newer release is published, and how this binary is installed. One request, cached for an
    /// hour. Exit 0 when the check worked (even with an update available), 2 when offline.
    Check {
        #[arg(long)]
        json: bool,
        /// Ask again instead of using the answer of the last hour.
        #[arg(long)]
        refresh: bool,
    },
    /// Install the latest release (or `--version`). Homebrew and cargo installations are left to their
    /// manager: its command is printed, and run with `--yes`. A standalone installation is downloaded,
    /// checked against its SHA-256 (and its attestation, with `gh`), tried and then linked. Refused (exit 3)
    /// while the engine has work open.
    Update {
        /// The version to install instead of the latest (`0.6.0`).
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
        /// Show what it would do and change nothing.
        #[arg(long)]
        dry_run: bool,
        /// Apply without asking.
        #[arg(long, short)]
        yes: bool,
    },
    /// Go back to the version `self update` replaced, when it is still there.
    Rollback {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(clap::Subcommand)]
pub enum ToolsCommand {
    /// Each tool the harness requires: on PATH, and its version against the requirement. Exit 0 when all
    /// are met, 1 when one is missing or does not meet it.
    Check {
        /// Also ask each tool whether a newer release is out (`<tool> self check --json`).
        #[arg(long)]
        online: bool,
        #[arg(long)]
        json: bool,
    },
}

pub fn self_command(command: SelfCommand) -> Result<i32, String> {
    match command {
        SelfCommand::Check { json, refresh } => selfcmd::check(json, refresh),
        SelfCommand::Update { version, dry_run, yes } => selfcmd::update(&selfcmd::UpdateArgs { version, dry_run, yes }),
        SelfCommand::Rollback { dry_run, yes } => selfcmd::rollback(dry_run, yes),
    }
}

pub fn tools_command(ctx: &crate::context::Ctx, command: ToolsCommand) -> Result<i32, String> {
    match command {
        ToolsCommand::Check { online, json } => tools::check(ctx, online, json),
    }
}

/// How this binary came to be where it is, read from its resolved path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    Homebrew,
    Cargo,
    /// `<root>/<version>/forjen`, reached through a symbolic link in a directory of programs.
    Standalone {
        root: PathBuf,
    },
    Unknown,
}

impl Method {
    pub fn name(&self) -> &'static str {
        match self {
            Method::Homebrew => "homebrew",
            Method::Cargo => "cargo",
            Method::Standalone { .. } => "standalone",
            Method::Unknown => "unknown",
        }
    }

    /// The command that updates an installation of this kind.
    pub fn update_command(&self) -> String {
        match self {
            Method::Homebrew => "brew upgrade luisfarfan/tools/forjen".into(),
            Method::Cargo => "cargo install --locked --git https://github.com/luisfarfan/forjen forjen-cli".into(),
            Method::Standalone { .. } => "forjen self update".into(),
            Method::Unknown => "reinstall with scripts/install.sh (https://github.com/luisfarfan/forjen#install), then `forjen self update`".into(),
        }
    }
}

/// The binary that runs, resolved, and how it was installed.
pub struct Install {
    pub exe: PathBuf,
    pub method: Method,
}

pub fn detect() -> Install {
    let exe = std::env::current_exe().ok().map(|raw| raw.canonicalize().unwrap_or(raw)).unwrap_or_default();
    let method = method_of(&exe, cargo_bin().as_deref());
    Install { exe, method }
}

fn cargo_bin() -> Option<PathBuf> {
    let home = std::env::var_os("CARGO_HOME").map(PathBuf::from).or_else(|| home_dir().map(|h| h.join(".cargo")))?;
    let bin = home.join("bin");
    Some(bin.canonicalize().unwrap_or(bin))
}

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// The method an executable at this resolved path was installed by.
pub fn method_of(exe: &Path, cargo_bin: Option<&Path>) -> Method {
    if exe.components().any(|c| matches!(c.as_os_str().to_str(), Some("Cellar" | "Caskroom"))) {
        return Method::Homebrew;
    }
    if cargo_bin.is_some_and(|bin| exe.parent() == Some(bin)) {
        return Method::Cargo;
    }
    let versioned = exe
        .parent()
        .and_then(|dir| dir.file_name())
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.contains('.') && forjen_contract::lifecycle::Version::parse(name).is_some() && !name.starts_with('v'));
    match exe.parent().and_then(Path::parent) {
        Some(root) if versioned && exe.file_name().is_some_and(|n| n == "forjen") => Method::Standalone { root: root.to_path_buf() },
        _ => Method::Unknown,
    }
}

/// Where `program` is on `PATH`, if anywhere.
pub fn which(program: &str) -> Option<PathBuf> {
    if program.contains('/') {
        return Path::new(program).is_file().then(|| PathBuf::from(program));
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths).map(|dir| dir.join(program)).find(|candidate| candidate.is_file())
}

/// What a program printed, and how it ended.
pub struct Ran {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a program with no input and stops it after `limit`: a tool that hangs does not hang FORJEN.
pub fn run_within(program: &Path, args: &[&str], limit: Duration) -> Result<Ran, String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(pipe) = pipe {
                let _ = pipe.take(1024 * 1024).read_to_string(&mut text);
            }
            text
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{} did not answer within {}s", program.display(), limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    Ok(Ran { code: status.code(), stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_method_is_read_from_the_resolved_path() {
        let cargo = Path::new("/home/u/.cargo/bin");
        let of = |p: &str| method_of(Path::new(p), Some(cargo));
        assert_eq!(of("/opt/homebrew/Cellar/forjen/0.6.0/bin/forjen"), Method::Homebrew);
        assert_eq!(of("/usr/local/Cellar/forjen/0.6.0/bin/forjen"), Method::Homebrew);
        assert_eq!(of("/opt/homebrew/Caskroom/forjen/0.6.0/forjen"), Method::Homebrew);
        assert_eq!(of("/home/u/.cargo/bin/forjen"), Method::Cargo);
        assert_eq!(of("/home/u/.local/lib/forjen/0.6.0/forjen"), Method::Standalone { root: "/home/u/.local/lib/forjen".into() });
        assert_eq!(of("/home/u/.local/lib/acme-forjen/0.5.0/forjen"), Method::Standalone { root: "/home/u/.local/lib/acme-forjen".into() });
        assert_eq!(of("/home/u/.local/lib/forjen/0.6.0-rc.1/forjen"), Method::Standalone { root: "/home/u/.local/lib/forjen".into() });
        assert_eq!(of("/home/u/.local/bin/forjen"), Method::Unknown);
        assert_eq!(of("/home/u/src/forjen/target/release/forjen"), Method::Unknown);
        assert_eq!(of("/home/u/.local/lib/forjen/v0.6.0/forjen"), Method::Unknown, "the directory is the version, not the tag");
        assert_eq!(of("/home/u/.local/lib/forjen/0.6.0/other"), Method::Unknown);
    }

    #[test]
    fn a_program_that_hangs_is_stopped() {
        let Some(sleep) = which("sleep") else { return };
        let started = Instant::now();
        assert!(run_within(&sleep, &["5"], Duration::from_millis(200)).is_err());
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}

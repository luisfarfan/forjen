//! A repository's identity: `git:<root commit sha>`. It is the same from every clone, every worktree
//! and every folder name, so it survives a rename or a move. Without commits there is none, and one is
//! never guessed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use forjen_static::vcs::Repo;

/// What can be said about the identity of the repository in a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Identity {
    Known(String),
    /// Not judged, and why.
    Unable(String),
}

/// The identity of the repository whose working tree is `dir`: the parentless commit reachable from
/// HEAD (the smallest sha when there are several).
pub fn of(dir: &Path) -> Identity {
    // Asked several times per repository in one command (each agent, each report): git runs once.
    static SEEN: OnceLock<Mutex<HashMap<PathBuf, Identity>>> = OnceLock::new();
    let key = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let seen = SEEN.get_or_init(Mutex::default);
    if let Some(known) = seen.lock().ok().and_then(|m| m.get(&key).cloned()) {
        return known;
    }
    let found = read(dir);
    if let Ok(mut m) = seen.lock() {
        m.insert(key, found.clone());
    }
    found
}

fn read(dir: &Path) -> Identity {
    let repo = match Repo::discover(dir) {
        Ok(Some(repo)) => repo,
        Ok(None) => return Identity::Unable("git cannot read this repository".into()),
        Err(why) => return Identity::Unable(why),
    };
    // git walks up: an empty or broken `.git` here would answer with the enclosing repository.
    if repo.root().canonicalize().ok() != dir.canonicalize().ok() {
        return Identity::Unable(format!(
            "git reads {} here, not a repository of its own: this folder's .git is empty or broken",
            repo.root().display()
        ));
    }
    if repo.head().is_none() {
        return Identity::Unable("no commits: a repository without history has no identity".into());
    }
    // A shallow clone stops at a commit that is not the root: its root would be a guess.
    if repo.is_shallow() {
        return Identity::Unable("shallow clone: its root commit is not known (git fetch --unshallow)".into());
    }
    match repo.root_commits().into_iter().next() {
        Some(root) => Identity::Known(format!("git:{root}")),
        None => Identity::Unable("no root commit is reachable from HEAD".into()),
    }
}

/// How a directory that holds `.git` is related to its repository.
#[derive(Debug, PartialEq, Eq)]
pub enum Checkout {
    /// A repository's own working tree; its git directory.
    Main(PathBuf),
    /// A linked worktree of the repository whose git directory is given.
    Linked(PathBuf),
}

impl Checkout {
    /// The git directory shared by the repository and all its worktrees.
    pub fn common(&self) -> &Path {
        match self {
            Checkout::Main(dir) | Checkout::Linked(dir) => dir,
        }
    }
}

/// Reads `<dir>/.git` as text, never running anything: a directory is a repository; a file says
/// `gitdir: <path>`, which for a linked worktree is `<common>/worktrees/<name>`.
pub fn checkout(dir: &Path) -> Option<Checkout> {
    let dot_git = dir.join(".git");
    let meta = std::fs::symlink_metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(Checkout::Main(dot_git.canonicalize().unwrap_or(dot_git)));
    }
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let target = Path::new(target);
    let git_dir = if target.is_absolute() { target.to_path_buf() } else { dir.join(target) };
    let git_dir = git_dir.canonicalize().ok()?;
    let linked = git_dir.parent().is_some_and(|p| p.file_name().is_some_and(|n| n == "worktrees"));
    if !linked {
        // A submodule or a separate git directory: a repository of its own.
        return Some(Checkout::Main(git_dir));
    }
    let common = std::fs::read_to_string(git_dir.join("commondir")).ok()?;
    let common = Path::new(common.trim());
    let common = if common.is_absolute() { common.to_path_buf() } else { git_dir.join(common) };
    Some(Checkout::Linked(common.canonicalize().ok()?))
}

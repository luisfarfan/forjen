//! Synthetic organizations for the certification of the harness: a machine (`FORJEN_HOME`), a workspace of
//! repositories and a harness root, all in one temporary directory. No name, path or content of a real
//! company appears here (D10).

#![allow(dead_code)] // each test file of the certification uses a part of this

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    pub fn all(&self) -> String {
        format!("{}{}", self.out, self.err)
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.out).unwrap_or_else(|e| panic!("not JSON ({e}):\n{}\n{}", self.out, self.err))
    }
}

pub fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn id_of(dir: &Path) -> String {
    format!("git:{}", git_in(dir, &["rev-list", "--max-parents=0", "HEAD"]).lines().next().unwrap())
}

pub fn head(dir: &Path) -> String {
    git_in(dir, &["rev-parse", "HEAD"])
}

pub fn clean(dir: &Path) -> bool {
    git_in(dir, &["status", "--porcelain"]).is_empty()
}

/// Every file under `dir` with its bytes, by relative path (`.git` and FORJEN's journal included).
pub fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

pub fn put(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

pub fn text(root: &Path, rel: &str) -> String {
    fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

pub struct World {
    pub dir: tempfile::TempDir,
}

impl World {
    pub fn new() -> World {
        let world = World { dir: tempfile::tempdir().unwrap() };
        fs::create_dir_all(world.home()).unwrap();
        fs::create_dir_all(world.ws()).unwrap();
        world
    }

    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    pub fn ws(&self) -> PathBuf {
        self.dir.path().join("work/ws")
    }

    pub fn work(&self) -> PathBuf {
        self.dir.path().join("work")
    }

    pub fn harness(&self) -> PathBuf {
        self.work().join("harness")
    }

    /// A repository at `rel` (under the workspace) with one commit holding `files` and a README of its own.
    pub fn repo(&self, rel: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.ws().join(rel);
        fs::create_dir_all(&dir).unwrap();
        put(&dir, "README.md", &format!("{rel}\n"));
        for (path, body) in files {
            put(&dir, path, body);
        }
        git_in(&dir, &["init", "-q"]);
        git_in(&dir, &["add", "-A"]);
        git_in(&dir, &["commit", "-q", "-m", &format!("first of {rel}")]);
        dir
    }

    pub fn run_in(&self, cwd: &Path, org: Option<&str>, args: &[&str]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_forjen"));
        command
            .current_dir(cwd)
            .args(args)
            .env("FORJEN_HOME", self.home())
            .env("FORJEN_ISOLATED_ENGINE", self.home())
            .env("FORJEN_CACHE_DIR", self.home().join("cache"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("FORJEN_ORG")
            .stdin(Stdio::null());
        if let Some(org) = org {
            command.env("FORJEN_ORG", org);
        }
        let out = command.output().unwrap();
        Ran {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into(),
            err: String::from_utf8_lossy(&out.stderr).into(),
        }
    }

    pub fn forjen(&self, cwd: &Path, args: &[&str]) -> Ran {
        self.run_in(cwd, None, args)
    }

    pub fn at_harness(&self, args: &[&str]) -> Ran {
        self.forjen(&self.harness(), args)
    }

    /// The harness root of organization `org` at `dir` (under `work/`), scaffolded with `with` integrations.
    pub fn init_at(&self, dir: &str, org: &str, with: &str) -> PathBuf {
        let mut args = vec!["harness", "init", dir, "--org", org, "--yes"];
        if !with.is_empty() {
            args.extend(["--with", with]);
        }
        let ran = self.forjen(&self.work(), &args);
        assert_eq!(ran.code, 0, "{}", ran.all());
        self.work().join(dir)
    }

    /// The harness root of organization `acme` at `work/harness`.
    pub fn init(&self, with: &str) {
        self.init_at("harness", "acme", with);
    }

    /// `harness import ../ws` in the harness root.
    pub fn import(&self) -> Ran {
        self.at_harness(&["harness", "import", "../ws", "--yes"])
    }

    pub fn fleet(&self, text: &str) {
        fs::write(self.harness().join("fleet.toml"), format!("schema = 1\n{text}")).unwrap();
    }

    /// FORJEN installed in a repository of the workspace, its files kept out of version control.
    pub fn install(&self, rel: &str) {
        let ran = self.forjen(&self.ws().join(rel), &["init", "--yes", "--mode", "local"]);
        assert_eq!(ran.code, 0, "{}", ran.all());
    }
}

/// The file FORJEN wrote in `.claude/skills/` of a repository where FORJEN is installed.
pub fn skill_of(dir: &Path) -> String {
    tree(dir).into_keys().find(|p| p.starts_with(".claude/skills/")).expect("init wrote a skill")
}

/// The bytes a session of each agent loads before the person types anything: the instruction file it
/// reads at start (with what that file imports) and the front matter of each skill it lists (name and
/// description; a skill's body is read only when the skill is used).
pub struct Context {
    pub claude: usize,
    pub codex: usize,
}

fn front_matter(body: &str) -> usize {
    let mut lines = body.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return 0;
    }
    let mut size = 4;
    for line in lines {
        size += line.len();
        if line.trim_end() == "---" {
            return size;
        }
    }
    0
}

fn skills_in(dir: &Path, base: &str) -> usize {
    tree(dir)
        .into_iter()
        .filter(|(p, _)| p.starts_with(base) && p.ends_with("/SKILL.md"))
        .map(|(_, b)| front_matter(&String::from_utf8_lossy(&b)))
        .sum()
}

fn size(dir: &Path, rel: &str) -> usize {
    fs::metadata(dir.join(rel)).map(|m| m.len() as usize).unwrap_or(0)
}

/// Claude Code reads `CLAUDE.md` and what it imports with `@AGENTS.md`; Codex reads `AGENTS.md`.
pub fn context_of(dir: &Path) -> Context {
    let claude_md = fs::read_to_string(dir.join("CLAUDE.md")).unwrap_or_default();
    let imported = if claude_md.contains("@AGENTS.md") { size(dir, "AGENTS.md") } else { 0 };
    Context {
        claude: claude_md.len() + imported + skills_in(dir, ".claude/skills/"),
        codex: size(dir, "AGENTS.md") + skills_in(dir, ".agents/skills/"),
    }
}

//! Installing FORJEN in a repository: what each agent needs, in the format it reads, and nothing more.
//! The content is small on purpose: the files point at the binary, where the logic and the guides live.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};

use forjen_contract::lock::{Lock, LockedPack, ManagedKind};
use forjen_contract::pack::Receiver;
use forjen_contract::profile::{Mode, Profile};
use forjen_contract::report::CheckReport;
use forjen_static::packs::Pack;
use forjen_static::policy_delta::PROFILE_FILE;
use forjen_static::vcs::Rev;

use crate::context::{Ctx, LOCK_FILE, VERSION};
use crate::materialize::{self, Action, Item, Plan, Planner};
use crate::pack::{AgentFile, PackFile};

/// The guides an agent gets a skill for: the three ways into a piece of work, and evolving what agents know.
pub const GUIDES: [&str; 4] = ["start", "improve", "maintain", "evolve"];
/// The guides by topic, read on demand with `forjen guide <topic>`.
pub const TOPICS: [&str; 7] = ["architecture", "design", "testing", "security", "observability", "regressions", "harness"];
pub const AGENTS: [&str; 2] = ["claude", "codex"];

fn hook(path: &str, agent: &str, event: &str, name: &str, timeout: u64) -> Item {
    let content = serde_json::json!({"event": event, "command": format!("{}{agent} {name}", materialize::HOOK_PREFIX), "timeout": timeout});
    Item {
        path: path.into(),
        kind: ManagedKind::JsonEntry,
        content: content.to_string(),
        source: format!("core/hook/{agent}/{name}"),
        key: event.into(),
    }
}

fn file(path: String, pack: &Pack, source: &str) -> Result<Item, String> {
    let content = pack.files.get(source).ok_or_else(|| format!("pack {}: {source} is missing", pack.name))?;
    Ok(Item { path, kind: ManagedKind::File, content: content.clone(), source: format!("{}/{source}", pack.name), key: String::new() })
}

/// Where a repository's rules are kept: Claude Code reads them there; other agents are sent there from
/// AGENTS.md.
const RULES: &str = ".claude/rules";

/// What AGENTS.md adds for agents that read no rules of their own, when the repository has rules.
const RULES_POINTER: &str = "\nThis repository's rules are in `.claude/rules/`. Before you act, read each that applies: one whose front \
matter names `paths` applies when you touch those paths; any other, always.\n";

/// The agent the rules are written for: Claude Code, which reads them, or else the first one installed.
fn rules_agent(profile: &Profile) -> &str {
    let agents = &profile.harness.agents;
    if agents.iter().any(|a| a == "claude") { "claude" } else { agents.first().map_or("claude", String::as_str) }
}

/// The files of the local packs this agent gets in this repository, where it reads each kind.
fn from_packs(ctx: &Ctx, profile: &Profile, given: &[PackFile], agent: &str, skills: &str) -> Result<Vec<Item>, String> {
    if given.is_empty() {
        return Ok(Vec::new());
    }
    let repo = ctx.repo_name();
    let id = match crate::organization::identity::of(&ctx.root) {
        crate::organization::identity::Identity::Known(id) => id,
        crate::organization::identity::Identity::Unable(_) => String::new(),
    };
    let receiver = Receiver { repo: &repo, id: &id, tags: &profile.harness.tags, agent };
    let mut items = Vec::new();
    for file in given {
        if !file.for_receiver(&receiver)? {
            continue;
        }
        // Only Claude Code has directories of rules and of commands. The rules are written once, and other
        // agents are sent to them from AGENTS.md.
        let path = match file.kind {
            AgentFile::Skill | AgentFile::SkillFile => format!("{skills}/{}/{}", file.name, file.rel),
            AgentFile::Rule if agent == rules_agent(profile) => format!("{RULES}/{}", file.rel),
            AgentFile::Command if agent == "claude" => format!(".claude/commands/{}", file.rel),
            AgentFile::Rule | AgentFile::Command => continue,
        };
        items.push(Item { path, kind: ManagedKind::File, content: file.text.clone(), source: file.source(), key: String::new() });
    }
    Ok(items)
}

/// Everything FORJEN wants in this repository for this profile.
pub fn desired(ctx: &Ctx, profile: &Profile, pack: &Pack) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    let given = crate::pack::agent_files(&profile.harness.packs)?;
    let block = pack.files.get("agents/block.md").ok_or("pack core: agents/block.md is missing")?;
    items.push(Item {
        path: "AGENTS.md".into(),
        kind: ManagedKind::Block,
        content: block.clone(),
        source: "core/agents/block.md".into(),
        key: String::new(),
    });
    for agent in &profile.harness.agents {
        let (skills, hooks) = match agent.as_str() {
            "claude" => {
                // Claude Code reads AGENTS.md by itself only where there is no CLAUDE.md: import it.
                let existing = forjen_static::safe::read_text(&ctx.root, "CLAUDE.md", forjen_static::safe::MAX_FILE_BYTES).unwrap_or_default();
                let outside: String =
                    existing.split(materialize::BLOCK_END).map(|part| part.split("<!-- forjen:begin").next().unwrap_or("")).collect();
                if !outside.contains("@AGENTS.md") {
                    items.push(Item {
                        path: "CLAUDE.md".into(),
                        kind: ManagedKind::Block,
                        content: "@AGENTS.md\n".into(),
                        source: "core/agents/claude-import".into(),
                        key: String::new(),
                    });
                }
                (".claude/skills", if profile.harness.mode == Mode::Local { ".claude/settings.local.json" } else { ".claude/settings.json" })
            }
            "codex" => (".agents/skills", ".codex/hooks.json"),
            other => {
                return Err(format!("unknown agent {other:?} in [harness] agents (known: {})", AGENTS.join(", ")));
            }
        };
        for guide in GUIDES {
            items.push(file(format!("{skills}/forjen-{guide}/SKILL.md"), pack, &format!("agents/skill-{guide}.md"))?);
        }
        items.extend(from_packs(ctx, profile, &given, agent, skills)?);
        if profile.harness.hooks {
            items.push(hook(hooks, agent, "SessionStart", "session-start", 10));
            items.push(hook(hooks, agent, "Stop", "stop", 120));
        }
    }
    let has_rules = items.iter().any(|i| i.path.starts_with(&format!("{RULES}/")));
    if has_rules && profile.harness.agents.iter().any(|a| a != "claude") {
        items[0].content.push_str(RULES_POINTER);
    }
    Ok(items)
}

fn tracked(ctx: &Ctx) -> BTreeSet<String> {
    let Some(repo) = &ctx.repo else {
        return BTreeSet::new();
    };
    repo.head().and_then(|head| repo.paths(&Rev::Commit(head)).ok()).unwrap_or_default().into_iter().collect()
}

pub fn plan(ctx: &Ctx, items: &[Item], mode: Mode) -> Result<Plan, String> {
    let lock = ctx.lock()?;
    let tracked = tracked(ctx);
    let is_tracked = |path: &str| tracked.contains(path);
    Ok(Planner { root: &ctx.root, lock: lock.as_ref(), mode, tracked: &is_tracked, pending: Default::default() }.plan(items))
}

/// A pack the profile still lists that resolves to no item at all on this machine, while files it gave are
/// here: they are not removed because a pack came out empty (a replaced or half-written pack is not a decision
/// to take them away). Taking the pack out of `[harness] packs` is.
fn refuse_emptied_packs(profile: &Profile, lock: Option<&Lock>, plan: &Plan) -> Result<(), String> {
    let Some(lock) = lock else {
        return Ok(());
    };
    for name in profile.harness.packs.iter().filter(|n| n.as_str() != "core") {
        let Ok(files) = crate::pack::local_pack(name) else {
            continue; // a pack that is not there fails the update on its own
        };
        if files.keys().any(|path| crate::pack::items::agent_file(path).is_some()) {
            continue;
        }
        let from = format!("{name}/");
        let lost: Vec<&str> = plan
            .steps
            .iter()
            .filter(|s| matches!(s.action, Action::Remove) && lock.entry(&s.path).is_some_and(|m| m.source.starts_with(&from)))
            .map(|s| s.path.as_str())
            .collect();
        if let Some(first) = lost.first() {
            return Err(format!(
                "pack {name} has no skill, rule or command on this machine, and {} file(s) here came from it ({first}…): FORJEN does not remove them \
                 because a pack came out empty. Nothing was changed. Bring the pack back (`forjen pack history {name}`, `forjen pack rollback {name}`), \
                 or take it out of [harness] packs to remove its files",
                lost.len()
            ));
        }
    }
    Ok(())
}

pub fn print_plan(plan: &Plan, extra: &[(String, String)]) {
    for (path, _) in extra {
        println!("  create     {path}");
    }
    for step in &plan.steps {
        let what = match step.kind {
            ManagedKind::File => String::new(),
            ManagedKind::Block => " (its FORJEN block)".to_string(),
            ManagedKind::JsonEntry => format!(" ({} hook)", step.key),
        };
        match &step.action {
            Action::Create => println!("  create     {}{what}", step.path),
            Action::Update => println!("  update     {}{what}", step.path),
            Action::Adopt => println!("  adopt      {}{what}", step.path),
            Action::Remove => println!("  remove     {}{what}", step.path),
            Action::Unchanged => {}
            Action::Keep(why) => println!("  keep       {}{what}: {why}", step.path),
        }
    }
}

pub fn confirm(question: &str, yes: bool) -> Result<bool, String> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        return Err("nothing was changed: pass --yes to apply this plan without a prompt".into());
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn lock_for(profile: &Profile, pack: &Pack) -> Result<Lock, String> {
    let mut lock = Lock::new(VERSION, profile.harness.mode);
    let manifest = pack.manifest()?;
    lock.packs.push(LockedPack { name: manifest.name, version: manifest.version, sha256: pack.sha256(), origin: pack.origin.clone() });
    lock.packs.extend(crate::commands::locked_packs(&profile.harness.packs)?);
    Ok(lock)
}

/// What a repository is enrolled with beyond what discovery finds: the packs, the tags and the
/// organization its profile names. `forjen init` gives packs only; `harness update` gives the fleet's.
#[derive(Default)]
pub struct Enrol {
    pub packs: Vec<String>,
    pub tags: Vec<String>,
    pub org: Option<String>,
    /// The organization's `[policy] hooks`, when it says one.
    pub hooks: Option<bool>,
}

/// The profile `init` proposes: the commands discovery found, for a person to review.
pub fn proposed_profile(report: &CheckReport, mode: Mode, agents: Vec<String>, enrol: &Enrol) -> Result<String, String> {
    let mut profile = Profile::from_toml("schema = 1")?;
    profile.harness.packs.extend(enrol.packs.iter().filter(|p| p.as_str() != "core").cloned());
    profile.harness.tags = enrol.tags.clone();
    profile.harness.org = enrol.org.clone();
    if let Some(hooks) = enrol.hooks {
        profile.harness.hooks = hooks;
    }
    profile.harness.mode = mode;
    profile.harness.agents = agents;
    profile.checks = report.proposals.clone();
    let body = toml::to_string(&profile).map_err(|e| e.to_string())?;
    let header = "\
# FORJEN profile: how this repository is verified. https://github.com/luisfarfan/forjen
#
# The [[check]] entries below were found by reading the repository; none has been run yet. Review
# them. A required check blocks `forjen verify`, and its pass counts only after the command has been
# seen to catch a planted failure (its canary) or to report work done (its signature).
#
# Limits come from the language packs; override one under [limits.<language>.<source|test>].
# The rules of the base branch govern: a change cannot loosen the rules it is judged by.
";
    Ok(format!("{header}\n{body}"))
}

pub struct Apply<'a> {
    pub ctx: &'a Ctx,
    pub dry_run: bool,
    pub yes: bool,
}

impl Apply<'_> {
    /// Shows the plan and, once agreed, carries it out. Returns whether anything changed.
    fn run(&self, what: &str, plan: &Plan, lock: Lock, extra: &[(String, String)], mode: Mode) -> Result<bool, String> {
        if plan.changes() == 0 && extra.is_empty() {
            println!("Nothing to change.");
            for step in plan.kept() {
                if let Action::Keep(why) = &step.action {
                    println!("  kept as it is: {} ({why})", step.path);
                }
            }
            // The lock still records what is owned (adoptions, a new version).
            if !self.dry_run && what != "uninstall" {
                materialize::apply(&self.ctx.root, plan, lock, extra, &self.ctx.journal_dir(), what)?;
            }
            return Ok(false);
        }
        println!("Plan for {}:", self.ctx.root.display());
        print_plan(plan, extra);
        if self.dry_run {
            println!("Dry run: nothing was changed.");
            return Ok(false);
        }
        if !confirm("Apply?", self.yes)? {
            println!("Nothing was changed.");
            return Ok(false);
        }
        let lock = materialize::apply(&self.ctx.root, plan, lock, extra, &self.ctx.journal_dir(), what)?;
        if let (Mode::Local, Some(common)) = (mode, self.ctx.repo.as_ref().and_then(|r| r.common_dir())) {
            let tracked = tracked(self.ctx);
            let mut paths: Vec<String> = lock.files.iter().map(|m| m.path.clone()).filter(|p| !tracked.contains(p)).collect();
            if what != "uninstall" {
                paths.push(LOCK_FILE.to_string());
            }
            paths.sort();
            paths.dedup();
            materialize::exclude_locally(&common, &paths)?;
        }
        Ok(true)
    }

    pub fn init(&self, report: &CheckReport, mode: Option<Mode>, agents: Option<Vec<String>>, enrol: Enrol) -> Result<(), String> {
        let existing = self.ctx.profile()?;
        let mode = mode.or(existing.as_ref().map(|p| p.harness.mode)).unwrap_or_default();
        if mode == Mode::Local && self.ctx.repo.is_none() {
            return Err("local mode keeps its files out of version control: it needs a git repository".into());
        }
        let mut extra = Vec::new();
        let profile = match existing {
            Some(profile) => profile,
            None => {
                let agents = agents.unwrap_or_else(|| AGENTS.iter().map(|a| a.to_string()).collect());
                let text = proposed_profile(report, mode, agents, &enrol)?;
                let profile = Profile::from_toml(&text)?;
                if mode == Mode::Local {
                    if !self.dry_run {
                        materialize::write_atomic(&self.ctx.local_profile_path(), text.as_bytes())?;
                    }
                    println!("Profile (local, outside the repository): {}", self.ctx.local_profile_path().display());
                } else {
                    extra.push((PROFILE_FILE.to_string(), text));
                }
                profile
            }
        };
        let pack = forjen_static::packs::core();
        let items = desired(self.ctx, &profile, &pack)?;
        let plan = plan(self.ctx, &items, mode)?;
        let changed = self.run("init", &plan, lock_for(&profile, &pack)?, &extra, mode)?;
        if changed {
            println!("\nInstalled. Next:");
            if !profile.checks.is_empty() {
                println!("  1. review the commands in {PROFILE_FILE}, then approve them on this machine: forjen trust");
                println!("  2. forjen verify");
            } else {
                println!("  forjen verify");
            }
            println!("To undo this: forjen rollback");
        }
        Ok(())
    }

    pub fn update(&self) -> Result<(), String> {
        let profile = self.ctx.profile()?.ok_or("FORJEN is not installed here (no profile): forjen init")?;
        let pack = forjen_static::packs::core();
        let items = desired(self.ctx, &profile, &pack)?;
        let mode = profile.harness.mode;
        let plan = plan(self.ctx, &items, mode)?;
        refuse_emptied_packs(&profile, self.ctx.lock()?.as_ref(), &plan)?;
        self.run("update", &plan, lock_for(&profile, &pack)?, &[], mode).map(|_| ())
    }

    pub fn uninstall(&self, purge: bool) -> Result<(), String> {
        let Some(lock) = self.ctx.lock()? else {
            println!("Nothing to remove: FORJEN manages no file here.");
            return Ok(());
        };
        let plan = plan(self.ctx, &[], lock.mode)?;
        let removed = self.run("uninstall", &plan, Lock::new(VERSION, lock.mode), &[], lock.mode)?;
        if removed && purge && !self.dry_run {
            let _ = std::fs::remove_file(self.ctx.local_profile_path());
            for part in ["evidence", "effective", "certified", "tools.json", "profile.sha256"] {
                let path = self.ctx.repo_state().join(part);
                let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            }
            println!("Removed the local profile and the evidence kept for this repository.");
        }
        if removed && self.ctx.root.join(PROFILE_FILE).exists() {
            println!("{PROFILE_FILE} is yours and stays: delete it if you no longer want the policy.");
        }
        Ok(())
    }
}

/// How long a command waits for another that is changing the same files.
pub const TURN_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// One change at a time to what FORJEN manages in a repository: two installs or updates started
/// together (two agents opening sessions, a hook and a person) would each plan against files the other
/// is replacing. The turn is held while the returned file lives, and the kernel frees it if the
/// process dies.
pub fn turn(ctx: &Ctx) -> Result<std::fs::File, String> {
    let dir = ctx.repo_state();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    exclusive(&dir.join("harness.lock"), "changing this repository's files")
}

/// Holds the lock file at `path` alone, waiting for another forjen at most `TURN_WAIT`.
pub fn exclusive(path: &std::path::Path, doing: &str) -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let started = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if started.elapsed() < TURN_WAIT => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(format!("another forjen has been {doing} for {}s: nothing was changed", TURN_WAIT.as_secs()));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("{}: {e}", path.display())),
        }
    }
}

/// Brings every working tree of the repository up to date, each by its own profile. One that cannot be
/// updated is said and the rest go on.
/// What `update` would do here, without doing it: the plan for the profile and the packs of this machine.
pub fn drift(ctx: &Ctx) -> Result<Plan, String> {
    let profile = ctx.profile()?.ok_or("no profile here: FORJEN is not installed")?;
    let pack = forjen_static::packs::core();
    let items = desired(ctx, &profile, &pack)?;
    plan(ctx, &items, profile.harness.mode)
}

pub fn update_worktrees(ctx: &Ctx, dry_run: bool, yes: bool) -> Result<(), String> {
    let repo = ctx.repo.as_ref().ok_or("--worktrees needs a git repository")?;
    let mut failed = Vec::new();
    for tree in repo.worktrees() {
        println!("== {}", tree.display());
        let done = Ctx::locate(&tree).and_then(|here| match here.profile()? {
            Some(_) => Apply { ctx: &here, dry_run, yes }.update(),
            None => {
                println!("No profile here: skipped.");
                Ok(())
            }
        });
        if let Err(why) = done {
            println!("  not updated: {why}");
            failed.push(tree.display().to_string());
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(format!("{} working tree(s) were not updated: {}", failed.len(), failed.join(", "))) }
}

pub fn rollback(ctx: &Ctx) -> Result<(), String> {
    match materialize::rollback(&ctx.root, &ctx.journal_dir())? {
        None => println!("Nothing to roll back: FORJEN has not changed this working tree."),
        Some(back) => {
            println!("Rolled back the last change ({}):", back.what);
            for path in &back.restored {
                println!("  restored   {path}");
            }
            for path in &back.kept {
                println!("  kept       {path}: changed since, left as it is");
            }
        }
    }
    Ok(())
}

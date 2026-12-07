//! Installing FORJEN in a repository: what each agent needs, in the format it reads, and nothing more.
//! The content is small on purpose: the files point at the binary, where the logic and the guides live.

use std::collections::BTreeSet;
use std::io::{IsTerminal, Write};

use forjen_contract::lock::{Lock, LockedPack, ManagedKind};
use forjen_contract::profile::{Mode, Profile};
use forjen_contract::report::CheckReport;
use forjen_static::packs::Pack;
use forjen_static::policy_delta::PROFILE_FILE;
use forjen_static::vcs::Rev;

use crate::context::{Ctx, LOCK_FILE, VERSION};
use crate::materialize::{self, Action, Item, Plan, Planner};

pub const GUIDES: [&str; 3] = ["start", "improve", "maintain"];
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
    let content = pack
        .files
        .get(source)
        .ok_or_else(|| format!("pack {}: {source} is missing", pack.name))?;
    Ok(Item {
        path,
        kind: ManagedKind::File,
        content: content.clone(),
        source: format!("{}/{source}", pack.name),
        key: String::new(),
    })
}

/// Everything FORJEN wants in this repository for this profile.
pub fn desired(ctx: &Ctx, profile: &Profile, pack: &Pack) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    let block = pack
        .files
        .get("agents/block.md")
        .ok_or("pack core: agents/block.md is missing")?;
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
                let existing = forjen_static::safe::read_text(
                    &ctx.root,
                    "CLAUDE.md",
                    forjen_static::safe::MAX_FILE_BYTES,
                )
                .unwrap_or_default();
                let outside: String = existing
                    .split(materialize::BLOCK_END)
                    .map(|part| part.split("<!-- forjen:begin").next().unwrap_or(""))
                    .collect();
                if !outside.contains("@AGENTS.md") {
                    items.push(Item {
                        path: "CLAUDE.md".into(),
                        kind: ManagedKind::Block,
                        content: "@AGENTS.md\n".into(),
                        source: "core/agents/claude-import".into(),
                        key: String::new(),
                    });
                }
                (
                    ".claude/skills",
                    if profile.harness.mode == Mode::Local {
                        ".claude/settings.local.json"
                    } else {
                        ".claude/settings.json"
                    },
                )
            }
            "codex" => (".agents/skills", ".codex/hooks.json"),
            other => {
                return Err(format!(
                    "unknown agent {other:?} in [harness] agents (known: {})",
                    AGENTS.join(", ")
                ));
            }
        };
        for guide in GUIDES {
            items.push(file(
                format!("{skills}/forjen-{guide}/SKILL.md"),
                pack,
                &format!("agents/skill-{guide}.md"),
            )?);
        }
        if profile.harness.hooks {
            items.push(hook(hooks, agent, "SessionStart", "session-start", 10));
            items.push(hook(hooks, agent, "Stop", "stop", 120));
        }
    }
    Ok(items)
}

fn tracked(ctx: &Ctx) -> BTreeSet<String> {
    let Some(repo) = &ctx.repo else {
        return BTreeSet::new();
    };
    repo.head()
        .and_then(|head| repo.paths(&Rev::Commit(head)).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn plan(ctx: &Ctx, items: &[Item], mode: Mode) -> Result<Plan, String> {
    let lock = ctx.lock()?;
    let tracked = tracked(ctx);
    let is_tracked = |path: &str| tracked.contains(path);
    Ok(Planner {
        root: &ctx.root,
        lock: lock.as_ref(),
        mode,
        tracked: &is_tracked,
        pending: Default::default(),
    }
    .plan(items))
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

fn confirm(question: &str, yes: bool) -> Result<bool, String> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        return Err("nothing was changed: pass --yes to apply this plan without a prompt".into());
    }
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn lock_for(mode: Mode, pack: &Pack) -> Result<Lock, String> {
    let mut lock = Lock::new(VERSION, mode);
    let manifest = pack.manifest()?;
    lock.packs.push(LockedPack {
        name: manifest.name,
        version: manifest.version,
        sha256: pack.sha256(),
        origin: pack.origin.clone(),
    });
    Ok(lock)
}

/// The profile `init` proposes: the commands discovery found, for a person to review.
pub fn proposed_profile(
    report: &CheckReport,
    mode: Mode,
    agents: Vec<String>,
) -> Result<String, String> {
    let mut profile = Profile::from_toml("schema = 1")?;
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
    fn run(
        &self,
        what: &str,
        plan: &Plan,
        lock: Lock,
        extra: &[(String, String)],
        mode: Mode,
    ) -> Result<bool, String> {
        if plan.changes() == 0 && extra.is_empty() {
            println!("Nothing to change.");
            for step in plan.kept() {
                if let Action::Keep(why) = &step.action {
                    println!("  kept as it is: {} ({why})", step.path);
                }
            }
            // The lock still records what is owned (adoptions, a new version).
            if !self.dry_run && what != "uninstall" {
                materialize::apply(
                    &self.ctx.root,
                    plan,
                    lock,
                    extra,
                    &self.ctx.journal_dir(),
                    what,
                )?;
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
        let lock = materialize::apply(
            &self.ctx.root,
            plan,
            lock,
            extra,
            &self.ctx.journal_dir(),
            what,
        )?;
        if let (Mode::Local, Some(common)) =
            (mode, self.ctx.repo.as_ref().and_then(|r| r.common_dir()))
        {
            let tracked = tracked(self.ctx);
            let mut paths: Vec<String> = lock
                .files
                .iter()
                .map(|m| m.path.clone())
                .filter(|p| !tracked.contains(p))
                .collect();
            if what != "uninstall" {
                paths.push(LOCK_FILE.to_string());
            }
            paths.sort();
            paths.dedup();
            materialize::exclude_locally(&common, &paths)?;
        }
        Ok(true)
    }

    pub fn init(
        &self,
        report: &CheckReport,
        mode: Option<Mode>,
        agents: Option<Vec<String>>,
    ) -> Result<(), String> {
        let existing = self.ctx.profile()?;
        let mode = mode
            .or(existing.as_ref().map(|p| p.harness.mode))
            .unwrap_or_default();
        if mode == Mode::Local && self.ctx.repo.is_none() {
            return Err(
                "local mode keeps its files out of version control: it needs a git repository"
                    .into(),
            );
        }
        let mut extra = Vec::new();
        let profile = match existing {
            Some(profile) => profile,
            None => {
                let agents =
                    agents.unwrap_or_else(|| AGENTS.iter().map(|a| a.to_string()).collect());
                let text = proposed_profile(report, mode, agents)?;
                let profile = Profile::from_toml(&text)?;
                if mode == Mode::Local {
                    if !self.dry_run {
                        materialize::write_atomic(&self.ctx.local_profile_path(), text.as_bytes())?;
                    }
                    println!(
                        "Profile (local, outside the repository): {}",
                        self.ctx.local_profile_path().display()
                    );
                } else {
                    extra.push((PROFILE_FILE.to_string(), text));
                }
                profile
            }
        };
        let pack = forjen_static::packs::core();
        let items = desired(self.ctx, &profile, &pack)?;
        let plan = plan(self.ctx, &items, mode)?;
        let changed = self.run("init", &plan, lock_for(mode, &pack)?, &extra, mode)?;
        if changed {
            println!("\nInstalled. Next:");
            if !profile.checks.is_empty() {
                println!(
                    "  1. review the commands in {PROFILE_FILE}, then approve them on this machine: forjen trust"
                );
                println!("  2. forjen verify");
            } else {
                println!("  forjen verify");
            }
            println!("To undo this: forjen rollback");
        }
        Ok(())
    }

    pub fn update(&self) -> Result<(), String> {
        let profile = self
            .ctx
            .profile()?
            .ok_or("FORJEN is not installed here (no profile): forjen init")?;
        let pack = forjen_static::packs::core();
        let items = desired(self.ctx, &profile, &pack)?;
        let mode = profile.harness.mode;
        let plan = plan(self.ctx, &items, mode)?;
        self.run("update", &plan, lock_for(mode, &pack)?, &[], mode)
            .map(|_| ())
    }

    pub fn uninstall(&self, purge: bool) -> Result<(), String> {
        let Some(lock) = self.ctx.lock()? else {
            println!("Nothing to remove: FORJEN manages no file here.");
            return Ok(());
        };
        let plan = plan(self.ctx, &[], lock.mode)?;
        let removed = self.run(
            "uninstall",
            &plan,
            Lock::new(VERSION, lock.mode),
            &[],
            lock.mode,
        )?;
        if removed && purge && !self.dry_run {
            let _ = std::fs::remove_file(self.ctx.local_profile_path());
            for part in ["evidence", "effective", "certified", "tools.json"] {
                let path = self.ctx.repo_state().join(part);
                let _ = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
            }
            println!("Removed the local profile and the evidence kept for this repository.");
        }
        if removed && self.ctx.root.join(PROFILE_FILE).exists() {
            println!(
                "{PROFILE_FILE} is yours and stays: delete it if you no longer want the policy."
            );
        }
        Ok(())
    }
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

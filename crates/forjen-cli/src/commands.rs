//! The commands, one function each.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use forjen_contract::exit;
use forjen_contract::pack::Remediation;
use forjen_contract::profile::{ExecClass, Profile, day_number};
use forjen_contract::report::{CheckReport, Verdict};
use forjen_contract::run::{HostView, Snapshot};
use forjen_engine::authority::{Authority, Scope};
use forjen_engine::config::Config;
use forjen_static::cache::Cache;
use forjen_static::diagnose;
use forjen_static::policy::Policy;
use forjen_static::vcs::Rev;
use forjen_static::{packs, safe};

use crate::context::{self, Ctx, VERSION};
use crate::engine::{Never, Origin, Supervised};
use crate::verify::{Alone, Options, Verifier};
use crate::{evidence, harness, render, trust};

/// The names of the packs a repository uses: its profile's, plus any asked for on the command line.
pub fn packs_in_use(ctx: &Ctx, extra: &[String]) -> Vec<String> {
    let mut names = ctx.profile().ok().flatten().map(|p| p.harness.packs).unwrap_or_default();
    names.extend(extra.iter().cloned());
    names.sort();
    names.dedup();
    names
}

/// The stacks of the core pack and of the local packs named. Core comes last: a local pack that knows
/// a project better is asked first.
pub fn stacks_for(names: &[String]) -> Result<Vec<forjen_contract::pack::StackDef>, String> {
    let mut stacks = Vec::new();
    for name in names.iter().filter(|n| n.as_str() != "core") {
        let files = local_pack(name)?;
        validate_pack(&files)?;
        for (path, text) in files.iter().filter(|(path, _)| path.starts_with("stacks/")) {
            stacks.push(toml::from_str(text).map_err(|e| format!("pack {name}: {path}: {e}"))?);
        }
    }
    stacks.extend(packs::core().stacks()?);
    Ok(stacks)
}

/// A file of the packs in use, the local ones first.
fn pack_texts(names: &[String], path: &str) -> Vec<String> {
    let mut found: Vec<String> = names.iter().filter(|n| n.as_str() != "core").filter_map(|n| local_pack(n).ok()?.remove(path)).collect();
    found.extend(packs::core().files.get(path).cloned());
    found
}

/// What a lock records about the local packs in use.
pub fn locked_packs(names: &[String]) -> Result<Vec<forjen_contract::lock::LockedPack>, String> {
    let mut out = Vec::new();
    for name in names.iter().filter(|n| n.as_str() != "core") {
        let files = local_pack(name)?;
        let manifest = validate_pack(&files)?;
        let content: String = files.iter().map(|(path, text)| format!("{path}\0{}\0", packs::sha256_hex(text.as_bytes()))).collect();
        out.push(forjen_contract::lock::LockedPack {
            name: manifest.name,
            version: manifest.version,
            sha256: packs::sha256_hex(content.as_bytes()),
            origin: "local".into(),
        });
    }
    Ok(out)
}

pub fn diagnose(ctx: &Ctx, extra_packs: &[String], fresh: bool) -> Result<CheckReport, String> {
    diagnose_at(ctx, extra_packs, fresh, &Reading::default())
}

/// What `check` reads besides the working tree: another commit, a coverage report of the code.
#[derive(Default)]
pub struct Reading<'a> {
    pub head: Option<&'a str>,
    pub coverage: Option<&'a Path>,
}

/// The commit `rev` names, to read the repository as it was there instead of as it is on disk.
fn commit_to_read(ctx: &Ctx, rev: Option<&str>) -> Result<Option<String>, String> {
    let Some(rev) = rev else {
        return Ok(None);
    };
    let repo = ctx.repo.as_ref().ok_or("--head needs a git repository")?;
    repo.resolve(rev).map(Some).ok_or_else(|| format!("{rev:?} is not a commit in this repository"))
}

/// The diagnosis of the working tree, or of a commit of the history read from git without checking it out.
fn diagnose_at(ctx: &Ctx, extra_packs: &[String], fresh: bool, reading: &Reading<'_>) -> Result<CheckReport, String> {
    let rev = reading.head;
    let coverage = reading.coverage.map(|path| crate::reports::given(&ctx.root, path)).transpose()?;
    let head = commit_to_read(ctx, rev)?;
    let at = head.clone().map_or(Rev::Worktree, Rev::Commit);
    let stacks = stacks_for(&packs_in_use(ctx, extra_packs))?;
    let mut policy = match ctx.profile()? {
        Some(profile) => Policy::new(profile, &context::today())?,
        None => Policy::default_for(&context::today()),
    };
    policy.cache = Cache::from_env(fresh);
    let paths = match &ctx.repo {
        Some(repo) => repo.paths(&at)?,
        None => safe::walk(&ctx.root, &|path| !policy.outside_dependencies(path)),
    };
    let wanted: Vec<String> = paths.iter().filter(|p| policy.language(p).is_some() && policy.measured(p)).cloned().collect();
    let read = |path: &str| match (&ctx.repo, &head) {
        (Some(repo), Some(_)) => repo.read(&at, &[path.to_string()]).ok()?.remove(path),
        _ => safe::read_text(&ctx.root, path, safe::MAX_FILE_BYTES),
    };
    let files = match (&ctx.repo, &head) {
        (Some(repo), Some(_)) => repo.read(&at, &wanted)?,
        _ => wanted.iter().filter_map(|p| read(p).map(|text| (p.clone(), text))).collect(),
    };
    let churn = ctx.repo.as_ref().map(|repo| repo.churn(300)).unwrap_or_default();
    diagnose::diagnose(&diagnose::Input {
        policy: &policy,
        paths: &paths,
        files: &files,
        read: &read,
        churn: &churn,
        root: ctx.root.to_string_lossy().into_owned(),
        git: ctx.repo.is_some(),
        head: head.clone(),
        coverage: coverage.as_ref(),
        version: VERSION,
        stacks: &stacks,
    })
}

pub fn check(ctx: &Ctx, json: bool, fresh: bool, reading: &Reading<'_>) -> Result<i32, String> {
    let report = diagnose_at(ctx, &[], fresh, reading)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", render::check(&report));
    }
    Ok(exit::PASS)
}

/// The numbers behind a finding: what the analyzer sees in each file, with nothing judged.
pub fn measure(ctx: &Ctx, files: &[String], json: bool) -> Result<i32, String> {
    let languages = forjen_static::lang::Languages::core();
    let mut sources = Vec::new();
    for file in files {
        safe::relative(file)?;
        let text = safe::read_text(&ctx.root, file, safe::MAX_FILE_BYTES)
            .ok_or_else(|| format!("{file}: not a readable text file inside {}", ctx.root.display()))?;
        if languages.for_path(file).is_none() {
            return Err(format!("{file}: not a language FORJEN analyzes"));
        }
        sources.push((file.clone(), text));
    }
    let analyses =
        forjen_static::analyze::analyze_many(&languages, &sources, &forjen_static::analyze::Limits::default(), &forjen_static::cache::Cache::off());
    if json {
        println!("{}", serde_json::to_string_pretty(&analyses).map_err(|e| e.to_string())?);
        return Ok(exit::PASS);
    }
    for (path, analysis) in &analyses {
        if let Some(error) = &analysis.error {
            println!("{path}: not analyzed: {error}");
            continue;
        }
        println!("{path}: {} code line(s)", analysis.code_lines);
        println!("  {:>5} {:>5} {:>5} {:>5} {:>5} {:>6}  name", "line", "lines", "cyclo", "cogn", "nest", "params");
        for e in &analysis.entities {
            println!("  {:>5} {:>5} {:>5} {:>5} {:>5} {:>6}  {}", e.line, e.code_lines, e.cyclomatic, e.cognitive, e.nesting, e.params, e.name);
        }
    }
    Ok(exit::PASS)
}

/// The remedy for each rule: the core's, with what the local packs in use add or replace.
pub fn remediation(ctx: &Ctx) -> Remediation {
    let mut all = Remediation::new();
    for text in pack_texts(&packs_in_use(ctx, &[]), "remediation.toml").into_iter().rev() {
        all.extend(toml::from_str::<Remediation>(&text).unwrap_or_default());
    }
    all
}

pub struct VerifyArgs {
    pub base: Option<String>,
    pub only: Vec<String>,
    pub static_only: bool,
    pub fresh: bool,
    pub head: Option<String>,
    pub profile: context::Given,
    pub coverage: crate::reports::Flags,
    pub json: bool,
}

pub fn verify(ctx: &Ctx, args: VerifyArgs) -> Result<i32, String> {
    let home = context::home();
    let opts = Options {
        base: args.base,
        only: args.only,
        static_only: args.static_only,
        fresh: args.fresh,
        head: args.head,
        profile: args.profile,
        coverage: args.coverage,
    };
    let report = if opts.static_only {
        Verifier { ctx, exec: &Never, home, opts, record: &Alone }.verify()
    } else {
        let engine = Supervised(Origin::locate(ctx)?);
        Verifier { ctx, exec: &engine, home, opts, record: &engine }.verify()
    };
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print!("{}", render::verify(&report, &remediation(ctx)));
    }
    crate::ci::publish(&report, !args.json);
    Ok(report.exit_code)
}

pub fn explain(ctx: &Ctx, rule: Option<&str>) -> Result<i32, String> {
    let all = remediation(ctx);
    match rule {
        Some(rule) => match all.get(rule) {
            Some(text) => {
                println!("{rule}\n\n{}", text.trim());
                Ok(exit::PASS)
            }
            None => Err(format!("no rule named {rule:?}. Known: {}", all.keys().cloned().collect::<Vec<_>>().join(", "))),
        },
        None => {
            for (rule, text) in &all {
                println!("{rule:<22}{}", text.trim().lines().next().unwrap_or(""));
            }
            Ok(exit::PASS)
        }
    }
}

pub fn guide(ctx: &Ctx, name: &str) -> Result<i32, String> {
    if safe::relative(name).is_err() || name.contains('/') {
        return Err(format!("{name:?} is not the name of a guide"));
    }
    match pack_texts(&packs_in_use(ctx, &[]), &format!("guides/{name}.md")).first() {
        Some(text) => {
            print!("{text}");
            Ok(exit::PASS)
        }
        None => {
            Err(format!("no guide named {name:?}. Known: {}", harness::GUIDES.iter().chain(&harness::TOPICS).copied().collect::<Vec<_>>().join(", ")))
        }
    }
}

pub struct TrustArgs {
    pub yes: bool,
    pub revoke: bool,
    pub fingerprint: Option<String>,
    /// The profile named on the command line, when one was.
    pub given: context::Given,
    pub json: bool,
}

/// Asks at the terminal. Anything but a yes is a no.
fn asked_and_agreed() -> Result<bool, String> {
    print!("Approve them? The approval ends when any of them changes. [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).map_err(|e| e.to_string())?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

fn approval_status(home: &Path, repo: &str, chosen: &context::Chosen) -> forjen_contract::evidence::Approval {
    let profile = &chosen.profile;
    let given = trust::given(home, repo, profile);
    forjen_contract::evidence::Approval {
        schema: forjen_contract::SCHEMA,
        fingerprint: trust::fingerprint(profile),
        approved: given.is_some(),
        how: given.as_ref().map(|g| g.how.clone()).unwrap_or_default(),
        approved_at: given.map(|g| g.at).unwrap_or_default(),
        commands: trust::describe(profile),
        profile: Some(chosen.used.clone()),
    }
}

/// Shows what would be approved and returns whether it already is.
fn show_commands(ctx: &Ctx, status: &forjen_contract::evidence::Approval) {
    if status.approved {
        println!("These commands are already approved on this machine:");
    } else {
        println!("`forjen verify` and `forjen mutate` will run these commands of {} on this machine, with your permissions:", ctx.root.display());
    }
    for command in &status.commands {
        println!("  {command}");
    }
    println!("Fingerprint of exactly these commands: {}", status.fingerprint);
}

type ApprovalState = forjen_contract::evidence::Approval;

fn print_state(ctx: &Ctx, status: &ApprovalState, json: bool) -> Result<(), String> {
    if json {
        println!("{}", serde_json::to_string_pretty(status).map_err(|e| e.to_string())?);
    } else if status.commands.is_empty() {
        println!("This profile declares no commands: there is nothing to approve.");
    } else {
        show_commands(ctx, status);
    }
    Ok(())
}

/// The way these commands may be approved by whoever asks. A refusal is written down before it is told.
fn open_way(home: &Path, repo: &str, args: &TrustArgs, asker: &trust::Asker, fingerprint: &str) -> Result<trust::Way, String> {
    trust::way(asker, args.yes, args.fingerprint.as_deref(), fingerprint).inspect_err(|_| {
        let asked = match (&args.fingerprint, args.yes) {
            (Some(_), _) => "pinned",
            (None, true) => "yes",
            (None, false) => "terminal",
        };
        trust::journal(home, repo, "refused", asked, asker, fingerprint);
    })
}

fn withdraw_approval(home: &Path, repo: &str, asker: &trust::Asker) -> Result<i32, String> {
    let had = trust::revoke(home, repo)?;
    trust::journal(home, repo, "revoked", "", asker, "");
    println!("{}", if had { "Approval withdrawn." } else { "There was no approval to withdraw." });
    Ok(exit::PASS)
}

pub fn trust_cmd(ctx: &Ctx, args: TrustArgs) -> Result<i32, String> {
    let home = context::home();
    let repo = ctx.repo_id();
    let asker = trust::Asker::here();
    if args.revoke {
        return withdraw_approval(&home, &repo, &asker);
    }
    let chosen = ctx.chosen(&args.given)?.ok_or("no profile here: forjen init")?;
    let status = approval_status(&home, &repo, &chosen);
    let settled = status.approved || status.commands.is_empty();
    let only_asks = args.json && !args.yes && args.fingerprint.is_none();
    if settled || only_asks {
        print_state(ctx, &status, args.json)?;
        return Ok(if settled { exit::PASS } else { exit::FAIL });
    }
    if !args.json {
        show_commands(ctx, &status);
    }
    let way = open_way(&home, &repo, &args, &asker, &status.fingerprint)?;
    if way == trust::Way::Ask && !asked_and_agreed()? {
        println!("Not approved.");
        return Ok(exit::FAIL);
    }
    trust::grant(&home, &repo, &chosen.profile, way.name())?;
    trust::journal(&home, &repo, "approved", way.name(), &asker, &status.fingerprint);
    if args.json {
        print_state(ctx, &approval_status(&home, &repo, &chosen), true)?;
    } else {
        println!("Approved.");
    }
    Ok(exit::PASS)
}

pub fn certified(ctx: &Ctx, rev: Option<&str>, json: bool) -> Result<i32, String> {
    let repo = ctx.repo.as_ref().ok_or("not a git repository")?;
    let rev = rev.unwrap_or("HEAD");
    let commit = repo.resolve(rev).ok_or_else(|| format!("unknown revision {rev:?}"))?;
    let tree = repo.tree_of(&commit).ok_or("cannot read the tree of that commit")?;
    match evidence::Store::new(&ctx.repo_state()).certification(&tree) {
        Some(found) => {
            if json {
                println!("{}", serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "certified: tree {tree} on {} (as commit {}, against base {}) by forjen {}",
                    found.certified_at, found.commit, found.base, found.forjen
                );
            }
            Ok(exit::PASS)
        }
        None => {
            if json {
                println!("null");
            } else {
                println!("not certified: no full passing `forjen verify` is recorded for tree {tree}");
            }
            Ok(exit::FAIL)
        }
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// What `doctor` has looked at, and how many of those need attention.
struct Doctor<'a> {
    ctx: &'a Ctx,
    problems: u32,
}

impl Doctor<'_> {
    fn say(&mut self, ok: bool, what: impl Into<String>) {
        if !ok {
            self.problems += 1;
        }
        println!("  {} {}", if ok { "ok" } else { "!!" }, what.into());
    }

    fn repository(&mut self) {
        let Some(repo) = &self.ctx.repo else {
            self.say(true, format!("{} is not a git repository: `check` works, `verify` needs history", self.ctx.root.display()));
            return;
        };
        self.say(!repo.is_shallow(), "full history (not a shallow clone)");
        let profile = self.ctx.profile();
        let declared = profile.as_ref().ok().and_then(|p| p.as_ref()).map_or(String::new(), |p| p.project.integration_branch.clone());
        match repo.integration_ref(&declared) {
            Some(found) => self.say(true, format!("integration branch: {found}")),
            None => self.say(repo.head().is_none(), "no integration branch found (set [project] integration_branch, or pass --base)"),
        }
        match profile {
            Err(why) => self.say(false, format!("profile: {why}")),
            Ok(None) => self.say(true, "no profile yet: `forjen init`"),
            Ok(Some(profile)) => {
                self.profile(&profile);
                self.harness(&profile);
            }
        }
    }

    fn profile(&mut self, profile: &Profile) {
        self.say(true, format!("profile: {} check(s), mode {:?}", profile.checks.len(), profile.harness.mode).to_lowercase());
        let needs = !trust::describe(profile).is_empty();
        let approved = !needs || trust::is_trusted(&context::home(), &self.ctx.repo_id(), profile);
        self.say(approved, "commands approved on this machine (`forjen trust`)");
        for check in &profile.checks {
            let program = check.run.split_whitespace().find(|word| !word.contains('=')).unwrap_or("");
            self.say(program.is_empty() || on_path(program) || program.contains('/'), format!("{}: `{program}` on PATH", check.id));
        }
        self.expiries(profile);
    }

    /// What the profile allows for a time: an entry past its date allows nothing and is to be removed or
    /// decided again, and one about to end is said before it starts to block.
    fn expiries(&mut self, profile: &Profile) {
        let today = context::today();
        let exceptions = profile.exceptions.iter().map(|e| (format!("exception for {} on {}", e.rule, e.path), e.added.as_str(), e.expires.as_str()));
        let quarantines =
            profile.checks.iter().filter_map(|c| c.quarantine.as_ref().map(|q| (format!("quarantine of check {}", c.id), "", q.expires.as_str())));
        for (what, added, expires) in exceptions.chain(quarantines) {
            let left = day_number(expires).zip(day_number(&today)).map(|(end, now)| end - now);
            match left {
                Some(days) if days < 0 => self.say(false, format!("{what} expired on {expires}: it allows nothing now")),
                _ if added > today.as_str() => self.say(false, format!("{what} is dated {added}, after today: it does not apply yet")),
                Some(days) if days <= EXPIRES_SOON_DAYS => self.say(true, format!("{what} expires in {days} day(s), on {expires}")),
                _ => {}
            }
        }
    }

    fn harness(&mut self, profile: &Profile) {
        let lock = match self.ctx.lock() {
            Ok(Some(lock)) => lock,
            Ok(None) => return self.say(true, "harness not installed here: `forjen init`"),
            Err(why) => return self.say(false, why),
        };
        let current = lock.forjen == VERSION;
        self.say(current, format!("harness files written by forjen {}{}", lock.forjen, if current { "" } else { ": `forjen update`" }));
        let core = packs::core().sha256();
        self.say(lock.packs.iter().all(|p| p.name != "core" || p.sha256 == core), "installed pack matches this binary");
        let local = locked_packs(&profile.harness.packs).unwrap_or_default();
        for pack in lock.packs.iter().filter(|p| p.name != "core") {
            let same = local.iter().any(|now| now.name == pack.name && now.sha256 == pack.sha256);
            self.say(same, format!("local pack {} is the one recorded in the lock", pack.name));
        }
    }

    fn machine(&mut self) {
        let home = context::home();
        self.say(std::fs::create_dir_all(&home).is_ok(), format!("state directory {}", home.display()));
        let queue = match context::queue() {
            Err(why) => return self.say(false, why),
            Ok(queue) => queue,
        };
        self.queue_owner(&queue);
        self.queue_settings(&queue);
        let config = match forjen_engine::config::Config::load(&queue.dir) {
            Err(why) => return self.say(false, why),
            Ok(config) => config,
        };
        let picture = match forjen_engine::control::snapshot(&queue, &config, 0) {
            Err(why) => return self.say(false, format!("engine state: {why}")),
            Ok(picture) => picture,
        };
        self.queue_neighbours(&queue, &picture);
        self.machine_measures(&picture.host);
        self.engine_holds(&config, &picture);
    }

    /// Which queue this machine uses and whose it is.
    fn queue_owner(&mut self, queue: &Authority) {
        let whose = match queue.scope {
            Scope::Machine => format!("of every user of this machine ({})", forjen_engine::authority::SYSTEM_FILE),
            Scope::User => "of this user".to_string(),
            Scope::Isolated => {
                format!("apart ({}): it does not see this machine's other runs", forjen_engine::authority::ISOLATED_ENV)
            }
        };
        self.say(true, format!("queue {}, {whose}", queue.dir.display()));
    }

    /// Where the queue's settings are read from, and a settings file inside it that is ignored.
    fn queue_settings(&mut self, queue: &Authority) {
        let settings = forjen_engine::config::settings_file(&queue.dir);
        let inside = queue.dir.join("config.toml");
        if settings != inside && std::fs::symlink_metadata(&inside).is_ok() {
            // Whoever may use the queue can write there: what it says is nobody's instruction.
            self.say(false, format!("{} is not read: the settings of a queue its users share are {}", inside.display(), settings.display()));
        }
    }

    /// Its maintenance, and the queues of other users that this one cannot see or count.
    fn queue_neighbours(&mut self, queue: &Authority, picture: &Snapshot) {
        let (fine, maintenance) = crate::schedule::standing(&queue.dir);
        self.say(fine, maintenance);
        if queue.scope == Scope::User && forjen_engine::procs::others_hidden() {
            // A queue of another user is found by its supervisor's process: here it cannot be seen.
            let how = format!("declare one queue in {} for every user", forjen_engine::authority::SYSTEM_FILE);
            self.say(
                false,
                format!("this machine hides the processes of other users (hidepid): a queue of another user would not be counted; {how}"),
            );
        }
        for other in &picture.queue.foreign {
            // Two queues on one machine admit without counting each other. Runs wait for one another, and
            // the cure is one queue for the machine.
            let how = format!("declare one in {} for every user", forjen_engine::authority::SYSTEM_FILE);
            self.say(false, format!("another FORJEN queue runs work on this machine (supervisor {}, {}): {how}", other.pid, other.user));
        }
    }

    /// What is measured about the machine: cores and memory, and what cannot be measured here.
    fn machine_measures(&mut self, host: &HostView) {
        let known = |value: Option<u64>| value.map_or("unknown".to_string(), |mb| format!("{mb} MiB"));
        let limits = if host.limited_by.is_empty() { String::new() } else { format!(" (limited by {})", host.limited_by) };
        self.say(true, format!("machine: {} cores, memory {} of {} available{limits}", host.cores, known(host.available_mb), known(host.total_mb)));
        // Without these two the engine cannot decide and refuses heavy work instead of guessing.
        self.say(host.total_mb.is_some() && host.available_mb.is_some(), "memory can be measured here: heavy work can be admitted");
        if !host.unknown.is_empty() {
            self.say(true, format!("not measurable on this platform: {}", host.unknown.join(", ")));
        }
    }

    /// What the engine holds: its slots, the engines it shares the machine with and the runs it has open.
    fn engine_holds(&mut self, config: &Config, picture: &Snapshot) {
        let admission = if config.enabled {
            format!("{} background slot(s), role {}", picture.capacity.slots_total, picture.role)
        } else {
            "off (config.toml): runs are recorded and never wait".to_string()
        };
        self.say(true, format!("engine: {admission}"));
        if config.peer_slots.is_some() || !config.peers.is_empty() {
            self.say(true, "another engine shares this machine: its locks and reservations are honoured before admitting");
        }
        self.say(true, format!("{} run(s) open now (`forjen engine status`)", picture.active.len()));
        let unsupervised = picture.active.iter().filter(|run| run.supervised == Some(false)).count();
        self.say(unsupervised == 0, format!("{unsupervised} open run(s) without a live supervisor (`forjen engine reconcile`)"));
    }
}

/// An exception or a quarantine this close to its end is said by `doctor`.
const EXPIRES_SOON_DAYS: i64 = 14;

pub fn doctor(ctx: &Ctx) -> Result<i32, String> {
    let mut doctor = Doctor { ctx, problems: 0 };
    println!("forjen {VERSION} ({} {})", std::env::consts::OS, std::env::consts::ARCH);
    doctor.say(on_path("git"), "git on PATH");
    doctor.repository();
    doctor.machine();
    Ok(if doctor.problems == 0 { exit::PASS } else { exit::FAIL })
}

/// What an agent's hook does. A hook never breaks the agent: whatever goes wrong, it stays silent.
pub fn hook(agent: &str, event: &str) -> i32 {
    let mut input = String::new();
    let _ = std::io::stdin().take(1024 * 1024).read_to_string(&mut input);
    let payload: serde_json::Value = serde_json::from_str(&input).unwrap_or_default();
    let dir = payload.get("cwd").and_then(|v| v.as_str()).map(PathBuf::from).or_else(|| std::env::current_dir().ok());
    let Some(ctx) = dir.and_then(|dir| Ctx::locate(&dir).ok()) else {
        return exit::PASS;
    };
    if !harness::AGENTS.contains(&agent) || !matches!(ctx.profile(), Ok(Some(_))) {
        return exit::PASS;
    }
    match event {
        "session-start" => {
            println!(
                "This repository is verified by FORJEN {VERSION}. Run `forjen verify` before reporting a change as done (exit 0 = done, 1 = the change made something worse, 126 = could not be judged). Guides: `forjen guide start|improve|maintain`."
            );
            if let Ok(Some(lock)) = ctx.lock()
                && lock.forjen != VERSION
            {
                println!("The FORJEN files here were written by version {}: `forjen update` brings them up to date.", lock.forjen);
            }
        }
        "stop" => {
            // Once the agent is already continuing because of this hook, let it finish.
            if payload.get("stop_hook_active").and_then(|v| v.as_bool()).unwrap_or(false) {
                return exit::PASS;
            }
            let opts = Options { static_only: true, ..Options::default() };
            let report = Verifier { ctx: &ctx, exec: &Never, home: context::home(), opts, record: &Alone }.verify();
            let blocking: Vec<_> = report.quality.findings.iter().filter(|f| f.blocks()).collect();
            if report.verdict == Verdict::Fail && !blocking.is_empty() {
                let mut reason = format!(
                    "FORJEN: this change introduced {} finding(s). Fix what they name before finishing (do not silence them):\n",
                    blocking.len()
                );
                for finding in blocking.iter().take(20) {
                    reason.push_str(&format!("- {}\n", render::finding_line(finding)));
                }
                let all = remediation(&ctx);
                let rules: std::collections::BTreeSet<&str> = blocking.iter().map(|f| f.rule.as_str()).collect();
                for rule in rules.into_iter().filter(|r| all.contains_key(*r)).take(4) {
                    reason.push_str(&format!("\n{rule}:\n{}\n", all[rule].trim()));
                }
                reason.push_str("\nThen run `forjen verify`.");
                println!("{}", serde_json::json!({"decision": "block", "reason": reason}));
            }
        }
        _ => {}
    }
    exit::PASS
}

pub fn schema(name: Option<&str>) -> Result<i32, String> {
    let all = forjen_contract::schemas();
    match name {
        None => {
            for (name, _) in &all {
                println!("{name}");
            }
            Ok(exit::PASS)
        }
        Some(name) => match all.iter().find(|(known, _)| *known == name) {
            Some((_, text)) => {
                print!("{text}");
                Ok(exit::PASS)
            }
            None => Err(format!("no schema named {name:?}. Known: {}", all.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", "))),
        },
    }
}

// --- packs ----------------------------------------------------------------------------------------------------

fn packs_dir() -> PathBuf {
    context::home().join("packs")
}

fn local_pack(name: &str) -> Result<BTreeMap<String, String>, String> {
    let name = safe::relative(name).map_err(|_| format!("{name:?} is not a pack name"))?;
    let dir = packs_dir().join(name);
    let files = safe::walk(&dir, &|_| false);
    if files.is_empty() {
        return Err(format!("no pack named {name:?} on this machine"));
    }
    Ok(files.into_iter().filter_map(|path| safe::read_text(&dir, &path, safe::MAX_FILE_BYTES).map(|text| (path, text))).collect())
}

pub fn pack_list() -> Result<i32, String> {
    let core = packs::core();
    let manifest = core.manifest()?;
    println!("{:<16}{:<10}{:<10}{}", manifest.name, manifest.version, "embedded", manifest.description);
    for entry in std::fs::read_dir(packs_dir()).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(files) = local_pack(&name) else {
            continue;
        };
        let manifest: Option<forjen_contract::pack::PackManifest> = files.get("pack.toml").and_then(|text| toml::from_str(text).ok());
        match manifest {
            Some(m) => println!("{:<16}{:<10}{:<10}{}", m.name, m.version, "local", m.description),
            None => println!("{name:<16}{:<10}{:<10}invalid: no readable pack.toml", "?", "local"),
        }
    }
    Ok(exit::PASS)
}

pub fn pack_show(name: &str) -> Result<i32, String> {
    let (files, origin) = if name == "core" {
        (packs::core().files, "embedded in this binary".to_string())
    } else {
        (local_pack(name)?, packs_dir().join(name).display().to_string())
    };
    println!("{name} ({origin})");
    if let Some(manifest) = files.get("pack.toml") {
        println!("\n{}", manifest.trim());
    }
    println!("\nFiles:");
    for (path, text) in &files {
        println!("  {path} ({} bytes, sha256 {})", text.len(), &packs::sha256_hex(text.as_bytes())[..12]);
    }
    Ok(exit::PASS)
}

/// File names a pack may hold. Packs are data: nothing in one is ever executed.
fn pack_file_allowed(path: &str) -> bool {
    path == "pack.toml"
        || path == "remediation.toml"
        || (path.starts_with("stacks/") && path.ends_with(".toml"))
        || (path.starts_with("guides/") && path.ends_with(".md"))
        || agent_file(path).is_some()
}

/// What a pack gives the agents of a repository that uses it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AgentFile {
    /// `skills/<name>/SKILL.md`: listed in every session, read when it applies.
    Skill,
    /// `rules/<name>.md`: read in every session, or when one of the paths it names is touched.
    Rule,
}

/// The skill or the rule a path of a pack is, with its name. Names are plain (`a-z`, digits, `-`,
/// `_`), and `forjen-` is kept for what the tool itself installs.
fn agent_file(path: &str) -> Option<(AgentFile, &str)> {
    let (kind, name) = match path.split('/').collect::<Vec<_>>()[..] {
        ["skills", name, "SKILL.md"] => (AgentFile::Skill, name),
        ["rules", file] => (AgentFile::Rule, file.strip_suffix(".md")?),
        _ => return None,
    };
    let plain = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    (plain && !name.starts_with("forjen-")).then_some((kind, name))
}

/// One skill or rule of a local pack in use: `(pack, kind, name, text)`.
pub type FromPack = (String, AgentFile, String, String);

/// The skills and rules of the local packs named, to be written where each agent reads them.
pub fn agent_files(names: &[String]) -> Result<Vec<FromPack>, String> {
    let mut out: Vec<FromPack> = Vec::new();
    for pack in names.iter().filter(|n| n.as_str() != "core") {
        let files = local_pack(pack)?;
        validate_pack(&files)?;
        for (path, text) in &files {
            let Some((kind, name)) = agent_file(path) else { continue };
            if let Some((other, ..)) = out.iter().find(|(_, k, n, _)| *k == kind && n == name) {
                return Err(format!("packs {other} and {pack} both hold {path}: one name, one owner"));
            }
            out.push((pack.clone(), kind, name.to_string(), text.clone()));
        }
    }
    Ok(out)
}

fn validate_pack(files: &BTreeMap<String, String>) -> Result<forjen_contract::pack::PackManifest, String> {
    let manifest: forjen_contract::pack::PackManifest =
        toml::from_str(files.get("pack.toml").ok_or("the pack has no pack.toml")?).map_err(|e| format!("pack.toml: {e}"))?;
    if manifest.name == "core" || safe::relative(&manifest.name).is_err() || manifest.name.contains('/') {
        return Err(format!("{:?} cannot be the name of a local pack", manifest.name));
    }
    for (path, text) in files {
        if !pack_file_allowed(path) {
            return Err(format!(
                "{path}: a local pack holds pack.toml, remediation.toml, stacks/*.toml, guides/*.md, skills/<name>/SKILL.md and rules/<name>.md"
            ));
        }
        // What an agent will read as instructions has nothing a reviewer cannot see, and a skill says
        // what it is for: its description is all an agent knows of it until it opens it.
        if let Some((kind, _)) = agent_file(path) {
            if let Some(hidden) = forjen_static::instructions::scan(path, text).first() {
                return Err(hidden.clone());
            }
            if kind == AgentFile::Skill && !forjen_static::instructions::describes_itself(text) {
                return Err(format!("{path}: a skill starts with a front matter that gives its `name` and its `description`"));
            }
        }
        if path.starts_with("stacks/") {
            toml::from_str::<forjen_contract::pack::StackDef>(text).map_err(|e| format!("{path}: {e}"))?;
        }
        if path == "remediation.toml" {
            toml::from_str::<Remediation>(text).map_err(|e| format!("{path}: {e}"))?;
        }
    }
    Ok(manifest)
}

fn install_pack(files: &BTreeMap<String, String>) -> Result<String, String> {
    let manifest = validate_pack(files)?;
    let dir = packs_dir().join(&manifest.name);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for (path, text) in files {
        crate::materialize::write_atomic(&dir.join(path), text.as_bytes())?;
    }
    Ok(manifest.name)
}

/// Copies a pack from a directory into this machine's packs, after checking that it is only data.
pub fn pack_add(dir: &Path) -> Result<i32, String> {
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    let files: BTreeMap<String, String> = safe::walk(&dir, &|_| false)
        .into_iter()
        .filter_map(|path| safe::read_text(&dir, &path, safe::MAX_FILE_BYTES).map(|text| (path, text)))
        .collect();
    let name = install_pack(&files)?;
    println!("Added pack {name} ({} file(s)). List it under [harness] packs in a profile to use it.", files.len());
    Ok(exit::PASS)
}

/// Saves the commands this repository has declared as a local pack, so that the next project of the
/// same kind starts from them. Only the commands and their proofs are saved: no limits, no exceptions,
/// no paths, no environment.
pub fn pack_save(ctx: &Ctx, name: &str) -> Result<i32, String> {
    let profile: Profile = ctx.profile()?.ok_or("no profile here: there is nothing to save")?;
    let report = diagnose(ctx, &[], false)?;
    let markers: Vec<String> = report.stacks.iter().flat_map(|s| s.evidence.iter()).filter(|p| !p.contains('/')).cloned().collect();
    if markers.is_empty() || profile.checks.is_empty() {
        return Err("nothing to save: the pack needs at least one declared check and one recognizable file at the root (a manifest)".into());
    }
    let mut stack = format!("name = {name:?}\nmarkers = {markers:?}\n");
    for check in profile.checks.iter().filter(|c| c.cwd.is_empty()) {
        let kind = serde_json::to_value(check.kind).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let class = if check.class == ExecClass::Heavy { "heavy" } else { "light" };
        stack.push_str(&format!("\n[[command]]\nid = {:?}\nkind = {kind:?}\nrun = {:?}\nclass = {class:?}\n", check.id, check.run));
        if check.signature.is_some() || check.canary.is_some() {
            stack.push_str(&format!("\n[[tool]]\nname = {:?}\nmatch = {:?}\n", check.id, format!("^{}$", regex::escape(&check.run))));
            if let Some(signature) = &check.signature {
                stack.push_str(&format!("signature = {:?}\n", signature.pattern));
            }
            if let Some(canary) = &check.canary {
                let (dir, file) = canary.path.rsplit_once('/').unwrap_or((".", &canary.path));
                stack.push_str(&format!(
                    "\n[tool.canary]\nfile = {file:?}\ndirs = [{dir:?}]\ncontent = {:?}\nexpect = {:?}\n",
                    canary.content, canary.expect
                ));
            }
        }
    }
    let manifest = format!(
        "name = {name:?}\nversion = \"0.1.0\"\ndescription = \"Commands saved from a project on this machine\"\nlicense = \"LicenseRef-private\"\n\n[[provenance]]\nwhat = \"Declared commands and their proofs\"\nsource = \"forjen pack save, {}\"\n",
        context::today()
    );
    let files = BTreeMap::from([("pack.toml".to_string(), manifest), (format!("stacks/{name}.toml"), stack)]);
    let name = install_pack(&files)?;
    println!("Saved pack {name} in {}. It stays on this machine.", packs_dir().join(&name).display());
    Ok(exit::PASS)
}

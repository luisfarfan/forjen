//! The verdict on a change: the quality judgement of the static core, plus the project's own commands,
//! each run at most once per content and believed only once it has been seen to check something.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use forjen_contract::SCHEMA;
use forjen_contract::evidence::{Certification, CheckResult, CheckStatus, Effectiveness, Scope};
use forjen_contract::exec::{ExecSpec, ExecStatus, Executor};
use forjen_contract::finding::{Allowed, Finding, State};
use forjen_contract::profile::{CheckDecl, CheckKind, ExecClass, FindingsBase, FindingsSource, Profile};
use forjen_contract::report::{Quality, Tool, Verdict, VerifyReport};
use forjen_static::cache::Cache;
use forjen_static::diff::Tree;
use forjen_static::packs::sha256_hex;
use forjen_static::policy::{Policy, globs};
use forjen_static::policy_delta::{self, PROFILE_FILE};
use forjen_static::vcs::{Base, Repo, Rev};
use forjen_static::{discover, instructions, quality, ratchet, safe, settings, toolfindings};
use regex::Regex;

use crate::context::{self, Ctx, VERSION};
use crate::evidence::Store;
use crate::trust;

/// The empty tree of git: the base of a repository without history.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const OUTPUT_KEPT: usize = 6000;
const REPORT_PLACEHOLDER: &str = "{report}";

#[derive(Default)]
pub struct Options {
    pub base: Option<String>,
    /// Run only these checks. The result is partial and certifies nothing.
    pub only: Vec<String>,
    /// Judge quality and policy only; run nothing of the project.
    pub static_only: bool,
    /// Do not reuse earlier passes.
    pub fresh: bool,
    /// Judge this commit instead of what is checked out. Only what can be read from history is judged.
    pub head: Option<String>,
    /// Use this profile where the repository has none, instead of the one local mode keeps.
    pub profile: crate::context::Given,
    /// The coverage reports, when the command line names them.
    pub coverage: crate::reports::Flags,
}

struct Sides {
    head: Rev,
    base_rev: Option<Rev>,
    head_profile: Option<Profile>,
    base_profile: Option<Profile>,
}

/// What the verifier tells whoever keeps the machine's record of runs.
pub trait Coordinator {
    /// A check was not run because an earlier pass already proves the same thing.
    fn reused(&self, _check: &CheckDecl, _earlier: &CheckResult) {}
}

/// Nobody to tell: a verification that runs no command.
pub struct Alone;

impl Coordinator for Alone {}

pub struct Verifier<'a> {
    pub ctx: &'a Ctx,
    pub exec: &'a dyn Executor,
    pub home: PathBuf,
    pub opts: Options,
    pub record: &'a dyn Coordinator,
}

fn empty_report() -> VerifyReport {
    VerifyReport {
        schema: SCHEMA,
        tool: Tool { name: "forjen".into(), version: VERSION.into() },
        verdict: Verdict::Unable,
        exit_code: Verdict::Unable.exit_code(),
        scope: Scope::Selected,
        head: String::new(),
        base: String::new(),
        quality: Quality::default(),
        checks: Vec::new(),
        absent: Vec::new(),
        policy: Vec::new(),
        reasons: Vec::new(),
        certification: None,
    }
}

fn tail(text: &str) -> String {
    let start = text.len().saturating_sub(OUTPUT_KEPT);
    let start = (start..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
    text[start..].trim_end().to_string()
}

fn parse_profile(text: Option<&String>, what: &str) -> Result<Option<Profile>, String> {
    text.map(|t| Profile::from_toml(t).map_err(|e| format!("{PROFILE_FILE} ({what}): {e}"))).transpose()
}

/// Why a pass proves nothing, and what the run with the planted failure printed when it is that one that says so.
struct Unproven {
    why: String,
    planted: Option<String>,
}

impl<T: Into<String>> From<T> for Unproven {
    fn from(why: T) -> Self {
        Unproven { why: why.into(), planted: None }
    }
}

/// A directory that is removed when dropped.
pub struct Scratch(pub PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A disposable copy of the working tree without its git directory, made with copy-on-write where the
/// file system has it. What runs there cannot change the repository.
pub fn disposable_copy(root: &Path, home: &Path) -> Result<Scratch, String> {
    let parent = home.join("tmp");
    std::fs::create_dir_all(&parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let dest = parent.join(format!("copy-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let scratch = Scratch(dest);
    let entries = std::fs::read_dir(root).map_err(|e| format!("{}: {e}", root.display()))?;
    for entry in entries.flatten() {
        if entry.file_name() == ".git" {
            continue;
        }
        let mut cmd = std::process::Command::new("cp");
        if cfg!(target_os = "macos") {
            cmd.args(["-c", "-R"]);
        } else {
            cmd.args(["--reflink=auto", "-R"]);
        }
        let status = cmd.arg(entry.path()).arg(&scratch.0).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
        if !status.is_ok_and(|s| s.success()) {
            return Err(format!("could not copy {} to a disposable directory", entry.path().display()));
        }
    }
    Ok(scratch)
}

/// Both sides of a change, as text.
struct Trees {
    head_paths: Vec<String>,
    head_ids: BTreeMap<String, String>,
    head_tree: Tree,
    base_tree: Tree,
}

/// What the code of one side has under the name `function` in the file `path`: `None` when it cannot
/// be told, `Some(None)` when the side has no such function, its body otherwise.
fn function_on_side(repo: &Repo, policy: &Policy, tree: &Tree, rev: Option<&Rev>, path: &str, function: &str) -> Option<Option<String>> {
    let Some(text) = text_on_side(repo, tree, rev, path)? else {
        return Some(None);
    };
    forjen_static::mutate::Source::parse(policy.languages.for_path(path)?, path, &text).ok().map(|source| source.body(function))
}

/// The text of `path` on one side: `Some(None)` when that side has no such file, `None` when it
/// cannot be read.
fn text_on_side(repo: &Repo, tree: &Tree, rev: Option<&Rev>, path: &str) -> Option<Option<String>> {
    if let Some(text) = tree.get(path) {
        return Some(Some(text.clone()));
    }
    // A file a side does not have has none of its functions; one that cannot be read says nothing.
    Some(repo.read(rev?, &[path.to_string()]).ok()?.remove(path))
}

/// Both sides of the change, as text. Unchanged files are read once.
fn read_trees(repo: &Repo, policy: &Policy, head: &Rev, base_rev: Option<&Rev>) -> Result<Trees, String> {
    let head_paths = repo.paths(head)?;
    let base_paths = match base_rev {
        Some(rev) => repo.paths(rev)?,
        None => Vec::new(),
    };
    let in_base: BTreeSet<&str> = base_paths.iter().map(String::as_str).collect();
    let head_ids = repo.content_ids(head)?;
    let base_ids = match base_rev {
        Some(rev) => repo.content_ids(rev)?,
        None => BTreeMap::new(),
    };
    let head_wanted: Vec<String> = head_paths
        .iter()
        .filter(|p| policy.language(p).is_some() && (policy.outside_dependencies(p) || !in_base.contains(p.as_str())))
        .cloned()
        .collect();
    let head_tree = repo.read(head, &head_wanted)?;
    let base_wanted: Vec<&String> = base_paths.iter().filter(|p| policy.language(p).is_some() && policy.outside_dependencies(p)).collect();
    let same = |p: &String| head_tree.contains_key(p) && head_ids.get(p) == base_ids.get(p);
    let differing: Vec<String> = base_wanted.iter().filter(|p| !same(p)).map(|p| (*p).clone()).collect();
    let mut base_tree = match base_rev {
        Some(rev) => repo.read(rev, &differing)?,
        None => Tree::new(),
    };
    for path in base_wanted.into_iter().filter(|p| same(p)) {
        base_tree.insert(path.clone(), head_tree[path].clone());
    }
    Ok(Trees { head_paths, head_ids, head_tree, base_tree })
}

/// What every session of an agent carries here, by file, at a revision.
fn carried(repo: &Repo, rev: &Rev, paths: &[String]) -> Result<Vec<(String, u64)>, String> {
    let known = repo.read(rev, &instructions::files(paths))?;
    // What an instruction file imports may be any file of the repository.
    let read = |path: &str| known.get(path).cloned().or_else(|| repo.read(rev, &[path.to_string()]).ok()?.remove(path));
    Ok(instructions::session_load(paths, &read))
}

/// Every pointer of the instruction files of a revision to a file that is not in it: `(file, what it names)` → line.
fn pointers_to_nothing(repo: &Repo, rev: &Rev, paths: &[String]) -> Result<BTreeMap<(String, String), u32>, String> {
    let known: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
    let mut out = BTreeMap::new();
    for (path, text) in repo.read(rev, &instructions::files(paths))? {
        for (line, raw) in instructions::dead(&path, &text, &|wanted| known.contains(wanted)) {
            out.entry((path.clone(), raw)).or_insert(line);
        }
    }
    Ok(out)
}

/// `dead-pointer`: after the change, an instruction file sends its reader to a file that is not in the
/// repository, and before it did not: the pointer is new, or the change removed or renamed its target.
/// A file the change moved is judged against the file it was: its pointers move with it.
fn dead_pointers(repo: &Repo, policy: &Policy, rev: &Rev, head: &Rev, head_paths: &[String]) -> Result<Vec<Finding>, String> {
    if !policy.rule("dead-pointer").enabled {
        return Ok(Vec::new());
    }
    let now = pointers_to_nothing(repo, head, head_paths)?;
    if now.is_empty() {
        return Ok(Vec::new());
    }
    let was = pointers_to_nothing(repo, rev, &repo.paths(rev)?)?;
    let mut new: Vec<_> = now.into_iter().filter(|(pointer, _)| !was.contains_key(pointer)).collect();
    // Git is asked about moves only when a pointer looks new.
    let moved = match rev {
        Rev::Commit(base) if !new.is_empty() => repo.renames(base, head)?,
        _ => BTreeMap::new(),
    };
    new.retain(|((path, raw), _)| !moved.get(path).is_some_and(|source| was.contains_key(&(source.clone(), raw.clone()))));
    Ok(new
        .into_iter()
        .map(|((path, raw), line)| {
            let mut finding = Finding::new("dead-pointer", &path, line, &raw, State::New);
            finding.detail = format!("points to {raw}, which is not in the repository");
            ratchet::allow(policy, finding)
        })
        .collect())
}

/// `session-load`: once the instructions every session carries are over the size the profile allows,
/// a change may not make them larger. Judged only when the profile gives the rule a maximum.
fn session_load(repo: &Repo, policy: &Policy, rev: &Rev, head: &Rev, head_paths: &[String]) -> Result<Option<Finding>, String> {
    let rule = policy.rule("session-load");
    let Some(max) = rule.max.filter(|_| rule.enabled) else {
        return Ok(None);
    };
    let now = carried(repo, head, head_paths)?;
    let total: u64 = now.iter().map(|(_, bytes)| bytes).sum();
    if total <= max {
        return Ok(None);
    }
    let was: BTreeMap<String, u64> = carried(repo, rev, &repo.paths(rev)?)?.into_iter().collect();
    let before: u64 = was.values().sum();
    if total <= before {
        return Ok(None);
    }
    // The file that grew the most is where to look.
    let growth = |(path, bytes): &(String, u64)| bytes.saturating_sub(was.get(path).copied().unwrap_or(0));
    let Some((path, _)) = now.iter().max_by_key(|file| growth(file)) else {
        return Ok(None);
    };
    let mut finding = Finding::new("session-load", path, 1, "", if before > max { State::Grew } else { State::NowExceeds });
    (finding.value, finding.limit, finding.before) = (Some(total as f64), Some(max as f64), Some(before as f64));
    finding.detail = format!("every session carries {total} bytes of instructions ({before} before this change); the profile allows {max}");
    Ok(Some(ratchet::allow(policy, finding)))
}

struct Run<'a> {
    v: &'a Verifier<'a>,
    repo: &'a Repo,
    store: Store,
    head_ids: BTreeMap<String, String>,
    lockfiles: BTreeSet<String>,
    stacks: Vec<forjen_contract::pack::StackDef>,
    today: String,
}

impl Run<'_> {
    fn cwd(&self, root: &Path, cwd: &str) -> Result<PathBuf, String> {
        if cwd.is_empty() { Ok(root.to_path_buf()) } else { safe::resolve(root, cwd) }
    }

    fn spec(&self, check: &CheckDecl, root: &Path, key: &str) -> Result<ExecSpec, String> {
        let default = if check.class == ExecClass::Heavy { 1800 } else { 600 };
        Ok(ExecSpec {
            label: check.id.clone(),
            run: check.run.clone(),
            cwd: self.cwd(root, &check.cwd)?,
            timeout: Duration::from_secs(check.timeout_secs.unwrap_or(default)),
            class: check.class,
            env: Vec::new(),
            repo: self.v.ctx.repo_id(),
            key: key.to_string(),
            passthrough: false,
            resources: check.resources.clone(),
            check: check.id.clone(),
            test: check.kind == CheckKind::Test,
        })
    }

    /// The version of the tool a command runs, asked the way the project launches it.
    fn tool_version(&self, check: &CheckDecl) -> String {
        let Some((tool, at)) = discover::tool_match(&self.stacks, &check.run) else {
            return String::new();
        };
        let prefix = &check.run[..at];
        if tool.version.is_empty() || prefix.contains([';', '&', '|', '$', '`', '(']) {
            return String::new();
        }
        let command = format!("{prefix}{}", tool.version);
        let locks: String = self.lockfiles.iter().filter_map(|l| self.head_ids.get(l)).cloned().collect();
        let probe = sha256_hex(format!("{}\0{command}\0{locks}", check.cwd).as_bytes());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        if let Some(known) = self.store.tool_version(&probe, now) {
            return known;
        }
        let Ok(cwd) = self.cwd(&self.v.ctx.root, &check.cwd) else {
            return String::new();
        };
        let spec = ExecSpec::new(format!("{} version", tool.name), command, cwd, Duration::from_secs(30));
        let outcome = self.v.exec.run(&spec);
        let version = match outcome.status {
            ExecStatus::Exited(0) => outcome.output.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string(),
            _ => "unknown".to_string(),
        };
        self.store.remember_tool_version(&probe, &version, now);
        version
    }

    /// What a command and its proof are, apart from the code they run on.
    fn definition(&self, check: &CheckDecl, tool_version: &str) -> String {
        let env: Vec<String> =
            check.env.iter().map(|name| format!("{name}={}", sha256_hex(std::env::var(name).unwrap_or_default().as_bytes()))).collect();
        let locks: Vec<String> = self.lockfiles.iter().map(|l| format!("{l}={}", self.head_ids.get(l).map_or("", String::as_str))).collect();
        format!(
            "forjen {SCHEMA}\0{}\0{}\0{}\0{}\0{}\0{:?}\0{:?}\0{:?}\0{}\0{}\0{}\0{tool_version}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            check.id,
            check.run,
            check.cwd,
            check.timeout_secs,
            check.signature,
            check.canary,
            check.accept_exit_code,
            env.join(","),
            locks.join(","),
        )
    }

    /// The key of what a pass of this command proves: the command, its environment and every file it
    /// may depend on. Declared `paths` narrow the files; files at the root and lockfiles always count.
    fn evidence_key(&self, check: &CheckDecl, tool_version: &str) -> Result<String, String> {
        let narrowed = !check.paths.is_empty();
        let matcher = globs(&check.paths)?;
        let mut text = self.definition(check, tool_version);
        for (path, id) in &self.head_ids {
            let at_root = !path.contains('/') && !(narrowed && path.ends_with(".md"));
            if !narrowed || matcher.is_match(path) || at_root || self.lockfiles.contains(path) {
                text.push('\0');
                text.push_str(path);
                text.push('=');
                text.push_str(id);
            }
        }
        Ok(sha256_hex(text.as_bytes()))
    }

    fn result(&self, check: &CheckDecl, status: CheckStatus, reason: impl Into<String>) -> CheckResult {
        CheckResult {
            id: check.id.clone(),
            kind: check.kind,
            status,
            required: check.required,
            duration_ms: 0,
            exit_code: None,
            reused: false,
            key: String::new(),
            reason: reason.into(),
            output_tail: String::new(),
            run: String::new(),
        }
    }

    fn check(&self, check: &CheckDecl) -> CheckResult {
        let tool_version = self.tool_version(check);
        let key = match self.evidence_key(check, &tool_version) {
            Ok(key) => key,
            Err(why) => return self.result(check, CheckStatus::Unable, why),
        };
        let reusable = check.deterministic && !self.v.opts.fresh;
        let reuse = |store: &Store| {
            store.passed(&check.id, &key).filter(|_| reusable).map(|mut r| {
                r.reused = true;
                r.required = check.required;
                r
            })
        };
        if let Some(found) = reuse(&self.store) {
            self.v.record.reused(check, &found);
            return found;
        }
        let spec = match self.spec(check, &self.v.ctx.root, &key) {
            Ok(spec) => spec,
            Err(why) => return self.result(check, CheckStatus::Unable, why),
        };
        let outcome = self.v.exec.run(&spec);
        let mut result = self.result(check, CheckStatus::Failed, "");
        result.key = key;
        result.duration_ms = outcome.duration.as_millis() as u64;
        result.run = outcome.run.clone();
        match outcome.status {
            ExecStatus::NotRun(why) => {
                result.status = CheckStatus::Unable;
                result.reason = why;
            }
            ExecStatus::TimedOut => {
                result.reason =
                    if outcome.reason.is_empty() { format!("did not finish in {}s", spec.timeout.as_secs()) } else { outcome.reason.clone() };
                result.output_tail = tail(&outcome.output);
            }
            ExecStatus::Exited(code) if code != 0 => {
                result.exit_code = Some(code);
                result.reason = format!("exit code {code}");
                result.output_tail = tail(&outcome.output);
            }
            ExecStatus::Exited(_) => {
                result.exit_code = Some(0);
                match self.effective(check, &outcome.output, &tool_version) {
                    Ok(how) => {
                        result.status = CheckStatus::Passed;
                        result.reason = how;
                        if let Err(why) = self.store.record_pass(&result) {
                            result.reason = format!("{} (not remembered: {why})", result.reason);
                        }
                    }
                    Err(unproven) => {
                        result.status = CheckStatus::Insufficient;
                        result.reason = unproven.why;
                        result.output_tail = tail(unproven.planted.as_ref().unwrap_or(&outcome.output));
                    }
                }
            }
        }
        result
    }

    /// Whether a pass of this command means something. `Ok` says how that is known.
    fn effective(&self, check: &CheckDecl, output: &str, tool_version: &str) -> Result<String, Unproven> {
        let mut how = Vec::new();
        if let Some(signature) = &check.signature {
            let rx = Regex::new(&signature.pattern).map_err(|e| format!("signature: {e}"))?;
            // Every report of work in the output counts: a workspace prints one per package.
            let count: u64 = rx.captures_iter(output).map(|c| c.get(1).and_then(|m| m.as_str().parse::<u64>().ok()).unwrap_or(1)).sum();
            if count < signature.min {
                return Err(Unproven::from(format!(
                    "it exited 0, but its output does not show the work expected (`{}` at least {}; found {count})",
                    signature.pattern, signature.min
                )));
            }
            how.push(format!("output shows {count} unit(s) of work"));
        }
        if let Some(canary) = &check.canary {
            let key = sha256_hex(format!("effective\0{}", self.definition(check, tool_version)).as_bytes());
            if !self.store.effectiveness(&check.id).is_some_and(|e| e.key == key && e.canary_failed_as_expected) {
                self.plant(check, canary, &key)?;
                self.store.record_effectiveness(&Effectiveness {
                    check: check.id.clone(),
                    key,
                    signature_count: None,
                    canary_failed_as_expected: true,
                    established_at: context::now(),
                    tool_version: tool_version.to_string(),
                })?;
            }
            how.push("a planted failure was caught".to_string());
        }
        if how.is_empty() {
            if check.accept_exit_code.trim().is_empty() {
                return Err(
                    "it exited 0, and nothing shows that it checks anything: declare a signature, a canary, or accept_exit_code with the reason"
                        .into(),
                );
            }
            how.push(format!("judged by exit code: {}", check.accept_exit_code.trim()));
        }
        Ok(how.join("; "))
    }

    /// Plants a failure in a disposable copy and runs the command there: it has to fail because of it.
    fn plant(&self, check: &CheckDecl, canary: &forjen_contract::profile::Canary, key: &str) -> Result<(), Unproven> {
        let copy = disposable_copy(&self.v.ctx.root, &self.v.home)?;
        let file = safe::resolve(&copy.0, &canary.path)?;
        if file.exists() {
            return Err(format!("the canary path {} already exists", canary.path).into());
        }
        crate::materialize::write_atomic(&file, canary.content.as_bytes())?;
        let mut spec = self.spec(check, &copy.0, key)?;
        // What this run proves is not what a run on the real tree proves: it must never stand in for one.
        spec.key.clear();
        let outcome = self.v.exec.run(&spec);
        let why = match outcome.status {
            ExecStatus::Exited(0) => format!("a failure planted at {} went unnoticed: the command passes whatever the code does", canary.path),
            ExecStatus::Exited(_) if canary.expect.is_empty() || outcome.output.contains(&canary.expect) => return Ok(()),
            ExecStatus::Exited(code) => format!(
                "with a failure planted at {} it exited {code} without mentioning `{}`: it may be failing for another reason in the disposable copy",
                canary.path, canary.expect
            ),
            ExecStatus::TimedOut => "the run with a planted failure did not finish".into(),
            ExecStatus::NotRun(why) => format!("the run with a planted failure could not start: {why}"),
        };
        Err(Unproven { why, planted: Some(outcome.output) })
    }

    /// Runs a linter and reads its report.
    fn tool_report(&self, source: &FindingsSource, root: &Path) -> Result<Vec<forjen_contract::finding::ToolFinding>, String> {
        let report =
            self.v.home.join("tmp").join(format!("report-{}-{}.out", std::process::id(), sha256_hex(source.run.as_bytes()).get(..12).unwrap_or("")));
        let _ = std::fs::create_dir_all(self.v.home.join("tmp"));
        let _ = std::fs::remove_file(&report);
        let to_file = source.run.contains(REPORT_PLACEHOLDER);
        let run = source.run.replace(REPORT_PLACEHOLDER, &report.to_string_lossy());
        let spec = ExecSpec::new(format!("{} findings", source.tool), run, self.cwd(root, &source.cwd)?, Duration::from_secs(900));
        let outcome = self.v.exec.run(&spec);
        let text = match (&outcome.status, to_file) {
            (ExecStatus::NotRun(why), _) => return Err(why.clone()),
            (ExecStatus::TimedOut, _) => return Err("did not finish".into()),
            (_, true) => std::fs::read_to_string(&report).map_err(|_| format!("wrote no report to {REPORT_PLACEHOLDER}"))?,
            (_, false) => outcome.output.clone(),
        };
        let _ = std::fs::remove_file(&report);
        let cwd = spec.cwd.to_string_lossy().into_owned();
        let mut found = toolfindings::parse(&source.tool, source.format, &text, &cwd).map_err(|e| {
            if to_file { e } else { format!("{e} (large reports are cut: write the report to a file with {REPORT_PLACEHOLDER} in the command)") }
        })?;
        // Paths are relative to where the tool ran.
        if !source.cwd.is_empty() {
            for finding in &mut found {
                if !Path::new(&finding.path).is_absolute() {
                    finding.path = format!("{}/{}", source.cwd.trim_end_matches('/'), finding.path);
                }
            }
        }
        Ok(found)
    }

    /// The new findings of a linter, and how the run went.
    fn tool_findings(&self, source: &FindingsSource, judged: &quality::Judged, base: &Tree, head: &Tree) -> (CheckResult, Vec<Finding>) {
        let id = format!("findings-{}", source.tool);
        let mut result = CheckResult {
            id,
            kind: CheckKind::Lint,
            status: CheckStatus::Unable,
            required: source.blocking,
            duration_ms: 0,
            exit_code: None,
            reused: false,
            key: String::new(),
            reason: String::new(),
            output_tail: String::new(),
            run: String::new(),
        };
        let head_found = match self.tool_report(source, &self.v.ctx.root) {
            Ok(found) => found,
            Err(why) => {
                result.reason = why;
                return (result, Vec::new());
            }
        };
        let mut new = match source.base {
            FindingsBase::Lines => toolfindings::new_by_lines(&head_found, &judged.change),
            FindingsBase::Run => match self.base_report(source, &judged.change, base) {
                Ok(base_found) => toolfindings::new_by_identity(&base_found, &head_found, &judged.change, base, head),
                Err(why) => {
                    result.reason = format!("the base could not be measured ({why}): judged by the lines the change wrote");
                    toolfindings::new_by_lines(&head_found, &judged.change)
                }
            },
        };
        if !source.blocking {
            for finding in &mut new {
                finding.allowed = Some(Allowed::Advisory { reason: format!("{} findings are advisory in this project", source.tool) });
            }
        }
        result.status = if new.iter().any(Finding::blocks) { CheckStatus::Failed } else { CheckStatus::Passed };
        if result.reason.is_empty() {
            result.reason = format!("{} finding(s) in all, {} new", head_found.len(), new.len());
        }
        (result, new)
    }

    /// The linter's findings on the base: the working tree copied aside and put back to the base content.
    fn base_report(
        &self,
        source: &FindingsSource,
        change: &forjen_static::change::Change,
        base: &Tree,
    ) -> Result<Vec<forjen_contract::finding::ToolFinding>, String> {
        let copy = disposable_copy(&self.v.ctx.root, &self.v.home)?;
        for path in change.differing() {
            let file = safe::resolve(&copy.0, &path)?;
            let _ = std::fs::remove_file(&file);
            if let Some((origin, text)) = change.base_path(&path).and_then(|origin| Some((origin, base.get(origin)?))) {
                crate::materialize::write_atomic(&safe::resolve(&copy.0, origin)?, text.as_bytes())?;
            }
        }
        for path in &change.deleted {
            if let Some(text) = base.get(path) {
                crate::materialize::write_atomic(&safe::resolve(&copy.0, path)?, text.as_bytes())?;
            }
        }
        self.tool_report(source, &copy.0)
    }

    fn quarantined(&self, check: &CheckDecl) -> bool {
        check.quarantine.as_ref().is_some_and(|q| q.expires.as_str() >= self.today.as_str())
    }

    /// What keeps the change from passing, as `(failed, unable)`: the findings it introduced and each
    /// required check that failed, and what could not be judged. A quarantined check never counts.
    fn shortfalls(&self, report: &VerifyReport, checks: &[CheckDecl], trusted: bool) -> (Vec<String>, Vec<String>) {
        let (mut failed, mut unable) = (Vec::new(), Vec::new());
        let blocking = report.quality.findings.iter().filter(|f| f.blocks()).count();
        if blocking > 0 {
            failed.push(format!("{blocking} finding(s) the change introduced"));
        }
        if !trusted && !self.v.statically() {
            unable.push(
                "the commands this repository declares are not approved on this machine: read them with `forjen trust` and approve them".to_string(),
            );
        }
        for result in &report.checks {
            let decl = checks.iter().find(|c| c.id == result.id);
            let quarantined = decl.is_some_and(|c| self.quarantined(c));
            match result.status {
                CheckStatus::Failed if result.required && !quarantined => failed.push(format!("{}: {}", result.id, result.reason)),
                CheckStatus::Unable | CheckStatus::Insufficient if result.required && !quarantined && trusted => {
                    unable.push(format!("{}: {}", result.id, result.reason))
                }
                _ => {}
            }
        }
        (failed, unable)
    }

    /// What a pass still leaves unsaid: a partial run, a day other than today, a missing kind of command.
    fn notes_on_pass(&self, report: &VerifyReport, partial: bool) -> Vec<String> {
        let mut notes = Vec::new();
        if partial {
            notes.push("partial run: nothing is certified".into());
        }
        if context::today_is_given() {
            // An exception that ended is alive again on an earlier day.
            notes.push(format!("judged as of {} (FORJEN_TODAY), not today: nothing is certified", self.today));
        }
        if !report.absent.is_empty() {
            notes.push(format!("this project declares no {} command: that part is not verified", report.absent.join(", ")));
        }
        notes
    }
}

impl Verifier<'_> {
    pub fn verify(&self) -> VerifyReport {
        let mut report = empty_report();
        if let Err(why) = self.judge(&mut report) {
            report.verdict = Verdict::Unable;
            report.reasons.insert(0, why);
        }
        report.exit_code = report.verdict.exit_code();
        report
    }

    /// Nothing of the project runs: only the static judgement, or only its coverage part.
    fn statically(&self) -> bool {
        self.opts.static_only || self.opts.coverage.only
    }

    /// The two ends of the change and the profile each one carries.
    fn sides(&self, repo: &Repo) -> Result<Sides, String> {
        let head_commit = match &self.opts.head {
            None => repo.head(),
            Some(_) if !self.statically() => {
                return Err("--head judges a commit from history; the project's commands run on what is checked out. Add --static".into());
            }
            Some(rev) => Some(repo.resolve(rev).ok_or_else(|| format!("{rev:?} is not a commit in this repository"))?),
        };
        let head = match &head_commit {
            Some(commit) if self.opts.head.is_some() || !repo.is_dirty() => Rev::Commit(commit.clone()),
            _ => Rev::Worktree,
        };
        let profile_path = [PROFILE_FILE.to_string()];
        // A profile kept outside the repository is the same on both sides of any change.
        let outside = match &self.opts.profile.path {
            None => self.ctx.local_profile()?,
            Some(path) => Some(crate::context::read_given(path, self.opts.profile.sha256.as_deref())?.profile),
        };
        let head_profile = parse_profile(repo.read(&head, &profile_path)?.get(PROFILE_FILE), "this change")?.or_else(|| outside.clone());
        let declared = head_profile.as_ref().map_or("", |p| p.project.integration_branch.as_str());
        let base_rev = match repo.base_of(head_commit.as_deref(), self.opts.base.as_deref(), declared)? {
            Base::Commit(id) => Some(Rev::Commit(id)),
            Base::Nothing => None,
        };
        let base_profile = match &base_rev {
            Some(rev) => parse_profile(repo.read(rev, &profile_path)?.get(PROFILE_FILE), "base")?.or(outside),
            None => outside,
        };
        Ok(Sides { head, base_rev, head_profile, base_profile })
    }

    /// The certification of this exact tree against this base, when a full run is asked for and one
    /// already passed.
    /// What the change loosened outside the profile: the settings the base protects, and the settings
    /// that loosen a tool in any configuration file it touched.
    fn settings(
        &self,
        repo: &Repo,
        policy: &Policy,
        base: Option<&Profile>,
        rev: &Rev,
        head: &Rev,
        head_paths: &[String],
    ) -> Result<Vec<Finding>, String> {
        let mut found = Vec::new();
        if let Some(before) = base {
            let paths: Vec<String> = before.protected.iter().map(|p| p.path.clone()).collect();
            found.extend(settings::check(&before.protected, &repo.read(rev, &paths)?, &repo.read(head, &paths)?)?);
        }
        let configuration: Vec<String> = head_paths.iter().filter(|p| policy.tool_configuration(p)).cloned().collect();
        let was = repo.read(rev, &configuration)?;
        let touched: BTreeMap<String, String> =
            repo.read(head, &configuration)?.into_iter().filter(|(path, text)| was.get(path) != Some(text)).collect();
        found.extend(settings::loosened(&policy.defaults.loosening, &was, &touched)?);
        Ok(found.into_iter().map(|finding| ratchet::allow(policy, finding)).collect())
    }

    fn certified_already(&self, repo: &Repo, store: &Store, head: &Rev, base: &str, covered: bool) -> Option<Certification> {
        let Rev::Commit(commit) = head else { return None };
        // A certification knows nothing of a coverage report: one that is asked for is judged again.
        // Nor of another day: with a given date the change is judged again, as of that date.
        if covered || self.opts.fresh || self.statically() || !self.opts.only.is_empty() || context::today_is_given() {
            return None;
        }
        repo.tree_of(commit).and_then(|tree| store.certification(&tree)).filter(|c| c.base == base)
    }

    fn judge(&self, report: &mut VerifyReport) -> Result<(), String> {
        let repo = self.ctx.repo.as_ref().ok_or("not a git repository: there is no change to verify (`forjen check` describes any directory)")?;
        let today = context::today();
        let Sides { head, base_rev, head_profile, base_profile } = self.sides(repo)?;
        report.head = head.label().to_string();
        report.base = base_rev.as_ref().map_or(EMPTY_TREE, |r| r.label()).to_string();
        // The rules of the base govern: a change cannot loosen what it is judged by.
        let governing = base_profile.clone().or_else(|| head_profile.clone()).map_or_else(|| Profile::from_toml("schema = 1"), Ok)?;
        let mut policy = Policy::new(governing, &today)?;
        policy.cache = Cache::from_env(self.opts.fresh);

        let coverage = crate::reports::load(&self.ctx.root, &self.opts.coverage, &policy.profile.coverage)?;
        let store = Store::new(&self.ctx.repo_state());
        if let Some(certification) = self.certified_already(repo, &store, &head, &report.base, coverage.is_some()) {
            report.verdict = Verdict::Pass;
            report.scope = Scope::Full;
            report.checks = certification.checks.iter().cloned().map(|c| CheckResult { reused: true, ..c }).collect();
            report.reasons.push(format!("this exact tree was certified on {} against the same base", certification.certified_at));
            report.certification = Some(certification);
            return Ok(());
        }

        let Trees { head_paths, head_ids, head_tree, base_tree } = read_trees(repo, &policy, &head, base_rev.as_ref())?;
        let judged = quality::judge_covered(&policy, &base_tree, &head_tree, coverage.as_ref())?;
        let mut findings = judged.findings.clone();
        let touches_code = judged.change.differing().iter().chain(judged.change.deleted.iter()).any(|p| policy.measured(p));
        match (&base_profile, &head_profile) {
            (Some(before), Some(after)) => {
                // A function a target named is looked for in the code of each side, measured or not.
                let in_code = |side: policy_delta::Side, path: &str, function: &str| {
                    let (tree, rev) = match side {
                        policy_delta::Side::Head => (&head_tree, Some(&head)),
                        policy_delta::Side::Base => (&base_tree, base_rev.as_ref()),
                    };
                    function_on_side(repo, &policy, tree, rev, path, function)
                };
                report.policy = policy_delta::deltas(before, after, &policy.languages, &in_code);
                findings.extend(policy_delta::judge(&report.policy, before, Some(after), touches_code));
            }
            (Some(before), None) => findings.extend(policy_delta::judge(&[], before, None, touches_code)),
            _ => {}
        }
        if let Some(rev) = &base_rev {
            findings.extend(self.settings(repo, &policy, base_profile.as_ref(), rev, &head, &head_paths)?);
            findings.extend(session_load(repo, &policy, rev, &head, &head_paths)?);
            findings.extend(dead_pointers(repo, &policy, rev, &head, &head_paths)?);
        }
        report.quality = Quality {
            findings: Vec::new(),
            analyzed: judged.analyzed.clone(),
            changed_files: judged.change.differing().len() as u32 + judged.change.deleted.len() as u32,
            limitations: judged.limitations.clone(),
        };

        // The project's own commands.
        let in_use = head_profile.as_ref().map(|p| p.harness.packs.clone()).unwrap_or_default();
        let stacks = crate::commands::stacks_for(&in_use)?;
        let languages: Vec<String> = policy.languages.iter().map(|l| l.def.name.clone()).collect();
        let read = |path: &str| safe::read_text(&self.ctx.root, path, safe::MAX_FILE_BYTES);
        let found = discover::discover(&discover::Input {
            paths: &head_paths,
            read: &read,
            stacks: &stacks,
            languages: &languages,
            skip: &|p| !policy.outside_dependencies(p),
        })?;
        let checks: Vec<CheckDecl> = head_profile.as_ref().map(|p| p.checks.clone()).unwrap_or_default();
        let sources: Vec<FindingsSource> = head_profile.as_ref().map(|p| p.findings.clone()).unwrap_or_default();
        let declared_kinds: BTreeSet<CheckKind> = checks.iter().map(|c| c.kind).collect();
        report.absent = discover::EXPECTED
            .iter()
            .filter(|k| !declared_kinds.contains(k))
            .map(|k| discover::kind_name(*k))
            .filter(|kind| !found.implied.contains(kind))
            .collect();
        for id in &self.opts.only {
            if !checks.iter().any(|c| &c.id == id) {
                return Err(format!("no check named {id:?} in {PROFILE_FILE}"));
            }
        }
        let run = Run { v: self, repo, store, head_ids, lockfiles: found.lockfiles.iter().cloned().collect(), stacks, today };
        let _ = run.repo;
        let nothing_to_run = checks.is_empty() && sources.is_empty();
        let trusted = nothing_to_run || head_profile.as_ref().is_some_and(|p| trust::is_trusted(&self.home, &self.ctx.repo_id(), p));
        let partial = self.statically() || !self.opts.only.is_empty();
        for check in &checks {
            let selected = self.opts.only.is_empty() || self.opts.only.contains(&check.id);
            let result = if self.statically() || !selected {
                run.result(check, CheckStatus::Skipped, "not part of this run")
            } else if !trusted {
                run.result(check, CheckStatus::Unable, "its command has not been approved on this machine")
            } else {
                run.check(check)
            };
            report.checks.push(result);
        }
        if trusted && !partial {
            for source in &sources {
                let (result, new) = run.tool_findings(source, &judged, &base_tree, &head_tree);
                findings.extend(new);
                report.checks.push(result);
            }
        }
        if self.opts.coverage.only {
            findings.retain(|f| forjen_static::coverage::RULES.contains(&f.rule.as_str()));
        }
        findings.sort_by(|a, b| (a.allowed.is_some(), &a.path, a.line, &a.rule).cmp(&(b.allowed.is_some(), &b.path, b.line, &b.rule)));
        report.quality.findings = findings;
        report.scope = if partial { Scope::Selected } else { Scope::Full };

        // The verdict: a failure outranks what could not be judged, which outranks a pass.
        let (failed, unable) = run.shortfalls(report, &checks, trusted);
        report.verdict = if !failed.is_empty() {
            Verdict::Fail
        } else if !unable.is_empty() {
            Verdict::Unable
        } else {
            Verdict::Pass
        };
        report.reasons = failed.into_iter().chain(unable).collect();
        if report.verdict == Verdict::Pass {
            report.reasons.extend(run.notes_on_pass(report, partial));
        }
        if let (Verdict::Pass, Scope::Full, Rev::Commit(commit)) = (report.verdict, report.scope, &head)
            && !context::today_is_given()
            && let Some(tree) = repo.tree_of(commit)
        {
            let certification = Certification {
                schema: SCHEMA,
                tree,
                commit: commit.clone(),
                base: report.base.clone(),
                checks: report.checks.clone(),
                forjen: VERSION.into(),
                certified_at: context::now(),
            };
            run.store.certify(&certification)?;
            report.certification = Some(certification);
        }
        Ok(())
    }
}

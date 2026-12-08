//! `forjen mutate`: breaks each critical function a little, one way at a time, in a disposable copy of
//! the working tree, and checks that the function's tests notice. A mutant the tests let through is a
//! way the function can go wrong without anyone being told.
//!
//! The commands that run are the repository's own, so they need the same approval as `forjen verify`.
//! They run through the machine's engine with the heavy class: they wait for room, are recorded and are
//! stopped with everything they start. The user's tree is never written: every mutant lives in the copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use forjen_contract::SCHEMA;
use forjen_contract::exec::{ExecSpec, ExecStatus, Executor};
use forjen_contract::mutation::{MissingFunction, MutationReport, Survivor, TargetReport};
use forjen_contract::profile::{ExecClass, Mutation, Profile};
use forjen_contract::report::{Tool, Verdict};
use forjen_static::diff::Tree as Files;
use forjen_static::lang::Languages;
use forjen_static::mutate::{self, Declared, Generated, Planned, Source};
use forjen_static::policy::Policy;
use forjen_static::reach::World;
use forjen_static::safe;
use forjen_static::vcs::Rev;

use crate::context::{self, Ctx, VERSION};
use crate::engine::{Origin, Supervised};
use crate::trust;
use crate::verify::disposable_copy;

/// A mutant may take this many times what the tests take without one, plus a few seconds.
const SLOWDOWN: u32 = 10;
const SLACK: Duration = Duration::from_secs(5);
/// A baseline faster than this is taken as this: the timeout of a quick test does not shrink to nothing.
const SHORTEST_BASELINE: Duration = Duration::from_millis(50);
const BASELINE_TIMEOUT: Duration = Duration::from_secs(1800);
const OUTPUT_KEPT: usize = 2000;
const NOT_APPROVED: &str = "the commands this repository declares are not approved on this machine: read them with `forjen trust` and approve them";

pub struct Args {
    pub base: Option<String>,
    /// The profile named on the command line, when one was.
    pub given: context::Given,
    pub json: bool,
}

pub fn run(ctx: &Ctx, args: Args) -> Result<i32, String> {
    let started = Instant::now();
    // Read once: what is approved, planned, judged and reported is this one profile.
    let context::Chosen { profile, used } = ctx.chosen(&args.given)?.ok_or("no profile here: forjen init")?;
    let mut mutation = profile.mutation.clone().unwrap_or_default();
    let mut report = skeleton(ctx, args.base.as_deref())?;
    // A profile named from outside is not the change's to lower: what the base committed does not govern it.
    let dropped = if used.source == "given" { Vec::new() } else { govern(ctx, &report.base, &mut mutation)? };
    report.profile = Some(used);
    if let Err(why) = execute(ctx, &profile, &mutation, &mut report) {
        report.error = Some(why);
    }
    report.missing.extend(dropped);
    verdict(&mut report, &mutation, started);
    if args.json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else {
        print_text(&report, &mutation);
    }
    Ok(report.exit_code)
}

/// With a base, what the base declared governs as well: a change is not judged by a score it lowered
/// itself. Returned: the functions the base called critical that the change stopped declaring while
/// keeping them. Their tests are commands of the base, which nobody approved here: they are not run,
/// and the change fails for what it did.
fn govern(ctx: &Ctx, base: &str, mutation: &mut Mutation) -> Result<Vec<MissingFunction>, String> {
    let mut dropped = Vec::new();
    let (Some(repo), false) = (&ctx.repo, base.is_empty()) else {
        return Ok(dropped);
    };
    let file = forjen_static::policy_delta::PROFILE_FILE;
    let Some(text) = repo.read(&Rev::Commit(base.to_string()), &[file.to_string()])?.remove(file) else {
        return Ok(dropped);
    };
    let Some(before) = Profile::from_toml(&text).map_err(|e| format!("{file} (base): {e}"))?.mutation else {
        return Ok(dropped);
    };
    if before.targets.is_empty() {
        return Ok(dropped);
    }
    mutation.min_score = mutation.min_score.max(before.min_score);
    let languages = Languages::core();
    for target in &before.targets {
        let declared = |function: &String| mutation.targets.iter().any(|t| t.path == target.path && t.functions.contains(function));
        let source = safe::read_text(&ctx.root, &target.path, safe::MAX_FILE_BYTES);
        let parsed = source.as_deref().and_then(|text| Source::parse(languages.for_path(&target.path)?, &target.path, text).ok());
        // One that left its place is the profile's to follow; one still there was only disowned.
        for function in target.functions.iter().filter(|function| !declared(function) && parsed.as_ref().is_some_and(|s| s.has(function))) {
            dropped.push(MissingFunction {
                path: target.path.clone(),
                entity: function.clone(),
                invariant: target.invariant.clone(),
                message: format!(
                    "critical function {function} is still in {} and this change stopped declaring it: a function stops being critical in a change of its own, that touches only the profile and says who decided it",
                    target.path
                ),
            });
        }
    }
    Ok(dropped)
}

fn skeleton(ctx: &Ctx, base: Option<&str>) -> Result<MutationReport, String> {
    let head = match &ctx.repo {
        Some(repo) if !repo.is_dirty() => repo.head().unwrap_or_else(|| "worktree".into()),
        _ => "worktree".into(),
    };
    let base = match (base, &ctx.repo) {
        (None, _) => String::new(),
        (Some(rev), Some(repo)) => repo.resolve(rev).ok_or_else(|| format!("base {rev:?} is not a commit in this repository"))?,
        (Some(_), None) => return Err("--base needs a git repository".into()),
    };
    Ok(MutationReport {
        schema: SCHEMA,
        tool: Tool { name: "forjen".into(), version: VERSION.into() },
        head,
        base,
        profile: None,
        targets: Vec::new(),
        missing: Vec::new(),
        score: None,
        verdict: Verdict::Unable,
        exit_code: Verdict::Unable.exit_code(),
        seconds: 0.0,
        error: None,
    })
}

fn declared(mutation: &Mutation) -> Vec<Declared> {
    let mut out = Vec::new();
    for target in &mutation.targets {
        for function in &target.functions {
            out.push(Declared {
                path: target.path.clone(),
                function: function.clone(),
                invariant: target.invariant.clone(),
                test: target.test.clone(),
            });
        }
    }
    out
}

/// Plans, copies, runs. `Err` is a reason nothing could be judged.
fn execute(ctx: &Ctx, profile: &Profile, mutation: &Mutation, report: &mut MutationReport) -> Result<(), String> {
    let home = context::home();
    if mutation.targets.is_empty() {
        eprintln!("mutation: no critical function declared in the profile ([[mutation.targets]])");
        return Ok(());
    }
    if !trust::is_trusted(&home, &ctx.repo_id(), profile) {
        return Err(NOT_APPROVED.into());
    }
    let declared = declared(mutation);
    let plan = plan_for(ctx, profile, &declared, &report.base)?;
    report.missing =
        plan.missing.into_iter().map(|m| MissingFunction { path: m.path, entity: m.entity, invariant: m.invariant, message: m.message }).collect();
    if plan.run.is_empty() {
        eprintln!("mutation: no critical function {}", if report.base.is_empty() { "declared" } else { "changed" });
        return Ok(());
    }
    let copy = disposable_copy(&ctx.root, &home)?;
    let session = Session { copy: copy.0.clone(), repo: ctx.repo_id() };
    session.run(&Supervised(Origin::locate(ctx)?), &plan.run, &mut report.targets)
}

fn plan_for(ctx: &Ctx, profile: &Profile, declared: &[Declared], base: &str) -> Result<mutate::Plan, String> {
    let mut paths: Vec<String> = declared.iter().map(|d| d.path.clone()).collect();
    paths.sort();
    paths.dedup();
    let read_head = |path: &str| safe::read_text(&ctx.root, path, safe::MAX_FILE_BYTES);
    let head: Files = paths.iter().filter_map(|p| Some((p.clone(), read_head(p)?))).collect();
    let (Some(repo), false) = (&ctx.repo, base.is_empty()) else {
        return Ok(mutate::plan(&Languages::core(), declared, &head, None));
    };
    let commit = Rev::Commit(base.to_string());
    let base_files = repo.read(&commit, &paths)?;
    // With a base, the calls of the declared functions are followed into the other files too.
    let policy = Policy::new(profile.clone(), &context::today())?;
    let read_base = |path: &str| repo.read(&commit, &[path.to_string()]).ok()?.remove(path);
    let world = World::new(&policy, &read_head, &read_base)?;
    Ok(mutate::plan_across(&world, declared, &head, &base_files))
}

/// Where the mutants run: a copy of the working tree that nobody else looks at.
struct Session {
    copy: PathBuf,
    repo: String,
}

impl Session {
    fn spec(&self, label: String, test: &str, timeout: Duration) -> ExecSpec {
        let mut spec = ExecSpec::new(label, test, self.copy.clone(), timeout);
        (spec.class, spec.repo, spec.test) = (ExecClass::Heavy, self.repo.clone(), true);
        spec
    }

    fn run(&self, exec: &dyn Executor, planned: &[Planned], rows: &mut Vec<TargetReport>) -> Result<(), String> {
        let deadlines = self.baseline(exec, planned)?;
        for target in planned {
            let row = self.target(exec, target, deadlines[&target.test])?;
            rows.push(row);
        }
        Ok(())
    }

    /// Every distinct test command once with nothing broken: the tests must pass, and how long they take
    /// sets how long a mutant may.
    fn baseline(&self, exec: &dyn Executor, planned: &[Planned]) -> Result<BTreeMap<String, Duration>, String> {
        let mut deadlines = BTreeMap::new();
        for test in planned.iter().map(|t| &t.test) {
            if !deadlines.contains_key(test) {
                deadlines.insert(test.clone(), self.baseline_of(exec, test)?);
            }
        }
        Ok(deadlines)
    }

    /// How long a mutant may run against `test`: ten times what the tests take, and a few seconds more.
    fn baseline_of(&self, exec: &dyn Executor, test: &str) -> Result<Duration, String> {
        eprintln!("mutation: baseline `{test}`");
        let outcome = exec.run(&self.spec("mutation baseline".into(), test, BASELINE_TIMEOUT));
        match outcome.status {
            ExecStatus::Exited(0) => Ok(outcome.duration.max(SHORTEST_BASELINE) * SLOWDOWN + SLACK),
            ExecStatus::NotRun(why) => Err(format!("`{test}` could not run: {why}")),
            ExecStatus::TimedOut => Err(format!("the declared tests fail without any mutant: `{test}` did not finish")),
            ExecStatus::Exited(code) => Err(format!("the declared tests fail without any mutant: `{test}` exited {code}\n{}", tail(&outcome.output))),
        }
    }

    fn target(&self, exec: &dyn Executor, planned: &Planned, deadline: Duration) -> Result<TargetReport, String> {
        let mut row = TargetReport {
            path: planned.path.clone(),
            entity: planned.entity.clone(),
            invariant: planned.invariant.clone(),
            via: planned.via.clone(),
            mutants: 0,
            killed: 0,
            skipped: 0,
            score: None,
            survived: Vec::new(),
            error: None,
            note: None,
        };
        let prepared = match self.prepare(planned) {
            Ok(prepared) => prepared,
            Err(why) => {
                row.error = Some(why);
                return Ok(row);
            }
        };
        row.skipped = prepared.generated.skipped;
        eprintln!("mutation: {} {} ({} mutants)", planned.path, planned.entity, prepared.generated.mutants.len());
        self.judge(exec, planned, &prepared, deadline, &mut row)?;
        conclude(&mut row, planned.via.is_some());
        Ok(row)
    }

    /// Runs every mutant of one function against its tests. The file is put back whatever happens.
    fn judge(&self, exec: &dyn Executor, planned: &Planned, prepared: &Prepared, deadline: Duration, row: &mut TargetReport) -> Result<(), String> {
        let _restore = Restore { file: &prepared.file, original: &prepared.original };
        for mutant in &prepared.generated.mutants {
            write_newer(&prepared.file, mutant.apply(&prepared.text).as_bytes())?;
            let outcome = exec.run(&self.spec(format!("mutate {}", planned.entity), &planned.test, deadline));
            match outcome.status {
                ExecStatus::NotRun(why) => return Err(format!("`{}` could not run on a mutant: {why}", planned.test)),
                ExecStatus::Exited(0) => {
                    row.survived.push(Survivor { line: mutant.line, operator: mutant.operator.clone(), description: mutant.description.clone() })
                }
                // A mutant that hangs the tests is noticed like one that fails them.
                ExecStatus::Exited(_) | ExecStatus::TimedOut => row.killed += 1,
            }
            row.mutants += 1;
        }
        Ok(())
    }

    fn prepare(&self, planned: &Planned) -> Result<Prepared, String> {
        let file = safe::resolve(&self.copy, &planned.path)?;
        let original = std::fs::read(&file).map_err(|e| format!("{}: {e}", planned.path))?;
        let text = String::from_utf8(original.clone()).map_err(|_| format!("{}: not valid UTF-8", planned.path))?;
        let langs = Languages::core();
        let lang = langs.for_path(&planned.path).ok_or_else(|| format!("{}: no language definition for this file", planned.path))?;
        let generated = Source::parse(lang, &planned.path, &text)?
            .mutants(&planned.entity)
            .map_err(|why| format!("{} names no function found: {why}", planned.entity))?;
        Ok(Prepared { file, original, text, generated })
    }
}

struct Prepared {
    file: PathBuf,
    original: Vec<u8>,
    text: String,
    generated: Generated,
}

/// Puts the original file back when dropped.
struct Restore<'a> {
    file: &'a Path,
    original: &'a [u8],
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        let _ = write_newer(self.file, self.original);
    }
}

/// Writes a file and dates it later than any write before it. Tools that decide what to rebuild or to
/// recompile by modification time (compiled caches, build systems) would take a mutant written within
/// the same second as the last for that one.
fn write_newer(file: &Path, bytes: &[u8]) -> Result<(), String> {
    static TICK: AtomicU64 = AtomicU64::new(1);
    std::fs::write(file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
    let when = SystemTime::now() + Duration::from_secs(TICK.fetch_add(1, Ordering::Relaxed));
    let handle = std::fs::File::options().write(true).open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    handle.set_modified(when).map_err(|e| format!("{}: {e}", file.display()))
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn tail(text: &str) -> String {
    let start = text.len().saturating_sub(OUTPUT_KEPT);
    let start = (start..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
    text[start..].trim().to_string()
}

/// What a function's run says about it: its score, or why it has none.
fn conclude(row: &mut TargetReport, helper: bool) {
    if row.mutants > 0 {
        row.score = Some(round3(f64::from(row.killed) / f64::from(row.mutants)));
    } else if helper {
        row.note = Some(format!("{} yields no mutant: nothing of it to judge", row.entity));
    } else {
        row.error = Some(format!("{} yields no mutant: declare the function that holds the logic", row.entity));
    }
}

fn failed(row: &TargetReport, minimum: f64) -> bool {
    row.error.is_some() || row.score.is_some_and(|score| score < minimum)
}

fn verdict(report: &mut MutationReport, mutation: &Mutation, started: Instant) {
    let mutants: u32 = report.targets.iter().map(|t| t.mutants).sum();
    let killed: u32 = report.targets.iter().map(|t| t.killed).sum();
    report.score = (mutants > 0).then(|| round3(f64::from(killed) / f64::from(mutants)));
    report.seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    report.verdict = if report.error.is_some() {
        Verdict::Unable
    } else if !report.missing.is_empty() || report.targets.iter().any(|t| failed(t, mutation.min_score)) {
        Verdict::Fail
    } else {
        Verdict::Pass
    };
    report.exit_code = report.verdict.exit_code();
}

fn print_text(report: &MutationReport, mutation: &Mutation) {
    if let Some(error) = &report.error {
        eprintln!("mutation: cannot judge: {error}");
        return;
    }
    for gone in &report.missing {
        println!("{}:1: [mutation] {}", gone.path, gone.message);
    }
    for target in &report.targets {
        let by = target.via.as_ref().map(|via| format!(" (called by {via})")).unwrap_or_default();
        for lost in &target.survived {
            println!(
                "{}:{}: [mutation] {}{by}: the tests still pass with {} ({})",
                target.path, lost.line, target.entity, lost.description, lost.operator
            );
        }
        if let Some(error) = &target.error {
            println!("{}:1: [mutation] {error}", target.path);
        }
        if let Some(note) = &target.note {
            eprintln!("mutation: {note}");
        }
        if target.score.is_some_and(|score| score < mutation.min_score) {
            let (killed, mutants, score) = (target.killed, target.mutants, target.score.unwrap_or(0.0));
            println!(
                "{}:1: [mutation] {}: score {score} below {} ({killed} of {mutants} mutants killed)",
                target.path, target.entity, mutation.min_score
            );
        }
    }
    let mutants: u32 = report.targets.iter().map(|t| t.mutants).sum();
    let overall = report.score.map_or("none".to_string(), |s| s.to_string());
    eprintln!("mutation: score {overall} overall (minimum {} per function), {mutants} mutants, {} s", mutation.min_score, report.seconds);
}

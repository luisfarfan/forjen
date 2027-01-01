//! Operations on a queue: planned and shown before anything is sent, confirmed by the person, sent once
//! under an identifier that makes a retry harmless, and written down. The queue decides; the desktop
//! never assumes an operation worked until FORJEN says so.

use crate::i18n::{later, tr};
use crate::trf;
use forjen_contract::run::RunState;
use serde_json::{Value, json};

use std::path::Path;

use crate::model::run::{Named, Provenance, Run};
use crate::request::{Action, AdoptionMode, Machine, OperationId, Request};

/// How hard an operation is to take back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reversibility {
    /// Another operation undoes it (suspend/continue, pause/resume, a priority).
    Reversible,
    /// What it stops cannot be resumed: the work has to be asked for again.
    Final,
}

/// How much a confirmation asks of the person, by what the operation can cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    /// Taken back by another operation (suspend/continue, pause/resume, a priority, a draft).
    Low,
    /// Starts work on a machine or writes files, and can be undone or simply run again (a quality gate,
    /// mutation testing, an adoption, a rollback, a publication into a pack's source).
    Medium,
    /// Cannot be undone: what it stops is lost. The person acknowledges that before the button works.
    High,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::Low => "low",
            Risk::Medium => "medium",
            Risk::High => "high",
        }
    }

    pub fn parse(text: &str) -> Option<Risk> {
        [Risk::Low, Risk::Medium, Risk::High].into_iter().find(|r| r.as_str() == text)
    }

    /// Whether the confirmation needs an explicit acknowledgement before it can be pressed.
    pub fn needs_acknowledgement(self) -> bool {
        self == Risk::High
    }
}

/// An operation ready to be shown for confirmation. Nothing has been sent.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The key of the operation: sent to the queue (idempotency) and used in the desktop's record.
    pub id: OperationId,
    request: Request,
    pub title: String,
    /// What will happen, in a sentence.
    pub effect: String,
    /// How to take it back, or why it cannot be.
    pub undo: String,
    pub reversibility: Reversibility,
    pub risk: Risk,
    /// What FORJEN itself said it would do (a dry run), when it can say it.
    pub preview: Option<String>,
}

impl Plan {
    fn new(request: Request, title: String, effect: String, undo: String, risk: Risk) -> Plan {
        let reversibility = if risk == Risk::High { Reversibility::Final } else { Reversibility::Reversible };
        Plan { id: OperationId::generate(), request, title, effect, undo, reversibility, risk, preview: None }
    }

    /// The sentence the person ticks before a high-risk operation can be confirmed.
    pub fn acknowledgement(&self) -> Option<String> {
        self.risk.needs_acknowledgement().then(|| trf!("I understand that \"{title}\" cannot be undone.", title = self.title))
    }

    /// Whether it is an operation on a queue (the queue applies an identifier at most once).
    pub fn is_queue_operation(&self) -> bool {
        matches!(self.request, Request::Operate { .. })
    }

    pub fn request(&self) -> Request {
        self.request.clone()
    }

    pub fn run(&self) -> Option<&str> {
        match &self.request {
            Request::Operate { run, .. } => run.as_deref(),
            _ => None,
        }
    }

    pub fn params(&self) -> Value {
        match &self.request {
            Request::Operate { params, .. } => params.clone(),
            _ => Value::Null,
        }
    }

    /// The exact command the desktop will run, for the preview.
    pub fn command_line(&self) -> String {
        let args = self.request().argv().unwrap_or_default();
        let words: Vec<String> = args.iter().map(|a| crate::fmt::shell_word(a)).collect();
        format!("forjen {}", words.join(" "))
    }
}

/// Why a run cannot be acted on from this machine's queue, when it cannot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Reported by another system (a CI job, a deploy): FORJEN records it and supervises nothing of it.
    Observed,
    /// Where it came from is not known: nothing is sent about it.
    UnknownProvenance,
    /// Brought from another machine's history (`runs sync`): its queue is there.
    Elsewhere(String),
}

impl Blocked {
    pub fn message(&self) -> String {
        match self {
            Blocked::Observed => tr("Reported by another system: FORJEN records it but does not supervise it, so it cannot stop or move it.").into(),
            Blocked::UnknownProvenance => tr("Where this run came from is not known: no operation is offered on it.").into(),
            Blocked::Elsewhere(origin) => trf!("This run belongs to the queue of {origin}: open it from that machine to act on it.", origin = origin),
        }
    }
}

/// Whether the queue of the machine asked can act on `run`. `home` is the host that machine's snapshot
/// names, when known: a run whose origin is another host was brought here and is acted on there.
pub fn guard(run: &Run, home: Option<&str>) -> Result<(), Blocked> {
    match run.provenance {
        Provenance::Observed => return Err(Blocked::Observed),
        Provenance::Unknown => return Err(Blocked::UnknownProvenance),
        Provenance::Supervised => {}
    }
    let elsewhere = run.log == "remote" || home.is_some_and(|home| !home.is_empty() && !run.origin.is_empty() && run.origin != home);
    if elsewhere {
        return Err(Blocked::Elsewhere(if run.origin.is_empty() { tr("another machine").into() } else { run.origin.clone() }));
    }
    Ok(())
}

/// The operations that make sense for a run in its state. The queue is the authority and may still refuse.
pub fn actions_for(run: &Run) -> Vec<Action> {
    let Named::Known(state) = run.state else { return vec![] };
    match state {
        RunState::Requested | RunState::Queued | RunState::Held => vec![Action::Withdraw, Action::Priority],
        RunState::Admitted | RunState::Running => vec![Action::Suspend, Action::Cancel],
        RunState::Suspended => vec![Action::Continue, Action::Cancel],
        RunState::Orphaned => vec![Action::Cancel],
        _ => vec![],
    }
}

/// The operations offered on a run on the machine whose host is `home`: none when it is not this
/// queue's to act on.
pub fn offered(run: &Run, home: Option<&str>) -> Vec<Action> {
    if guard(run, home).is_err() { vec![] } else { actions_for(run) }
}

fn run_name(run: &Run) -> String {
    let short = crate::fmt::short_id(&run.id);
    if run.label.is_empty() { short.to_owned() } else { format!("{} ({short})", run.label) }
}

/// The engine's priority levels: -1 (after everything) to 2 (before everything).
pub const PRIORITIES: [(&str, i64); 4] = [("low", -1), ("normal", 0), ("high", 1), ("urgent", 2)];

fn priority_level(word: &str) -> Option<(&'static str, i64)> {
    PRIORITIES.iter().find(|(w, _)| *w == word).copied()
}

pub fn priority_word(level: i32) -> String {
    PRIORITIES.iter().find(|(_, l)| *l == i64::from(level)).map_or_else(|| level.to_string(), |(w, _)| (*w).to_owned())
}

/// The engine's limits on a pause: it always ends by itself.
/// A priority in the window's words; FORJEN is sent its own.
pub fn priority_label(word: &str) -> &str {
    match word {
        "low" => tr("low"),
        "normal" => tr("normal"),
        "high" => tr("high"),
        "urgent" => tr("urgent"),
        other => other,
    }
}

pub const PAUSE_MINUTES: std::ops::RangeInclusive<u32> = 1..=120;

/// Plans an operation on one run.
pub fn plan_for_run(machine: &Machine, run: &Run, home: Option<&str>, action: Action, priority: Option<&str>) -> Result<Plan, String> {
    guard(run, home).map_err(|b| b.message())?;
    if !actions_for(run).contains(&action) {
        return Err(trf!("{action} does not apply to a run that is {state}", action = action.as_str(), state = run.state_words()));
    }
    let name = run_name(run);
    let on = trf!("on {machine}", machine = machine.name());
    let (title, effect, undo, reversibility, params) = match action {
        Action::Cancel => (
            trf!("Cancel {name}", name = name),
            trf!("Stops {name} {on} and everything it started. Its result will be `cancelled`.", name = name, on = on),
            tr("Cannot be undone: the work has to be asked for again.").to_owned(),
            Reversibility::Final,
            Value::Null,
        ),
        Action::Withdraw => (
            trf!("Withdraw {name}", name = name),
            trf!("Takes {name} out of the queue {on} before it starts. Nothing of it will run.", name = name, on = on),
            tr("Cannot be undone: the work has to be asked for again.").to_owned(),
            Reversibility::Final,
            Value::Null,
        ),
        Action::Suspend => (
            trf!("Suspend {name}", name = name),
            trf!("Stops {name} in place {on}. It keeps its reservation of the machine.", name = name, on = on),
            tr("Continue it later.").to_owned(),
            Reversibility::Reversible,
            Value::Null,
        ),
        Action::Continue => (
            trf!("Continue {name}", name = name),
            trf!("Lets {name} go on {on}.", name = name, on = on),
            tr("Suspend it again.").to_owned(),
            Reversibility::Reversible,
            Value::Null,
        ),
        Action::Priority => {
            let (word, level) = priority.and_then(priority_level).ok_or_else(|| tr("priority must be low, normal, high or urgent"))?;
            (
                trf!("Priority {word} for {name}", word = priority_label(word), name = name),
                trf!(
                    "Moves {name} in the queue {on} to priority {word} ({level}).",
                    name = name,
                    on = on,
                    word = priority_label(word),
                    level = level
                ),
                trf!("Set its priority back (it is {word} now).", word = priority_label(&priority_word(run.priority))),
                Reversibility::Reversible,
                json!({ "level": level }),
            )
        }
        Action::Pause | Action::Resume => return Err(tr("not an operation on a run").into()),
    };
    let id = OperationId::generate();
    let request = Request::Operate { machine: machine.clone(), action, run: Some(run.id.clone()), id: id.clone(), params };
    let risk = if reversibility == Reversibility::Final { Risk::High } else { Risk::Low };
    Ok(Plan { id, request, title, effect, undo, reversibility, risk, preview: None })
}

/// Plans holding or releasing new admissions on a machine.
pub fn plan_for_queue(machine: &Machine, action: Action, minutes: Option<u32>) -> Result<Plan, String> {
    let on = machine.name();
    let (title, effect, undo, params) = match action {
        Action::Pause => {
            let minutes = minutes.filter(|m| PAUSE_MINUTES.contains(m)).ok_or_else(|| tr("a pause lasts from 1 to 120 minutes"))?;
            (
                trf!("Pause the queue on {on}", on = on),
                trf!("Holds new admissions on {on} for {minutes} min; it ends by itself. Runs already going continue.", on = on, minutes = minutes),
                tr("Resume the queue, or let the pause end.").to_owned(),
                json!({ "minutes": minutes }),
            )
        }
        Action::Resume => (
            trf!("Resume the queue on {on}", on = on),
            trf!("Admits new runs on {on} again.", on = on),
            tr("Pause it again.").to_owned(),
            Value::Null,
        ),
        _ => return Err(tr("not an operation on a queue").into()),
    };
    let id = OperationId::generate();
    let request = Request::Operate { machine: machine.clone(), action, run: None, id: id.clone(), params };
    Ok(Plan { id, request, title, effect, undo, reversibility: Reversibility::Reversible, risk: Risk::Low, preview: None })
}

/// How long an unanswered queue operation may be sent again as it was. Later, the intent is stale (the
/// run has moved on): the person plans it anew from what the queue shows now.
pub const RESEND_WITHIN_SECONDS: f64 = 3600.0;

/// Plans sending again, under its own identifier, an operation whose answer was lost. The queue applies
/// an identifier at most once, so if the first one arrived this one changes nothing. Only queue
/// operations, and only while the intent is recent.
pub fn plan_resend(entry: &crate::audit::Entry, now: f64) -> Option<Plan> {
    if now - entry.at > RESEND_WITHIN_SECONDS {
        return None;
    }
    let request = entry.resend()?;
    let Request::Operate { action, id, .. } = &request else { return None };
    let final_ = matches!(action, Action::Cancel | Action::Withdraw);
    let title = if entry.title.is_empty() { format!("{} {}", entry.action, entry.machine) } else { entry.title.clone() };
    Some(Plan {
        id: id.clone(),
        effect: trf!(
            "Sends again \"{title}\", confirmed earlier and never answered. If the first one arrived, the queue ignores this one.",
            title = title
        ),
        undo: tr(if final_ { later("Cannot be undone, as the first one.") } else { later("As for the first one.") }).to_owned(),
        title: trf!("Send again: {title}", title = title),
        reversibility: if final_ { Reversibility::Final } else { Reversibility::Reversible },
        risk: if final_ { Risk::High } else { Risk::Low },
        preview: None,
        request,
    })
}

fn folder_name(repo: &Path) -> String {
    repo.file_name().map_or_else(|| repo.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Plans the full quality gate: the repository's approved commands, run through this machine's engine.
pub fn plan_gate(repo: &Path) -> Plan {
    let name = folder_name(repo);
    Plan::new(
        Request::Verify { repo: repo.to_path_buf() },
        trf!("Run the quality gate in {name}", name = name),
        trf!(
            "Runs the commands {name} approved (tests, lint, format…) through this machine's engine. It can take long and uses the machine; it changes no file.",
            name = name
        ),
        tr("Nothing to undo: it only judges. It can be cancelled from Executions while it runs.").into(),
        Risk::Medium,
    )
}

/// Plans mutation testing of the critical functions the profile declares.
pub fn plan_mutation(repo: &Path) -> Plan {
    let name = folder_name(repo);
    Plan::new(
        Request::Mutate { repo: repo.to_path_buf() },
        trf!("Mutation testing in {name}", name = name),
        trf!(
            "Breaks the critical functions {name}'s profile declares, one small way at a time, and runs their tests each time. Long and heavy; every change is made on a copy.",
            name = name
        ),
        tr("Nothing to undo: the working tree is not touched. It can be cancelled from Executions.").into(),
        Risk::Medium,
    )
}

/// Plans bringing back the version of a pack kept before this one, or `to`.
pub fn plan_pack_rollback(pack: &str, installed: &str, to: Option<&str>) -> Plan {
    let target = to.map_or_else(|| tr("the version kept before").to_owned(), |v| trf!("version {version}", version = v));
    Plan::new(
        Request::PackRollback { pack: pack.into(), to: to.map(str::to_owned) },
        trf!("Roll pack {pack} back to {target}", pack = pack, target = target),
        trf!(
            "Replaces pack {pack} {installed} on this machine with {target}; {installed} is kept. Repositories follow when they update (forjen update, or apply the fleet).",
            pack = pack,
            installed = installed,
            target = target
        ),
        trf!("Roll back again to {installed}: it stays in the pack's history.", installed = installed),
        Risk::Medium,
    )
}

/// Plans updating the repositories of a fleet that only lag behind, from FORJEN's own dry run.
pub fn plan_fleet_apply(manifest: &Path, dry_run: &str) -> Plan {
    let mut plan = Plan::new(
        Request::FleetApply { manifest: manifest.to_path_buf(), dry_run: false },
        tr("Apply the fleet").into(),
        tr("Updates FORJEN's files in each repository of the fleet that only lags behind. A repository whose profile disagrees with the fleet is left to a person.").into(),
        tr("In each repository, `forjen rollback` undoes the last change FORJEN made there.").into(),
        Risk::Medium,
    );
    plan.preview = Some(dry_run.trim().to_owned());
    plan
}

/// Plans drafting a proposal from an opportunity of the lab's last list.
/// `expect` is the opportunity as FORJEN printed it, where FORJEN offers to check it (`lab-propose-expect`):
/// then the draft is of the opportunity shown or of none, even if the list was read again since.
pub fn plan_propose(number: u32, pack: Option<&str>, summary: &str, expect: Option<String>) -> Plan {
    Plan::new(
        Request::LabPropose { number, pack: pack.map(str::to_owned), expect },
        trf!("Draft a proposal from opportunity {number}", number = number),
        trf!(
            "Drafts a proposal for \"{summary}\" in FORJEN's lab. Nothing installed or published changes: it has to be evaluated, reviewed by a person and published.",
            summary = summary
        ),
        tr("A draft that is not wanted is rejected at review; nothing else to undo.").into(),
        Risk::Low,
    )
}

/// Plans judging a proposal by the suites of its pack. Planned only for this machine, with no organization and
/// so no harness: FORJEN may find no fleet, and the person knows before what a failure would mean.
pub fn plan_evaluate(id: &str) -> Plan {
    Plan::new(
        Request::LabEvaluate(id.into()),
        trf!("Evaluate proposal {id}", id = id),
        tr("Judges the proposal by its pack's suites: its form, its cases and the recorded answers with the skill as it is and as proposed. Writes the evaluation; changes no skill. No organization is chosen, so it runs without a harness: FORJEN may count every description of the pack, and a budget failure that says \"no fleet found\" is then about the folder, not the skill.").into(),
        tr("Nothing to undo: evaluating again replaces the evaluation.").into(),
        Risk::Medium,
    )
}

/// Plans publishing an approved proposal into its pack's source directory.
pub fn plan_publish(id: &str, to: Option<&Path>) -> Plan {
    let place = to.map_or_else(|| tr("the source directory it was drafted against").to_owned(), |p| p.display().to_string());
    Plan::new(
        Request::LabPublish { id: id.into(), to: to.map(Path::to_path_buf) },
        trf!("Publish proposal {id}", id = id),
        trf!(
            "Writes the reviewed skill files into {place}, under a new version of the pack. Nothing installed changes until the pack is added again.",
            place = place
        ),
        tr("The source is under version control: revert the commit, or publish a new proposal.").into(),
        Risk::Medium,
    )
}

/// Plans adopting FORJEN in a repository, from the plan `forjen init --dry-run` printed for it.
pub fn plan_adoption(repo: &Path, mode: AdoptionMode, dry_run: &str) -> Plan {
    let name = folder_name(repo);
    let effect = match mode {
        AdoptionMode::Local => {
            trf!(
                "Writes FORJEN's files into {name}, with the profile kept beside its git data: nothing enters its history (shadow mode).",
                name = name
            )
        }
        AdoptionMode::Versioned => trf!("Writes FORJEN's files into {name}, with forjen.toml in the repository: commit it to share it.", name = name),
    };
    let mut plan = Plan::new(
        Request::Init { repo: repo.to_path_buf(), mode },
        trf!("Adopt FORJEN in {name} ({mode} mode)", name = name, mode = mode.as_str()),
        effect,
        tr("Rollback undoes the last change FORJEN made here; a file changed since is left alone.").into(),
        Risk::Medium,
    );
    plan.preview = Some(dry_run.trim().to_owned());
    plan
}

/// Plans undoing the last change FORJEN made to a working tree.
pub fn plan_rollback(repo: &Path) -> Plan {
    let name = folder_name(repo);
    Plan::new(
        Request::Rollback { repo: repo.to_path_buf() },
        trf!("Roll back FORJEN's last change in {name}", name = name),
        tr("Restores the files FORJEN last wrote here to what they were; files changed since are left alone.").into(),
        tr("Apply the change again (adopt or update).").into(),
        Risk::Medium,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(state: &str) -> Run {
        serde_json::from_str(&format!(
            r#"{{"id":"0123456789abcdef0123456789abcdef","kind":"supervised","state":"{state}","label":"test","priority":0}}"#
        ))
        .unwrap()
    }

    #[test]
    fn only_the_actions_of_the_state_are_offered() {
        assert_eq!(actions_for(&run("queued")), [Action::Withdraw, Action::Priority]);
        assert_eq!(actions_for(&run("running")), [Action::Suspend, Action::Cancel]);
        assert!(actions_for(&run("passed")).is_empty());
        assert!(actions_for(&run("from-the-future")).is_empty());
    }

    #[test]
    fn a_cancel_plan_says_it_is_final_and_shows_the_command() {
        let plan = plan_for_run(&Machine::Local, &run("running"), None, Action::Cancel, None).unwrap();
        assert_eq!(plan.reversibility, Reversibility::Final);
        assert_eq!(plan.risk, Risk::High);
        assert!(plan.acknowledgement().is_some());
        assert!(plan.command_line().starts_with("forjen engine operate cancel --id "));
        assert!(plan.command_line().contains("--run 0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn plans_refuse_what_does_not_apply() {
        assert!(plan_for_run(&Machine::Local, &run("passed"), None, Action::Cancel, None).is_err());
        assert!(plan_for_run(&Machine::Local, &run("queued"), None, Action::Priority, Some("max")).is_err());
        assert!(plan_for_queue(&Machine::Local, Action::Cancel, None).is_err());
        assert!(plan_for_queue(&Machine::Local, Action::Pause, None).is_err(), "a pause must end by itself");
        assert!(plan_for_queue(&Machine::Local, Action::Pause, Some(600)).is_err());
    }

    #[test]
    fn a_priority_plan_carries_its_level() {
        let plan = plan_for_run(&Machine::Remote("legion".into()), &run("queued"), None, Action::Priority, Some("high")).unwrap();
        assert_eq!(plan.risk, Risk::Low);
        assert_eq!(plan.params(), json!({"level": 1}));
        assert!(plan.command_line().ends_with("--remote legion"));
    }

    #[test]
    fn each_plan_has_its_own_identifier() {
        let a = plan_for_queue(&Machine::Local, Action::Pause, Some(30)).unwrap();
        let b = plan_for_queue(&Machine::Local, Action::Pause, Some(30)).unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(a.params(), json!({"minutes": 30}));
    }

    #[test]
    fn adoption_is_planned_from_forjen_s_own_dry_run() {
        let plan = plan_adoption(Path::new("/w/app"), AdoptionMode::Local, "Plan for /w/app:\n  create forjen.toml\n");
        assert!(plan.request().writes());
        assert_eq!(plan.command_line(), "forjen -C /w/app init --yes --mode local");
        assert!(plan.preview.as_deref().unwrap().contains("forjen.toml"));
        assert_eq!(plan_rollback(Path::new("/w/app")).command_line(), "forjen -C /w/app rollback");
    }

    fn run_with(fields: &str) -> Run {
        serde_json::from_str(&format!(r#"{{"id":"0123456789abcdef0123456789abcdef","state":"running","label":"t","priority":0{fields}}}"#)).unwrap()
    }

    #[test]
    fn runs_this_queue_does_not_supervise_are_never_acted_on() {
        let observed = run_with(r#","kind":"observed""#);
        assert_eq!(guard(&observed, None), Err(Blocked::Observed));
        assert!(offered(&observed, None).is_empty());
        assert!(plan_for_run(&Machine::Local, &observed, None, Action::Cancel, None).is_err());
        let synced = run_with(r#","kind":"supervised","origin":"legion","log":"remote""#);
        assert_eq!(guard(&synced, Some("m5")), Err(Blocked::Elsewhere("legion".into())));
        let elsewhere = run_with(r#","kind":"supervised","origin":"legion""#);
        assert_eq!(guard(&run_with(""), None), Err(Blocked::UnknownProvenance));
        assert!(guard(&elsewhere, Some("m5")).is_err());
        assert!(guard(&elsewhere, Some("legion")).is_ok(), "on its own machine it is acted on");
        assert!(guard(&elsewhere, None).is_ok(), "an unknown home does not block a supervised run");
    }

    #[test]
    fn every_change_is_planned_with_a_risk_and_verify_and_mutate_are_changes() {
        let repo = Path::new("/w/app");
        for plan in [plan_gate(repo), plan_mutation(repo), plan_pack_rollback("team", "1.2.0", None), plan_evaluate("p1"), plan_publish("p1", None)] {
            assert!(plan.request().writes(), "{}", plan.title);
            assert_eq!(plan.risk, Risk::Medium, "{}", plan.title);
            assert!(plan.acknowledgement().is_none());
        }
        assert!(plan_evaluate("p1").effect.contains("no fleet found"), "what a failure without a harness means is said before");
        assert_eq!(plan_gate(repo).command_line(), "forjen -C /w/app verify --json");
        assert_eq!(plan_pack_rollback("team", "1.2.0", Some("1.1.0")).command_line(), "forjen pack rollback team --to 1.1.0");
        assert_eq!(plan_propose(3, Some("team"), "x", None).risk, Risk::Low);
        let fleet = plan_fleet_apply(Path::new("/w/fleet.toml"), "would update api\n");
        assert_eq!(fleet.command_line(), "forjen fleet apply --yes --manifest /w/fleet.toml");
        assert!(fleet.preview.is_some());
    }
}

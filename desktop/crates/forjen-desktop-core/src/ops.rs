//! Operations on a queue: planned and shown before anything is sent, confirmed by the person, sent once
//! under an identifier that makes a retry harmless, and written down. The queue decides; the desktop
//! never assumes an operation worked until FORJEN says so.

use forjen_contract::run::RunState;
use serde_json::{Value, json};

use std::path::Path;

use crate::model::run::{Named, Run};
use crate::request::{Action, AdoptionMode, Machine, OperationId, Request};

/// How hard an operation is to take back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reversibility {
    /// Another operation undoes it (suspend/continue, pause/resume, a priority).
    Reversible,
    /// What it stops cannot be resumed: the work has to be asked for again.
    Final,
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
    /// What FORJEN itself said it would do (a dry run), when it can say it.
    pub preview: Option<String>,
}

impl Plan {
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
pub const PAUSE_MINUTES: std::ops::RangeInclusive<u32> = 1..=120;

/// Plans an operation on one run.
pub fn plan_for_run(machine: &Machine, run: &Run, action: Action, priority: Option<&str>) -> Result<Plan, String> {
    if !actions_for(run).contains(&action) {
        return Err(format!("{} does not apply to a run that is {}", action.as_str(), run.state_text()));
    }
    let name = run_name(run);
    let on = format!("on {}", machine.name());
    let (title, effect, undo, reversibility, params) = match action {
        Action::Cancel => (
            format!("Cancel {name}"),
            format!("Stops {name} {on} and everything it started. Its result will be `cancelled`."),
            "Cannot be undone: the work has to be asked for again.".to_owned(),
            Reversibility::Final,
            Value::Null,
        ),
        Action::Withdraw => (
            format!("Withdraw {name}"),
            format!("Takes {name} out of the queue {on} before it starts. Nothing of it will run."),
            "Cannot be undone: the work has to be asked for again.".to_owned(),
            Reversibility::Final,
            Value::Null,
        ),
        Action::Suspend => (
            format!("Suspend {name}"),
            format!("Stops {name} in place {on}. It keeps its reservation of the machine."),
            "Continue it later.".to_owned(),
            Reversibility::Reversible,
            Value::Null,
        ),
        Action::Continue => {
            (format!("Continue {name}"), format!("Lets {name} go on {on}."), "Suspend it again.".to_owned(), Reversibility::Reversible, Value::Null)
        }
        Action::Priority => {
            let (word, level) = priority.and_then(priority_level).ok_or("priority must be low, normal, high or urgent")?;
            (
                format!("Priority {word} for {name}"),
                format!("Moves {name} in the queue {on} to priority {word} ({level})."),
                format!("Set its priority back (it is {} now).", priority_word(run.priority)),
                Reversibility::Reversible,
                json!({ "level": level }),
            )
        }
        Action::Pause | Action::Resume => return Err("not an operation on a run".into()),
    };
    let id = OperationId::generate();
    let request = Request::Operate { machine: machine.clone(), action, run: Some(run.id.clone()), id: id.clone(), params };
    Ok(Plan { id, request, title, effect, undo, reversibility, preview: None })
}

/// Plans holding or releasing new admissions on a machine.
pub fn plan_for_queue(machine: &Machine, action: Action, minutes: Option<u32>) -> Result<Plan, String> {
    let on = machine.name();
    let (title, effect, undo, params) = match action {
        Action::Pause => {
            let minutes = minutes.filter(|m| PAUSE_MINUTES.contains(m)).ok_or("a pause lasts from 1 to 120 minutes")?;
            (
                format!("Pause the queue on {on}"),
                format!("Holds new admissions on {on} for {minutes} min; it ends by itself. Runs already going continue."),
                "Resume the queue, or let the pause end.".to_owned(),
                json!({ "minutes": minutes }),
            )
        }
        Action::Resume => (format!("Resume the queue on {on}"), format!("Admits new runs on {on} again."), "Pause it again.".to_owned(), Value::Null),
        _ => return Err("not an operation on a queue".into()),
    };
    let id = OperationId::generate();
    let request = Request::Operate { machine: machine.clone(), action, run: None, id: id.clone(), params };
    Ok(Plan { id, request, title, effect, undo, reversibility: Reversibility::Reversible, preview: None })
}

/// Plans sending again, under its own identifier, an operation whose answer was lost. The queue applies
/// an identifier at most once, so if the first one arrived this one changes nothing.
pub fn plan_resend(entry: &crate::audit::Entry) -> Option<Plan> {
    let request = entry.resend()?;
    let Request::Operate { action, id, .. } = &request else { return None };
    let reversibility = if matches!(action, Action::Cancel | Action::Withdraw) { Reversibility::Final } else { Reversibility::Reversible };
    let title = if entry.title.is_empty() { format!("{} {}", entry.action, entry.machine) } else { entry.title.clone() };
    Some(Plan {
        id: id.clone(),
        effect: format!("Sends again \"{title}\", confirmed earlier and never answered. If the first one arrived, the queue ignores this one."),
        undo: if reversibility == Reversibility::Final {
            "Cannot be undone, as the first one.".to_owned()
        } else {
            "As for the first one.".to_owned()
        },
        title: format!("Send again: {title}"),
        reversibility,
        preview: None,
        request,
    })
}

/// Plans adopting FORJEN in a repository, from the plan `forjen init --dry-run` printed for it.
pub fn plan_adoption(repo: &Path, mode: AdoptionMode, dry_run: &str) -> Plan {
    let name = repo.file_name().map_or_else(|| repo.display().to_string(), |n| n.to_string_lossy().into_owned());
    let effect = match mode {
        AdoptionMode::Local => {
            format!("Writes FORJEN's files into {name}, with the profile kept beside its git data: nothing enters its history (shadow mode).")
        }
        AdoptionMode::Versioned => format!("Writes FORJEN's files into {name}, with forjen.toml in the repository: commit it to share it."),
    };
    Plan {
        id: OperationId::generate(),
        request: Request::Init { repo: repo.to_path_buf(), mode },
        title: format!("Adopt FORJEN in {name} ({} mode)", mode.as_str()),
        effect,
        undo: "Rollback undoes the last change FORJEN made here; a file changed since is left alone.".into(),
        reversibility: Reversibility::Reversible,
        preview: Some(dry_run.trim().to_owned()),
    }
}

/// Plans undoing the last change FORJEN made to a working tree.
pub fn plan_rollback(repo: &Path) -> Plan {
    let name = repo.file_name().map_or_else(|| repo.display().to_string(), |n| n.to_string_lossy().into_owned());
    Plan {
        id: OperationId::generate(),
        request: Request::Rollback { repo: repo.to_path_buf() },
        title: format!("Roll back FORJEN's last change in {name}"),
        effect: "Restores the files FORJEN last wrote here to what they were; files changed since are left alone.".into(),
        undo: "Apply the change again (adopt or update).".into(),
        reversibility: Reversibility::Reversible,
        preview: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(state: &str) -> Run {
        serde_json::from_str(&format!(r#"{{"id":"0123456789abcdef0123456789abcdef","state":"{state}","label":"test","priority":0}}"#)).unwrap()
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
        let plan = plan_for_run(&Machine::Local, &run("running"), Action::Cancel, None).unwrap();
        assert_eq!(plan.reversibility, Reversibility::Final);
        assert!(plan.command_line().starts_with("forjen engine operate cancel --id "));
        assert!(plan.command_line().contains("--run 0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn plans_refuse_what_does_not_apply() {
        assert!(plan_for_run(&Machine::Local, &run("passed"), Action::Cancel, None).is_err());
        assert!(plan_for_run(&Machine::Local, &run("queued"), Action::Priority, Some("max")).is_err());
        assert!(plan_for_queue(&Machine::Local, Action::Cancel, None).is_err());
        assert!(plan_for_queue(&Machine::Local, Action::Pause, None).is_err(), "a pause must end by itself");
        assert!(plan_for_queue(&Machine::Local, Action::Pause, Some(600)).is_err());
    }

    #[test]
    fn a_priority_plan_carries_its_level() {
        let plan = plan_for_run(&Machine::Remote("legion".into()), &run("queued"), Action::Priority, Some("high")).unwrap();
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
}

//! The collectors read transcripts of each agent (`fixtures/`, written in their formats) and keep only
//! what the contract allows: numbers, names of tools and skills, and the shapes of commands.

use forjen_contract::lab::Availability;
use forjen_contract::lab::{CommandKind, Outcome, Step};
use forjen_lab::collect::{Context, claude, codex};

const CLAUDE: &str = include_str!("fixtures/claude-session.jsonl");
const CODEX: &str = include_str!("fixtures/codex-rollout.jsonl");

fn commands(session: &forjen_contract::lab::Session) -> Vec<(String, CommandKind, Option<f64>, Option<bool>)> {
    session
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Command { shape, kind, seconds, failed, .. } => Some((shape.clone(), *kind, *seconds, *failed)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_claude_code_session_keeps_numbers_and_shapes() {
    let session = claude::read(CLAUDE, &Context::plain()).expect("a session");
    assert_eq!(session.id, "claude-code:S1");
    assert_eq!((session.branch.as_str(), session.task.as_str()), (forjen_lab::collect::digest("feat/ABC-12-retry").as_str(), "ABC-12"));
    assert_eq!(session.outcome, Outcome::Completed);
    let opus = session.models.iter().find(|m| m.model == "claude-opus-5-5").expect("opus");
    assert_eq!(opus.turns, 5, "one reply written as two records counts once");
    assert_eq!(opus.tokens.input, 135);
    assert_eq!(session.skills(), vec![("api", "")]);
    let shapes: Vec<(String, CommandKind)> = commands(&session).into_iter().map(|(shape, kind, ..)| (shape, kind)).collect();
    assert_eq!(shapes, vec![("cargo test".to_string(), CommandKind::Verify), ("cargo test".to_string(), CommandKind::Verify)]);
    assert!(commands(&session).iter().all(|c| c.2 == Some(120.0)), "{:?}", commands(&session));
    assert_eq!(session.tools.get("Read").map(|t| t.errors), Some(1));
    assert!(session.steps.iter().any(|s| matches!(s, Step::Edit { .. })));
}

#[test]
fn a_codex_session_keeps_numbers_and_shapes() {
    let session = codex::read(CODEX, &Context::plain()).expect("a session");
    assert_eq!(session.id, "codex:019a-codex-1");
    assert_eq!(session.repo, "web");
    assert_eq!(session.outcome, Outcome::Completed);
    assert_eq!(session.tokens().cache_read, 1000);
    let seen = commands(&session);
    assert_eq!(seen.iter().map(|c| c.1).collect::<Vec<_>>(), vec![CommandKind::Rebase, CommandKind::Verify]);
    assert_eq!(seen.iter().map(|c| c.3).collect::<Vec<_>>(), vec![Some(true), Some(true)], "exit codes 1 and 137 are failures");
    assert!(session.steps.iter().any(|s| matches!(s, Step::Command { signals, .. } if signals.iter().any(|x| x == "killed"))));
}

#[test]
fn nothing_a_person_or_a_command_said_is_kept() {
    for session in [claude::read(CLAUDE, &Context::plain()).unwrap(), codex::read(CODEX, &Context::plain()).unwrap()] {
        let kept = serde_json::to_string(&session).unwrap();
        for said in [
            "hunter2",
            "postgres://",
            "retry_backoff",
            "DB_PASSWORD",
            "Fix the retry",
            "backs off",
            "retry.rs",
            "/work/",
            "CONFLICT",
            "origin/main",
            "feat/ABC-12-retry",
        ] {
            assert!(!kept.contains(said), "{said:?} was kept: {kept}");
        }
    }
}

#[test]
fn what_was_available_is_kept_only_when_looked_at_near_the_session() {
    let ended = claude::read(CLAUDE, &Context::plain()).expect("a session").ended;
    let read = |at: f64, how: Availability| {
        let api = forjen_contract::lab::SkillRef { name: "api".into(), digest: "v2".into(), ..Default::default() };
        let available = move |_: &str, _: &str, id: &str| (id == "S1").then(|| (vec![api.clone()], at, how));
        let ctx = Context { available: &available, ..Context::plain() };
        claude::read(CLAUDE, &ctx).expect("a session")
    };
    let read_at = |at: f64| read(at, Availability::Inferred);
    let fresh = read_at(ended + 3600.0);
    assert_eq!(fresh.availability, Some(Availability::Inferred));
    assert_eq!((fresh.available.len(), fresh.skills()), (1, vec![("api", "v2")]), "read the same day: the version invoked is known");
    let stale = read_at(ended + 30.0 * 86_400.0);
    assert!(stale.available.is_empty() && stale.available_at.is_none(), "a month later it says what is there now, not then");
    assert_eq!(stale.skills(), vec![("api", "")], "an old invocation is not credited to today's version");
    // Recorded when the session started, it is what the session had, however late the session is read.
    let recorded = read(ended - 7200.0, Availability::Observed);
    let late = read(ended + 30.0 * 86_400.0, Availability::Observed);
    assert_eq!((recorded.availability, recorded.skills()), (Some(Availability::Observed), vec![("api", "v2")]));
    assert_eq!(late.available.len(), 1, "an inventory is kept whatever its age: it was taken then");
}

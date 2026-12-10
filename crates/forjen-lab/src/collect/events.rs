//! Skill-use events another tool logged (one JSON object per line: `ts`, `skill`, `session`, `repo`,
//! optionally `version` and `via`). A log like this outlives the agents' own transcripts, which some agents
//! delete after a while: its events are folded into the sessions they belong to, and those whose session
//! is not known become sessions of their own.

use std::collections::BTreeMap;

use forjen_contract::lab::{Session, Step};
use serde_json::Value;

use crate::time;

pub const SOURCE: &str = "skill-events";

/// Two records of the same skill this close are one use seen twice.
pub const SAME_USE_SECONDS: f64 = 5.0;

/// One logged use of a skill.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub at: f64,
    pub session: String,
    pub repo: String,
    pub skill: String,
    pub version: String,
}

/// The events of a log. A line that is not one is skipped; `prefixes` are the names of commands the
/// agent has itself (`/model`), which are not skills.
pub fn read(text: &str, known: &dyn Fn(&str) -> bool) -> Vec<Event> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Ok(record) = serde_json::from_str::<Value>(line) else { continue };
        let field = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let skill = field("skill");
        let Some(at) = time::parse(&field("ts")) else { continue };
        // A slash command is a skill only when it names one, or a plugin's (`plugin:name`).
        if skill.is_empty() || (field("via") == "slash" && !skill.contains(':') && !known(&skill)) {
            continue;
        }
        out.push(Event { at, session: field("session"), repo: field("repo"), skill, version: field("version") });
    }
    out
}

/// Whether the event names the agent session of one of `sessions`, whatever its source.
pub fn names_a_session(sessions: &[Session], event: &Event) -> bool {
    sessions.iter().any(|s| owns(s, event))
}

fn owns(session: &Session, event: &Event) -> bool {
    !event.session.is_empty() && session.id.split_once(':').is_some_and(|(_, id)| id == event.session)
}

/// Adds each event to the session of any source whose agent id it names, unless that session already
/// shows the skill; the rest become sessions of the `skill-events` source.
pub fn fold(sessions: &mut Vec<Session>, events: &[Event]) {
    let mut orphans: BTreeMap<String, Session> = BTreeMap::new();
    for event in events {
        let owner = sessions.iter_mut().find(|s| owns(s, event));
        let step = Step::Skill { at: event.at, name: event.skill.clone(), version: event.version.clone() };
        match owner {
            Some(session) => {
                // The transcript and the log may both have seen one invocation: within a few seconds, it
                // is one. Two invocations apart in time are two.
                let seen = |s: &Step| matches!(s, Step::Skill { name, at, .. } if *name == event.skill && (at - event.at).abs() <= SAME_USE_SECONDS);
                if !session.steps.iter().any(seen) {
                    session.steps.push(step);
                    session.steps.sort_by(|a, b| a.at().total_cmp(&b.at()));
                }
            }
            None => {
                let key = if event.session.is_empty() { format!("{}@{}", event.skill, event.at) } else { event.session.clone() };
                let session = orphans.entry(key.clone()).or_insert_with(|| Session {
                    schema: forjen_contract::SCHEMA,
                    id: format!("{SOURCE}:{key}"),
                    source: SOURCE.into(),
                    started: event.at,
                    ended: event.at,
                    repo: event.repo.clone(),
                    ..Session::default()
                });
                session.started = session.started.min(event.at);
                session.ended = session.ended.max(event.at);
                session.steps.push(step);
            }
        }
    }
    sessions.extend(orphans.into_values());
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = r#"{"ts": "2026-12-08T16:20:41Z", "repo": "app", "skill": "release", "via": "model", "session": "s1"}
{"ts": "2026-12-08T16:21:00Z", "repo": "app", "skill": "model", "via": "slash", "session": "s1"}
{"ts": "2026-12-08T16:22:00Z", "repo": "app", "skill": "rein:ship", "via": "slash", "session": "s2"}
not json
{"ts": "2026-12-08T16:23:00Z", "repo": "app", "skill": "release", "via": "model", "session": "s1"}"#;

    #[test]
    fn reads_skills_and_leaves_the_agents_own_commands_out() {
        let events = read(LOG, &|name| name == "release");
        let skills: Vec<&str> = events.iter().map(|e| e.skill.as_str()).collect();
        assert_eq!(skills, ["release", "rein:ship", "release"]);
    }

    #[test]
    fn folds_events_into_their_sessions_once() {
        let mut sessions = vec![Session { id: "claude-code:s1".into(), source: "claude-code".into(), ..Session::default() }];
        fold(&mut sessions, &read(LOG, &|name| name == "release"));
        assert_eq!(sessions.len(), 2, "s1 is known; s2 becomes a session of its own");
        assert_eq!(sessions[0].skills(), [("release", "")]);
        let uses = |s: &Session| s.steps.iter().filter(|step| matches!(step, Step::Skill { .. })).count();
        assert_eq!(uses(&sessions[0]), 2, "two uses minutes apart are two invocations");
        fold(&mut sessions, &read(LOG, &|name| name == "release"));
        assert_eq!((sessions.len(), uses(&sessions[0])), (2, 2), "the same log folded again adds no session and no use");
        assert_eq!(sessions[1].id, "skill-events:s2");
        assert_eq!(sessions[1].skills(), [("rein:ship", "")]);
    }
}

//! What harness.toml's `[policy]` asks of a repository's profile, and where a profile says otherwise (D6:
//! `policy:<repo>:<what>`). The profile stays the repository's: a contradiction is reported, never fixed.

use forjen_contract::harness::Policy;
use forjen_contract::profile::{Mode, Profile};

/// `(what, why)` for each part of the policy the profile contradicts. `what` is the last part of the
/// conflict id: `mode`, `agents`, `packs` or `hooks`.
pub fn contradictions(policy: &Policy, profile: &Profile) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if let Some(mode) = policy.mode
        && profile.harness.mode != mode
    {
        out.push(("mode", format!("the policy says mode {}, its profile says {}", mode_name(mode), mode_name(profile.harness.mode))));
    }
    if let Some(allowed) = &policy.agents {
        let outside: Vec<&String> = profile.harness.agents.iter().filter(|a| !allowed.contains(a)).collect();
        if !outside.is_empty() {
            out.push(("agents", format!("the policy allows the agents {allowed:?}, its profile also lists {outside:?}")));
        }
    }
    let missing: Vec<&String> = policy.packs.iter().filter(|p| !profile.harness.packs.contains(p)).collect();
    if !missing.is_empty() {
        out.push(("packs", format!("the policy requires the packs {missing:?}, its profile lists {:?}", profile.harness.packs)));
    }
    if let Some(hooks) = policy.hooks
        && profile.harness.hooks != hooks
    {
        out.push(("hooks", format!("the policy says hooks = {hooks}, its profile says hooks = {}", profile.harness.hooks)));
    }
    out
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Versioned => "versioned",
        Mode::Local => "local",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(text: &str) -> Profile {
        Profile::from_toml(&format!("schema = 1\n\n[harness]\n{text}")).unwrap()
    }

    #[test]
    fn a_profile_is_judged_part_by_part() {
        let policy = Policy { mode: Some(Mode::Versioned), agents: Some(vec!["claude".into()]), packs: vec!["acme".into()], hooks: None };
        assert!(contradictions(&policy, &profile("agents = [\"claude\"]\npacks = [\"core\", \"acme\"]\n")).is_empty());
        let found = contradictions(&policy, &profile("mode = \"local\"\nagents = [\"claude\", \"codex\"]\n"));
        let whats: Vec<&str> = found.iter().map(|(what, _)| *what).collect();
        assert_eq!(whats, ["mode", "agents", "packs"]);
        assert!(contradictions(&Policy::default(), &profile("mode = \"local\"\n")).is_empty());
    }

    #[test]
    fn a_policy_without_hooks_is_contradicted_by_a_profile_with_them() {
        let policy = Policy { hooks: Some(false), ..Policy::default() };
        let found = contradictions(&policy, &profile("mode = \"local\"\n"));
        assert_eq!(found.iter().map(|(what, _)| *what).collect::<Vec<_>>(), ["hooks"]);
        assert!(contradictions(&policy, &profile("hooks = false\n")).is_empty());
    }
}

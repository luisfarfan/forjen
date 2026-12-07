//! What a change does to the policy itself, classified mechanically by its direction. A change may not
//! loosen the rules it is judged by: the policy in force is the one of the base, and a loosening only
//! enters through a change that touches nothing but policy and says who decided it and why.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::finding::{Finding, State};
use forjen_contract::profile::Profile;
use forjen_contract::report::{PolicyDelta, PolicyDirection};

use crate::lang::Languages;

use PolicyDirection::{Loosens, Neutral, Tightens};

pub const PROFILE_FILE: &str = "forjen.toml";

fn delta(
    what: impl Into<String>,
    direction: PolicyDirection,
    detail: impl Into<String>,
) -> PolicyDelta {
    PolicyDelta {
        what: what.into(),
        direction,
        detail: detail.into(),
    }
}

/// Lists that grow in one direction: `(name, base, head, direction when an item is added)`.
fn lists(
    out: &mut Vec<PolicyDelta>,
    name: &str,
    base: &[String],
    head: &[String],
    added: PolicyDirection,
) {
    let (old, new): (BTreeSet<&String>, BTreeSet<&String>) =
        (base.iter().collect(), head.iter().collect());
    let removed = if added == Loosens { Tightens } else { Loosens };
    for item in new.difference(&old) {
        out.push(delta(name, added, format!("added {item}")));
    }
    for item in old.difference(&new) {
        out.push(delta(name, removed, format!("removed {item}")));
    }
}

pub fn deltas(base: &Profile, head: &Profile, languages: &Languages) -> Vec<PolicyDelta> {
    let mut out = Vec::new();
    // An empty include means "everything": going from a list to nothing widens the scope.
    match (
        base.sources.include.is_empty(),
        head.sources.include.is_empty(),
    ) {
        (true, false) => out.push(delta(
            "sources.include",
            Loosens,
            "the measured code is now limited to a list",
        )),
        (false, true) => out.push(delta(
            "sources.include",
            Tightens,
            "everything is measured now",
        )),
        _ => lists(
            &mut out,
            "sources.include",
            &base.sources.include,
            &head.sources.include,
            Tightens,
        ),
    }
    lists(
        &mut out,
        "sources.exclude",
        &base.sources.exclude,
        &head.sources.exclude,
        Loosens,
    );
    lists(
        &mut out,
        "sources.tests",
        &base.sources.tests,
        &head.sources.tests,
        Loosens,
    );
    lists(
        &mut out,
        "sources.generated",
        &base.sources.generated,
        &head.sources.generated,
        Loosens,
    );
    limits(&mut out, base, head, languages);
    rules(&mut out, base, head);
    checks(&mut out, base, head);
    let key = |p: &forjen_contract::profile::Protected| {
        format!("{} {} {:?} {}", p.path, p.regex, p.direction, p.items)
    };
    lists(
        &mut out,
        "protected",
        &base.protected.iter().map(key).collect::<Vec<_>>(),
        &head.protected.iter().map(key).collect::<Vec<_>>(),
        Tightens,
    );
    let forbidden = |p: &Profile| {
        p.boundaries
            .iter()
            .flat_map(|b| {
                b.forbidden
                    .iter()
                    .map(|f| format!("{} -> {}", f.from, f.to))
            })
            .collect::<Vec<_>>()
    };
    lists(
        &mut out,
        "boundaries.forbidden",
        &forbidden(base),
        &forbidden(head),
        Tightens,
    );
    let components = |p: &Profile| {
        p.boundaries
            .as_ref()
            .map(|b| (b.components.clone(), b.roots.clone()))
    };
    if components(base) != components(head) {
        out.push(delta("boundaries.component", Neutral, "components or import roots changed: boundaries are judged with the new map from the next change"));
    }
    let exception = |e: &forjen_contract::profile::Exception| {
        format!(
            "{} {} {} until {} max {:?}",
            e.rule, e.path, e.entity, e.expires, e.max
        )
    };
    lists(
        &mut out,
        "exception",
        &base.exceptions.iter().map(exception).collect::<Vec<_>>(),
        &head.exceptions.iter().map(exception).collect::<Vec<_>>(),
        Loosens,
    );
    let source = |f: &forjen_contract::profile::FindingsSource| {
        format!("{} `{}` blocking={}", f.tool, f.run, f.blocking)
    };
    lists(
        &mut out,
        "findings",
        &base.findings.iter().map(source).collect::<Vec<_>>(),
        &head.findings.iter().map(source).collect::<Vec<_>>(),
        Tightens,
    );
    if base.project.integration_branch != head.project.integration_branch {
        out.push(delta(
            "project.integration_branch",
            Loosens,
            "the base of every change moves",
        ));
    }
    if base.harness != head.harness {
        out.push(delta("harness", Neutral, "agents, packs or mode changed"));
    }
    out
}

fn limits(out: &mut Vec<PolicyDelta>, base: &Profile, head: &Profile, languages: &Languages) {
    let mut keys: BTreeSet<(String, String, String)> = BTreeSet::new();
    for profile in [base, head] {
        for (lang, kinds) in &profile.limits {
            for (kind, metrics) in kinds {
                keys.extend(
                    metrics
                        .keys()
                        .map(|m| (lang.clone(), kind.clone(), m.clone())),
                );
            }
        }
    }
    for (lang, kind, metric) in keys {
        let default = languages
            .by_name(&lang)
            .and_then(|l| l.def.limits.get(&kind))
            .and_then(|l| l.get(&metric))
            .copied();
        let value = |p: &Profile| {
            p.limits
                .get(&lang)
                .and_then(|k| k.get(&kind))
                .and_then(|m| m.get(&metric))
                .copied()
                .or(default)
        };
        let what = format!("limits.{lang}.{kind}.{metric}");
        match (value(base), value(head)) {
            (Some(old), Some(new)) if new > old => {
                out.push(delta(what, Loosens, format!("{old} → {new}")))
            }
            (Some(old), Some(new)) if new < old => {
                out.push(delta(what, Tightens, format!("{old} → {new}")))
            }
            (None, Some(new)) => out.push(delta(what, Tightens, format!("new limit {new}"))),
            (Some(old), None) => out.push(delta(what, Loosens, format!("limit {old} removed"))),
            _ => {}
        }
    }
}

fn rules(out: &mut Vec<PolicyDelta>, base: &Profile, head: &Profile) {
    let names: BTreeSet<&String> = base.rules.keys().chain(head.rules.keys()).collect();
    for name in names {
        let (old, new) = (base.rule(name), head.rule(name));
        let what = format!("rules.{name}");
        for (label, before, after) in [
            ("enabled", old.enabled, new.enabled),
            ("blocking", old.blocking, new.blocking),
        ] {
            if before != after {
                out.push(delta(
                    &what,
                    if after { Tightens } else { Loosens },
                    format!("{label}: {before} → {after}"),
                ));
            }
        }
        if old.min_lines != new.min_lines {
            let looser = new.min_lines.unwrap_or(0) > old.min_lines.unwrap_or(0);
            out.push(delta(
                &what,
                if looser { Loosens } else { Tightens },
                format!("min_lines: {:?} → {:?}", old.min_lines, new.min_lines),
            ));
        }
        if old.tests != new.tests {
            out.push(delta(
                &what,
                if new.tests == Some(true) {
                    Tightens
                } else {
                    Loosens
                },
                format!("tests: {:?} → {:?}", old.tests, new.tests),
            ));
        }
    }
}

fn checks(out: &mut Vec<PolicyDelta>, base: &Profile, head: &Profile) {
    let old: BTreeMap<&String, _> = base.checks.iter().map(|c| (&c.id, c)).collect();
    let new: BTreeMap<&String, _> = head.checks.iter().map(|c| (&c.id, c)).collect();
    for (id, check) in &new {
        let what = format!("check.{id}");
        let Some(before) = old.get(id) else {
            out.push(delta(what, Tightens, format!("new check `{}`", check.run)));
            continue;
        };
        if before.required && !check.required {
            out.push(delta(&what, Loosens, "no longer required"));
        } else if !before.required && check.required {
            out.push(delta(&what, Tightens, "now required"));
        }
        if before.quarantine.is_none() && check.quarantine.is_some() {
            out.push(delta(
                &what,
                Loosens,
                "quarantined: its failure no longer blocks",
            ));
        } else if before.quarantine.is_some() && check.quarantine.is_none() {
            out.push(delta(&what, Tightens, "out of quarantine"));
        } else if before.quarantine.as_ref().map(|q| &q.expires)
            < check.quarantine.as_ref().map(|q| &q.expires)
        {
            out.push(delta(&what, Loosens, "quarantine extended"));
        }
        if (before.canary.is_some() && check.canary.is_none())
            || (before.signature.is_some() && check.signature.is_none())
        {
            out.push(delta(
                &what,
                Loosens,
                "the proof that it works (canary or signature) was removed",
            ));
        }
        if before.run != check.run
            || before.cwd != check.cwd
            || before.canary != check.canary
            || before.signature != check.signature
        {
            out.push(delta(
                &what,
                Neutral,
                "the command or its proof changed: it must be seen working again",
            ));
        }
        if before.accept_exit_code.is_empty() && !check.accept_exit_code.is_empty() {
            out.push(delta(&what, Loosens, "now judged by its exit code alone"));
        }
        if before.paths != check.paths {
            let direction = if !before.paths.is_empty() && check.paths.is_empty() {
                Tightens
            } else {
                Loosens
            };
            out.push(delta(
                &what,
                direction,
                "the files that make it run changed",
            ));
        }
    }
    for (id, check) in &old {
        if !new.contains_key(id) {
            out.push(delta(
                format!("check.{id}"),
                if check.required { Loosens } else { Neutral },
                "removed",
            ));
        }
    }
}

/// The findings a policy change produces. A loosening is accepted only when the change touches no
/// measured code and adds a `[[policy_change]]` entry with a date, an owner and a reason.
pub fn judge(
    deltas: &[PolicyDelta],
    base: &Profile,
    head: Option<&Profile>,
    touches_measured_code: bool,
) -> Vec<Finding> {
    let Some(head) = head else {
        let mut finding = Finding::new("policy-loosening", PROFILE_FILE, 1, "", State::New);
        finding.detail = "the profile was removed: every rule would stop applying".into();
        return vec![finding];
    };
    let loosened: Vec<&PolicyDelta> = deltas.iter().filter(|d| d.direction == Loosens).collect();
    if loosened.is_empty() {
        return Vec::new();
    }
    let recorded = head.policy_changes.iter().any(|entry| {
        !base.policy_changes.contains(entry)
            && ![&entry.date, &entry.owner, &entry.reason]
                .iter()
                .any(|field| field.trim().is_empty())
    });
    let mut problems = Vec::new();
    if touches_measured_code {
        problems.push("it comes with code changes: a loosening goes alone, in a change that touches only policy");
    }
    if !recorded {
        problems.push("it has no new [[policy_change]] entry with date, owner and reason");
    }
    if problems.is_empty() {
        return Vec::new();
    }
    loosened
        .into_iter()
        .map(|d| {
            let mut finding =
                Finding::new("policy-loosening", PROFILE_FILE, 1, &d.what, State::New);
            finding.detail = format!("{}; {}", d.detail, problems.join("; "));
            finding
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(text: &str) -> Profile {
        Profile::from_toml(&format!("schema = 1\n{text}")).unwrap()
    }

    fn directions(base: &str, head: &str) -> Vec<(String, PolicyDirection)> {
        deltas(&profile(base), &profile(head), &Languages::core())
            .into_iter()
            .map(|d| (d.what, d.direction))
            .collect()
    }

    #[test]
    fn classifies_by_direction() {
        assert_eq!(
            directions("", "[limits.python.source]\ncyclomatic = 20\n"),
            [("limits.python.source.cyclomatic".to_string(), Loosens)]
        );
        assert_eq!(
            directions("", "[limits.python.source]\ncyclomatic = 10\n"),
            [("limits.python.source.cyclomatic".to_string(), Tightens)]
        );
        assert_eq!(
            directions("", "[sources]\nexclude = [\"legacy/**\"]\n"),
            [("sources.exclude".to_string(), Loosens)]
        );
        assert_eq!(
            directions("", "[rules.duplication]\nenabled = false\n"),
            [("rules.duplication".to_string(), Loosens)]
        );
        assert_eq!(
            directions("", "[rules.duplication]\nblocking = false\n"),
            [("rules.duplication".to_string(), Loosens)]
        );
        let check = "[[check]]\nid = \"test\"\nkind = \"test\"\nrun = \"pytest\"\n";
        assert_eq!(
            directions("", check),
            [("check.test".to_string(), Tightens)]
        );
        assert_eq!(directions(check, ""), [("check.test".to_string(), Loosens)]);
        assert_eq!(
            directions(check, &format!("{check}required = false\n")),
            [("check.test".to_string(), Loosens)]
        );
        assert_eq!(
            directions(check, &check.replace("pytest", "true")),
            [("check.test".to_string(), Neutral)]
        );
        assert!(directions("", "").is_empty());
    }

    #[test]
    fn a_loosening_goes_alone_and_signed() {
        let base = profile("");
        let loose = "[limits.python.source]\ncyclomatic = 20\n";
        let signed = format!(
            "{loose}[[policy_change]]\ndate = \"2026-06-01\"\nowner = \"lead\"\nreason = \"parser tables\"\n"
        );
        let run = |head: &str, code: bool| {
            let head = profile(head);
            judge(
                &deltas(&base, &head, &Languages::core()),
                &base,
                Some(&head),
                code,
            )
            .len()
        };
        assert_eq!(run(loose, false), 1, "unsigned");
        assert_eq!(run(&signed, true), 1, "signed but mixed with code");
        assert_eq!(run(&signed, false), 0, "signed and alone");
        assert_eq!(
            run("[limits.python.source]\ncyclomatic = 10\n", true),
            0,
            "tightening needs nothing"
        );
        assert_eq!(
            judge(&[], &base, None, false).len(),
            1,
            "deleting the profile is the widest loosening"
        );
    }
}

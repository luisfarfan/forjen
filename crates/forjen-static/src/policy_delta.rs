//! What a change does to the policy itself, classified mechanically by its direction. A change may not
//! loosen the rules it is judged by: the policy in force is the one of the base, and a loosening only
//! enters through a change that touches nothing but policy and says who decided it and why.

use std::collections::{BTreeMap, BTreeSet};

use forjen_contract::finding::{Finding, State};
use forjen_contract::profile::{Mutation, Profile, Rule};
use forjen_contract::report::{PolicyDelta, PolicyDirection};

use crate::lang::Languages;

use PolicyDirection::{Loosens, Neutral, Tightens};

pub const PROFILE_FILE: &str = "forjen.toml";

fn delta(what: impl Into<String>, direction: PolicyDirection, detail: impl Into<String>) -> PolicyDelta {
    PolicyDelta { what: what.into(), direction, detail: detail.into() }
}

/// Lists that grow in one direction: `(name, base, head, direction when an item is added)`.
fn lists(out: &mut Vec<PolicyDelta>, name: &str, base: &[String], head: &[String], added: PolicyDirection) {
    let (old, new): (BTreeSet<&String>, BTreeSet<&String>) = (base.iter().collect(), head.iter().collect());
    let removed = if added == Loosens { Tightens } else { Loosens };
    for item in new.difference(&old) {
        out.push(delta(name, added, format!("added {item}")));
    }
    for item in old.difference(&new) {
        out.push(delta(name, removed, format!("removed {item}")));
    }
}

/// Which code a function is looked for in: what the change started from, or the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Base,
    Head,
}

/// What the code on one side has under the name a mutation target gives, `(side, path, function)`:
/// `None` when that cannot be read, `Some(None)` when there is no such function, and the function's
/// body otherwise.
pub type InCode<'a> = &'a dyn Fn(Side, &str, &str) -> Option<Option<String>>;

pub fn deltas(base: &Profile, head: &Profile, languages: &Languages, in_code: InCode<'_>) -> Vec<PolicyDelta> {
    let mut out = Vec::new();
    // An empty include means "everything": going from a list to nothing widens the scope.
    match (base.sources.include.is_empty(), head.sources.include.is_empty()) {
        (true, false) => out.push(delta("sources.include", Loosens, "the measured code is now limited to a list")),
        (false, true) => out.push(delta("sources.include", Tightens, "everything is measured now")),
        _ => lists(&mut out, "sources.include", &base.sources.include, &head.sources.include, Tightens),
    }
    lists(&mut out, "sources.exclude", &base.sources.exclude, &head.sources.exclude, Loosens);
    lists(&mut out, "sources.tests", &base.sources.tests, &head.sources.tests, Loosens);
    lists(&mut out, "sources.generated", &base.sources.generated, &head.sources.generated, Loosens);
    limits(&mut out, base, head, languages);
    rules(&mut out, base, head);
    checks(&mut out, base, head);
    coverage(&mut out, base, head);
    mutation(&mut out, base, head, in_code);
    let key = |p: &forjen_contract::profile::Protected| format!("{} {} {:?} {}", p.path, p.regex, p.direction, p.items);
    lists(&mut out, "protected", &base.protected.iter().map(key).collect::<Vec<_>>(), &head.protected.iter().map(key).collect::<Vec<_>>(), Tightens);
    let forbidden = |p: &Profile| p.boundaries.iter().flat_map(|b| b.forbidden.iter().map(|f| format!("{} -> {}", f.from, f.to))).collect::<Vec<_>>();
    lists(&mut out, "boundaries.forbidden", &forbidden(base), &forbidden(head), Tightens);
    let components = |p: &Profile| p.boundaries.as_ref().map(|b| (b.components.clone(), b.roots.clone()));
    if components(base) != components(head) {
        out.push(delta(
            "boundaries.component",
            Neutral,
            "components or import roots changed: boundaries are judged with the new map from the next change",
        ));
    }
    let exception = |e: &forjen_contract::profile::Exception| format!("{} {} {} until {} max {:?}", e.rule, e.path, e.entity, e.expires, e.max);
    lists(
        &mut out,
        "exception",
        &base.exceptions.iter().map(exception).collect::<Vec<_>>(),
        &head.exceptions.iter().map(exception).collect::<Vec<_>>(),
        Loosens,
    );
    let source = |f: &forjen_contract::profile::FindingsSource| format!("{} `{}` blocking={}", f.tool, f.run, f.blocking);
    lists(
        &mut out,
        "findings",
        &base.findings.iter().map(source).collect::<Vec<_>>(),
        &head.findings.iter().map(source).collect::<Vec<_>>(),
        Tightens,
    );
    if base.project.integration_branch != head.project.integration_branch {
        out.push(delta("project.integration_branch", Loosens, "the base of every change moves"));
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
                keys.extend(metrics.keys().map(|m| (lang.clone(), kind.clone(), m.clone())));
            }
        }
    }
    for (lang, kind, metric) in keys {
        let default = languages.by_name(&lang).and_then(|l| l.def.limits.get(&kind)).and_then(|l| l.get(&metric)).copied();
        let value = |p: &Profile| p.limits.get(&lang).and_then(|k| k.get(&kind)).and_then(|m| m.get(&metric)).copied().or(default);
        let what = format!("limits.{lang}.{kind}.{metric}");
        match (value(base), value(head)) {
            (Some(old), Some(new)) if new > old => out.push(delta(what, Loosens, format!("{old} → {new}"))),
            (Some(old), Some(new)) if new < old => out.push(delta(what, Tightens, format!("{old} → {new}"))),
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
        for (label, before, after) in [("enabled", old.enabled, new.enabled), ("blocking", old.blocking, new.blocking)] {
            if before != after {
                out.push(delta(&what, if after { Tightens } else { Loosens }, format!("{label}: {before} → {after}")));
            }
        }
        thresholds(out, &what, &old, &new);
        if old.tests != new.tests {
            out.push(delta(&what, if new.tests == Some(true) { Tightens } else { Loosens }, format!("tests: {:?} → {:?}", old.tests, new.tests)));
        }
    }
}

/// The numbers a rule asks for: more lines before it looks, or a lower share, is a looser rule.
fn thresholds(out: &mut Vec<PolicyDelta>, what: &str, old: &Rule, new: &Rule) {
    if old.min_lines != new.min_lines {
        let looser = new.min_lines.unwrap_or(0) > old.min_lines.unwrap_or(0);
        out.push(delta(what, if looser { Loosens } else { Tightens }, format!("min_lines: {:?} → {:?}", old.min_lines, new.min_lines)));
    }
    if old.min != new.min {
        let looser = new.min.unwrap_or(0.0) < old.min.unwrap_or(0.0);
        out.push(delta(what, if looser { Loosens } else { Tightens }, format!("min: {:?} → {:?}", old.min, new.min)));
    }
    if old.max != new.max {
        // No maximum is no limit at all.
        let looser = new.max.unwrap_or(u64::MAX) > old.max.unwrap_or(u64::MAX);
        out.push(delta(what, if looser { Loosens } else { Tightens }, format!("max: {:?} → {:?}", old.max, new.max)));
    }
}

/// A report the profile names is evidence every verification needs: one that cannot read it does not
/// pass. Naming it no longer is what would let a change through without it.
fn coverage(out: &mut Vec<PolicyDelta>, base: &Profile, head: &Profile) {
    let reports = [
        ("coverage.report", &base.coverage.report, &head.coverage.report),
        ("coverage.base_report", &base.coverage.base_report, &head.coverage.base_report),
    ];
    for (what, old, new) in reports {
        match (old.is_empty(), new.is_empty()) {
            (false, true) => out.push(delta(what, Loosens, format!("{old} is no longer asked for: a change would pass without it"))),
            (true, false) => out.push(delta(what, Tightens, format!("{new} is asked for from the next change"))),
            (false, false) if old != new => out.push(delta(what, Neutral, format!("{old} → {new}"))),
            _ => {}
        }
    }
}

/// `(path, function)`.
type Function<'a> = (&'a str, &'a str);
/// `(invariant, test)`.
type Proof<'a> = (&'a str, &'a str);
type Critical<'a> = BTreeMap<Function<'a>, Proof<'a>>;

/// The critical functions a profile declares: `(path, function)` to `(invariant, test)`.
fn critical(mutation: &Mutation) -> Critical<'_> {
    let mut out = Critical::new();
    for target in &mutation.targets {
        for function in &target.functions {
            out.insert((&target.path, function), (&target.invariant, &target.test));
        }
    }
    out
}

/// A critical function stops being one only by a decision. The exception is the function that moved or
/// was renamed in this very change: it is shown to have left its place in the code, and the change
/// declares another that is shown to be there, under the same invariant and proven by the same command.
fn mutation(out: &mut Vec<PolicyDelta>, base: &Profile, head: &Profile, in_code: InCode<'_>) {
    let none = Mutation::default();
    let (old, new) = (base.mutation.as_ref().unwrap_or(&none), head.mutation.as_ref().unwrap_or(&none));
    let (before, after) = (critical(old), critical(new));
    // The score is of the functions it protects: with none on one side there is nothing to compare.
    if !before.is_empty() && !after.is_empty() && old.min_score != new.min_score {
        let direction = if new.min_score < old.min_score { Loosens } else { Tightens };
        out.push(delta("mutation.min_score", direction, format!("{} → {}", old.min_score, new.min_score)));
    }
    let mut arrived: Vec<(&Function, &Proof)> = after.iter().filter(|(key, _)| !before.contains_key(*key)).collect();
    for ((path, function), proof) in before.iter().filter(|(key, _)| !after.contains_key(*key)) {
        let invariant = proof.0;
        // What cannot be read is not shown to have left, nor to have arrived. A successor is the
        // function under another name or in another file: its body is the one that left, and it is
        // proven by the same command. Any other function named in its place is another function.
        let left = in_code(Side::Head, path, function) == Some(None);
        let was = in_code(Side::Base, path, function).flatten();
        let successor = arrived.iter().position(|((to_path, to_function), theirs)| {
            let now = in_code(Side::Head, to_path, to_function).flatten();
            left && *theirs == proof && was.is_some() && now == was
        });
        match successor {
            Some(index) => {
                let ((to_path, to_function), _) = arrived.remove(index);
                out.push(delta("mutation.targets", Neutral, format!("{path} {function} ({invariant}) is now {to_path} {to_function}")));
            }
            None => out.push(delta("mutation.targets", Loosens, format!("{path} {function} ({invariant}) is no longer a critical function"))),
        }
    }
    for ((path, function), (invariant, _)) in arrived {
        out.push(delta("mutation.targets", Tightens, format!("{path} {function} ({invariant}) is a critical function now")));
    }
    for ((path, function), (invariant, test)) in &before {
        let Some((theirs, command)) = after.get(&(*path, *function)) else {
            continue;
        };
        // The command is the proof: another one may be a command no mutant survives, or one every mutant does.
        if command != test {
            out.push(delta("mutation.targets", Loosens, format!("{path} {function}: the command that proves it changed")));
        } else if theirs != invariant {
            out.push(delta("mutation.targets", Neutral, format!("{path} {function}: what it protects is now called {theirs}")));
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
            out.push(delta(&what, Loosens, "quarantined: its failure no longer blocks"));
        } else if before.quarantine.is_some() && check.quarantine.is_none() {
            out.push(delta(&what, Tightens, "out of quarantine"));
        } else if before.quarantine.as_ref().map(|q| &q.expires) < check.quarantine.as_ref().map(|q| &q.expires) {
            out.push(delta(&what, Loosens, "quarantine extended"));
        }
        if (before.canary.is_some() && check.canary.is_none()) || (before.signature.is_some() && check.signature.is_none()) {
            out.push(delta(&what, Loosens, "the proof that it works (canary or signature) was removed"));
        }
        if before.run != check.run || before.cwd != check.cwd || before.canary != check.canary || before.signature != check.signature {
            out.push(delta(&what, Neutral, "the command or its proof changed: it must be seen working again"));
        }
        if before.accept_exit_code.is_empty() && !check.accept_exit_code.is_empty() {
            out.push(delta(&what, Loosens, "now judged by its exit code alone"));
        }
        if before.paths != check.paths {
            let direction = if !before.paths.is_empty() && check.paths.is_empty() { Tightens } else { Loosens };
            out.push(delta(&what, direction, "the files that make it run changed"));
        }
    }
    for (id, check) in &old {
        if !new.contains_key(id) {
            out.push(delta(format!("check.{id}"), if check.required { Loosens } else { Neutral }, "removed"));
        }
    }
}

/// The findings a policy change produces. A loosening is accepted only when the change touches no
/// measured code and adds a `[[policy_change]]` entry with a date, an owner and a reason.
pub fn judge(deltas: &[PolicyDelta], base: &Profile, head: Option<&Profile>, touches_measured_code: bool) -> Vec<Finding> {
    let Some(head) = head else {
        let mut finding = Finding::new("policy-loosening", PROFILE_FILE, 1, "", State::New);
        finding.detail = "the profile was removed: every rule would stop applying".into();
        return vec![finding];
    };
    let loosened: Vec<&PolicyDelta> = deltas.iter().filter(|d| d.direction == Loosens).collect();
    if loosened.is_empty() {
        return Vec::new();
    }
    let recorded = head
        .policy_changes
        .iter()
        .any(|entry| !base.policy_changes.contains(entry) && ![&entry.date, &entry.owner, &entry.reason].iter().any(|field| field.trim().is_empty()));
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
            let mut finding = Finding::new("policy-loosening", PROFILE_FILE, 1, &d.what, State::New);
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
        deltas(&profile(base), &profile(head), &Languages::core(), &|_, _, _| Some(Some(String::new())))
            .into_iter()
            .map(|d| (d.what, d.direction))
            .collect()
    }

    fn target(path: &str, functions: &str, invariant: &str) -> String {
        format!("[[mutation.targets]]\npath = \"{path}\"\nfunctions = [{functions}]\ntest = \"pytest\"\ninvariant = \"{invariant}\"\n")
    }

    #[test]
    fn a_critical_function_stops_being_one_only_by_a_decision() {
        let money = target("money.py", "\"round_up\", \"total\"", "money");
        let what = |list: Vec<(String, PolicyDirection)>| list.into_iter().map(|(_, direction)| direction).collect::<Vec<_>>();
        assert_eq!(what(directions(&money, "")), [Loosens, Loosens], "the whole section removed");
        assert_eq!(what(directions(&money, &target("money.py", "\"total\"", "money"))), [Loosens]);
        assert_eq!(what(directions(&money, &format!("{money}{}", target("stock.py", "\"take\"", "stock")))), [Tightens]);
        assert_eq!(what(directions(&money, &money.replace("pytest", "git diff --quiet"))), [Loosens, Loosens], "another proof is another bar");
        assert_eq!(what(directions(&money, &money.replace("\"money\"", "\"cash\""))), [Neutral, Neutral]);
        let score = |value: &str| format!("[mutation]\nmin_score = {value}\n{money}");
        assert_eq!(directions(&score("0.8"), &score("0.5")), [("mutation.min_score".to_string(), Loosens)]);
        assert_eq!(directions(&score("0.8"), &score("0.9")), [("mutation.min_score".to_string(), Tightens)]);
        assert_eq!(directions(&money, &score("0.5")), [("mutation.min_score".to_string(), Loosens)], "0.8 is the score nobody wrote");
        assert!(directions("[mutation]\nmin_score = 0.1\n", "[mutation]\nmin_score = 0.9\n").is_empty(), "a score of no function");
    }

    #[test]
    fn a_critical_function_that_moved_is_followed_and_one_that_was_dropped_is_not() {
        let renamed = target("money.py", "\"round_half_up\", \"total\"", "money");
        // `gone`: what the code of the change no longer has. `unread`: what cannot be read in it.
        // `rewritten`: what the change has with another body than the function that left.
        let moved_as = |rewritten: &[&str], gone: &[&str], unread: &[&str], head: &str| {
            let base = target("money.py", "\"round_up\", \"total\"", "money");
            let in_code = |side: Side, _: &str, function: &str| match side {
                Side::Base => Some(["round_up", "total"].contains(&function).then(|| "return up(x)".to_string())),
                Side::Head if unread.contains(&function) => None,
                Side::Head if gone.contains(&function) => Some(None),
                Side::Head => Some(Some(if rewritten.contains(&function) { "return x" } else { "return up(x)" }.to_string())),
            };
            deltas(&profile(&base), &profile(head), &Languages::core(), &in_code).into_iter().map(|d| d.direction).collect::<Vec<_>>()
        };
        let moved = |gone: &[&str], unread: &[&str], head: &str| moved_as(&[], gone, unread, head);
        assert_eq!(moved(&["round_up"], &[], &renamed), [Neutral], "renamed in the code and in the profile at once");
        assert_eq!(moved(&[], &[], &renamed), [Loosens, Tightens], "still in the code: it was dropped, and another one added");
        assert_eq!(moved(&["round_up"], &[], &target("money.py", "\"total\"", "money")), [Loosens], "gone, and nothing declared in its place");
        let elsewhere = format!("{}{}", target("money.py", "\"total\"", "money"), target("stock.py", "\"take\"", "stock"));
        assert_eq!(moved(&["round_up"], &[], &elsewhere), [Loosens, Tightens], "what arrived protects something else");
        // A successor is a function that is there, proven by the command that proved the one it replaces.
        assert_eq!(moved(&["round_up", "round_half_up"], &[], &renamed), [Loosens, Tightens], "a name of nothing takes no place");
        assert_eq!(moved(&["round_up"], &["round_half_up"], &renamed), [Loosens, Tightens]);
        assert_eq!(moved(&[], &["round_up"], &renamed), [Loosens, Tightens], "not shown to have left");
        // Nor is a function with another body: the one that left is gone, and another was named in its place.
        assert_eq!(moved_as(&["round_half_up"], &["round_up"], &[], &renamed), [Loosens, Tightens]);
        let other_proof =
            format!("{}{}", target("money.py", "\"total\"", "money"), target("money.py", "\"round_half_up\"", "money").replace("pytest", "true"));
        assert_eq!(moved(&["round_up"], &[], &other_proof), [Loosens, Tightens]);
    }

    #[test]
    fn a_report_the_profile_asks_for_is_not_dropped_quietly() {
        let asked = "[coverage]\nreport = \"coverage.json\"\nbase_report = \"base.json\"\n";
        assert_eq!(directions(asked, ""), [("coverage.report".to_string(), Loosens), ("coverage.base_report".to_string(), Loosens)]);
        assert_eq!(directions("", "[coverage]\nreport = \"coverage.json\"\n"), [("coverage.report".to_string(), Tightens)]);
        assert_eq!(directions(asked, &asked.replace("coverage.json", "out/lcov.info")), [("coverage.report".to_string(), Neutral)]);
    }

    #[test]
    fn classifies_by_direction() {
        assert_eq!(directions("", "[limits.python.source]\ncyclomatic = 20\n"), [("limits.python.source.cyclomatic".to_string(), Loosens)]);
        assert_eq!(directions("", "[limits.python.source]\ncyclomatic = 10\n"), [("limits.python.source.cyclomatic".to_string(), Tightens)]);
        assert_eq!(directions("", "[sources]\nexclude = [\"legacy/**\"]\n"), [("sources.exclude".to_string(), Loosens)]);
        assert_eq!(directions("", "[rules.duplication]\nenabled = false\n"), [("rules.duplication".to_string(), Loosens)]);
        assert_eq!(directions("", "[rules.duplication]\nblocking = false\n"), [("rules.duplication".to_string(), Loosens)]);
        let check = "[[check]]\nid = \"test\"\nkind = \"test\"\nrun = \"pytest\"\n";
        assert_eq!(directions("", check), [("check.test".to_string(), Tightens)]);
        assert_eq!(directions(check, ""), [("check.test".to_string(), Loosens)]);
        assert_eq!(directions(check, &format!("{check}required = false\n")), [("check.test".to_string(), Loosens)]);
        assert_eq!(directions(check, &check.replace("pytest", "true")), [("check.test".to_string(), Neutral)]);
        assert!(directions("", "").is_empty());
    }

    #[test]
    fn a_loosening_goes_alone_and_signed() {
        let base = profile("");
        let loose = "[limits.python.source]\ncyclomatic = 20\n";
        let signed = format!("{loose}[[policy_change]]\ndate = \"2026-06-01\"\nowner = \"lead\"\nreason = \"parser tables\"\n");
        let run = |head: &str, code: bool| {
            let head = profile(head);
            judge(&deltas(&base, &head, &Languages::core(), &|_, _, _| Some(Some(String::new()))), &base, Some(&head), code).len()
        };
        assert_eq!(run(loose, false), 1, "unsigned");
        assert_eq!(run(&signed, true), 1, "signed but mixed with code");
        assert_eq!(run(&signed, false), 0, "signed and alone");
        assert_eq!(run("[limits.python.source]\ncyclomatic = 10\n", true), 0, "tightening needs nothing");
        assert_eq!(judge(&[], &base, None, false).len(), 1, "deleting the profile is the widest loosening");
    }
}

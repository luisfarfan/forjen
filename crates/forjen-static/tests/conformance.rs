//! Runs the conformance corpus: every case is a base tree, a head tree and the findings the ratchet must
//! report, as data. See `conformance/README.md`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use forjen_contract::finding::Finding;
use forjen_contract::profile::Profile;
use forjen_static::coverage::{self, Coverage};
use forjen_static::policy::Policy;
use forjen_static::quality::judge_covered;
use forjen_static::{ratchet, settings};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    description: String,
    /// Where the behaviour was first specified, when the case was extracted from another system.
    #[serde(default)]
    #[allow(dead_code, reason = "documentation carried by the case")]
    origin: String,
    #[serde(default)]
    profile: String,
    #[serde(default = "today")]
    today: String,
    /// A case the engine does not satisfy yet, with the reason. It must keep failing: when it starts to
    /// pass, the marker is stale.
    #[serde(default)]
    pending: String,
    /// The case specifies that the profile is rejected as a whole: a broken policy allows nothing.
    #[serde(default)]
    invalid_profile: bool,
    #[serde(default)]
    base: BTreeMap<String, String>,
    #[serde(default)]
    head: BTreeMap<String, String>,
    /// The head's coverage report (coverage.py JSON or LCOV). Without it coverage is not judged.
    #[serde(default)]
    coverage: String,
    /// The report the base's own run produced.
    #[serde(default)]
    base_coverage: String,
    /// Judge only `crap` and `diff-coverage`.
    #[serde(default)]
    only_coverage: bool,
    #[serde(default)]
    expect: Vec<Expect>,
}

fn today() -> String {
    "2026-06-01".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expect {
    rule: String,
    path: String,
    #[serde(default)]
    entity: Option<String>,
    #[serde(default)]
    state: Option<String>,
    /// The value the finding reports (the count, for a counted rule).
    #[serde(default)]
    value: Option<f64>,
    /// The share of the function the report says ran, and the same in the base's report.
    #[serde(default)]
    coverage: Option<f64>,
    #[serde(default)]
    coverage_before: Option<f64>,
    /// What the base had (the CRAP score, for a `crap` finding from the base's report).
    #[serde(default)]
    before: Option<f64>,
    /// The finding is reported but does not block (exception in force, advisory rule).
    #[serde(default)]
    allowed: bool,
}

/// `{{repeat N}}text with {i}{{end}}` → the text N times, `{i}` counting from 1.
fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("{{repeat ") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 9..];
        let close = after.find("}}").expect("{{repeat N}} is closed");
        let count: usize = after[..close].trim().parse().expect("{{repeat N}} takes a number");
        let body_start = &after[close + 2..];
        let end = body_start.find("{{end}}").expect("{{repeat}} has an {{end}}");
        for i in 1..=count {
            out.push_str(&body_start[..end].replace("{i}", &i.to_string()));
        }
        rest = &body_start[end + 7..];
    }
    out.push_str(rest);
    out
}

/// The reports of a case, read as if the repository were at `/repo`.
fn reports(case: &Case) -> Result<Option<Coverage>, String> {
    if case.coverage.is_empty() {
        return Ok(None);
    }
    let read = |text: &str| coverage::parse(&expand(text), "/repo");
    let base = if case.base_coverage.is_empty() { None } else { Some(read(&case.base_coverage)?) };
    Ok(Some(Coverage { head: read(&case.coverage)?, base, only: case.only_coverage }))
}

/// The finding says what the expectation says (the fields it names).
fn reports_what(f: &Finding, e: &Expect) -> bool {
    let state = |x: &String| serde_json::to_value(f.state).unwrap().as_str() == Some(x.as_str());
    f.rule == e.rule
        && f.path == e.path
        && e.entity.as_ref().is_none_or(|x| &f.entity == x)
        && e.state.as_ref().is_none_or(state)
        && e.value.is_none_or(|x| f.value == Some(x))
        && e.coverage.is_none_or(|x| f.coverage == Some(x))
        && e.coverage_before.is_none_or(|x| f.coverage_before == Some(x))
        && e.before.is_none_or(|x| f.before == Some(x))
}

fn run(case: &Case) -> Result<(), String> {
    let profile = if case.profile.is_empty() { "schema = 1\n".to_string() } else { case.profile.clone() };
    let parsed = Profile::from_toml(&profile);
    if case.invalid_profile {
        return match parsed {
            Err(_) => Ok(()),
            Ok(_) => Err("the profile was accepted; the case specifies that it is rejected".into()),
        };
    }
    let policy = Policy::new(parsed?, &case.today)?;
    let tree = |files: &BTreeMap<String, String>| files.iter().map(|(p, t)| (p.clone(), expand(t))).collect();
    let (base, head): (BTreeMap<String, String>, BTreeMap<String, String>) = (tree(&case.base), tree(&case.head));
    let reports = reports(case)?;
    let mut findings = judge_covered(&policy, &base, &head, reports.as_ref())?.findings;
    // What the change loosened outside the profile, as `forjen verify` judges it.
    let touched: BTreeMap<String, String> = head
        .iter()
        .filter(|(path, text)| policy.tool_configuration(path) && base.get(*path) != Some(*text))
        .map(|(p, t)| (p.clone(), t.clone()))
        .collect();
    let outside =
        settings::check(&policy.profile.protected, &base, &head)?.into_iter().chain(settings::loosened(&policy.defaults.loosening, &base, &touched)?);
    findings.extend(outside.map(|finding| ratchet::allow(&policy, finding)));
    let actual = |allowed: bool| -> BTreeSet<(String, String)> {
        findings.iter().filter(|f| f.blocks() != allowed).map(|f| (f.rule.clone(), f.path.clone())).collect()
    };
    let expected = |allowed: bool| -> BTreeSet<(String, String)> {
        case.expect.iter().filter(|e| e.allowed == allowed).map(|e| (e.rule.clone(), e.path.clone())).collect()
    };
    let shown = || {
        findings
            .iter()
            .map(|f| {
                format!(
                    "    {} {} [{}] {:?} value={:?} before={:?} limit={:?}{}",
                    f.rule,
                    f.path,
                    f.entity,
                    f.state,
                    f.value,
                    f.before,
                    f.limit,
                    if f.blocks() { "" } else { " (allowed)" }
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    for allowed in [false, true] {
        if actual(allowed) != expected(allowed) {
            let what = if allowed { "allowed" } else { "blocking" };
            return Err(format!("{what} findings: expected {:?}, got {:?}\n{}", expected(allowed), actual(allowed), shown()));
        }
    }
    for e in &case.expect {
        if !findings.iter().any(|f| reports_what(f, e)) {
            return Err(format!("no finding {} {} entity={:?} state={:?} value={:?}\n{}", e.rule, e.path, e.entity, e.state, e.value, shown()));
        }
    }
    Ok(())
}

#[test]
fn ratchet_corpus() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/ratchet");
    let mut paths: Vec<PathBuf> =
        fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == "toml")).collect();
    paths.sort();
    assert!(!paths.is_empty(), "the corpus is not empty");
    let (mut passed, mut pending, mut failures) = (0, Vec::new(), Vec::new());
    for path in &paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let case: Case = toml::from_str(&fs::read_to_string(path).unwrap()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(!case.description.trim().is_empty(), "{name}: a case says what it specifies");
        match (run(&case), case.pending.is_empty()) {
            (Ok(()), true) => passed += 1,
            (Err(error), true) => failures.push(format!("{name}: {}\n  {error}", case.description)),
            (Err(_), false) => pending.push(format!("{name}: {}", case.pending)),
            (Ok(()), false) => failures.push(format!("{name}: marked pending but it passes; remove the marker")),
        }
    }
    println!("conformance: {passed} passed, {} pending, {} failed of {}", pending.len(), failures.len(), paths.len());
    for line in &pending {
        println!("  pending {line}");
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

#[test]
fn repeat_expands() {
    assert_eq!(expand("a\n{{repeat 3}}x{i}\n{{end}}b\n"), "a\nx1\nx2\nx3\nb\n");
}

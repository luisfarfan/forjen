//! Delivery, measured from a repository's history: how long a change takes to land, how often it reaches
//! a release, how often a landed change is undone, how long until it is, and what verification and agents
//! spent per change. A measure without evidence is absent with its reason, never zero; each says what it
//! rests on. Nothing here claims a cause.

use forjen_contract::flow::{FlowReport, Measure, VelocityReport};
use forjen_contract::lab::Session;

use crate::flow::round;
use crate::stats::quantile;

/// A change that landed on the branch: a merge (or a commit, when the branch is not merged into), when
/// it landed, and the earliest authoring time of the commits it brought.
#[derive(Clone, Debug, PartialEq)]
pub struct Landed {
    pub sha: String,
    pub at: f64,
    pub first_authored: f64,
    /// Landed as a merge: only then does the history say when it landed, apart from when it was made.
    pub merged: bool,
    /// The commit it reverts, when its message says so (`This reverts commit <sha>`), and when that
    /// commit landed on the branch (it may have come inside a merge).
    pub reverts: Option<String>,
    pub reverted_landed: Option<f64>,
}

/// A release: a tag the person named as one, and when it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub name: String,
    pub at: f64,
}

pub struct Input<'a> {
    pub repo: &'a str,
    pub branch: &'a str,
    pub since: f64,
    pub until: f64,
    pub landed: &'a [Landed],
    /// None when no pattern of release tags was given.
    pub releases: Option<&'a [Release]>,
    /// The lab's flow over the same window, when there is one.
    pub flow: Option<&'a FlowReport>,
    pub sessions: &'a [Session],
}

const HOUR: f64 = 3600.0;
const WEEK: f64 = 7.0 * 86_400.0;

fn absent(name: &str, unit: &str, why: &str) -> Measure {
    Measure { name: name.into(), unit: unit.into(), value: None, p50: None, p90: None, count: 0, basis: why.into() }
}

fn spread(name: &str, unit: &str, mut values: Vec<f64>, scale: f64, basis: &str) -> Measure {
    if values.is_empty() {
        return absent(name, unit, &format!("nothing to measure: {basis}"));
    }
    values.sort_by(f64::total_cmp);
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    Measure {
        name: name.into(),
        unit: unit.into(),
        value: Some(round(mean / scale)),
        p50: Some(round(quantile(&values, 0.5) / scale)),
        p90: Some(round(quantile(&values, 0.9) / scale)),
        count: values.len() as u32,
        basis: basis.into(),
    }
}

fn deployments(input: &Input<'_>, weeks: f64) -> Measure {
    let Some(releases) = input.releases else {
        return absent(
            "deployment-frequency",
            "releases per week",
            "no release tags named (`--release-tags GLOB`); a deployment FORJEN cannot see is not counted",
        );
    };
    let n = releases.iter().filter(|r| r.at >= input.since && r.at <= input.until).count();
    Measure {
        name: "deployment-frequency".into(),
        unit: "releases per week".into(),
        value: Some(round(n as f64 / weeks)),
        p50: None,
        p90: None,
        count: n as u32,
        basis: "release tags in the window: a tag is taken as a deployment, which it may not be".into(),
    }
}

fn failures(delivered: usize, reverts: usize, unlanded: usize) -> Measure {
    if delivered == 0 {
        return absent("change-failure-rate", "percent", "no change landed in the window");
    }
    Measure {
        name: "change-failure-rate".into(),
        unit: "percent".into(),
        value: Some(round(100.0 * reverts as f64 / delivered as f64)),
        p50: None,
        p90: None,
        count: reverts as u32,
        basis: format!(
            "reverts of a change that had landed, per change landed ({unlanded} revert(s) of commits that never landed are not failures): a failure fixed forward, or an incident with no revert, is not seen"
        ),
    }
}

/// From the earliest commit a merge brought to the merge. A commit made on the branch itself is left out and
/// counted: git records when it was made, not when it was pushed, so its lead time is not known (not zero).
fn lead_time(delivered: &[&&Landed]) -> Measure {
    let direct = delivered.iter().filter(|l| !l.merged).count();
    let merged: Vec<f64> = delivered.iter().filter(|l| l.merged).map(|l| (l.at - l.first_authored).max(0.0)).collect();
    let basis = format!(
        "first-parent history: from the earliest commit a merge brought to the merge; {direct} commit(s) made on the branch itself left out (git records when a commit was made, not when it was pushed)"
    );
    if merged.is_empty() {
        return absent("lead-time", "hours", &format!("no change landed as a merge: {basis}"));
    }
    spread("lead-time", "hours", merged, HOUR, &basis)
}

pub fn report(input: &Input<'_>, forjen: &str) -> VelocityReport {
    let landed: Vec<&Landed> = input.landed.iter().filter(|l| l.at >= input.since && l.at <= input.until).collect();
    let weeks = ((input.until - input.since) / WEEK).max(1.0 / 7.0);
    // A revert is a failure of a change only when what it reverts had landed on the branch before it; one
    // that undoes a commit inside its own branch, before it landed, is part of that change's work.
    let by_sha = |sha: &str| input.landed.iter().find(|l| l.sha.starts_with(sha) || sha.starts_with(&l.sha));
    let landed_of = |r: &Landed| r.reverted_landed.or_else(|| by_sha(r.reverts.as_deref()?).map(|bad| bad.at));
    let failed_at = |l: &Landed| landed_of(l).filter(|at| l.reverts.is_some() && *at < l.at);
    let reverts: Vec<&&Landed> = landed.iter().filter(|l| failed_at(l).is_some()).collect();
    let delivered: Vec<&&Landed> = landed.iter().filter(|l| failed_at(l).is_none()).collect();
    let unlanded = landed.iter().filter(|l| l.reverts.is_some() && failed_at(l).is_none()).count();
    let mut measures = vec![lead_time(&delivered)];
    measures.push(Measure {
        name: "throughput".into(),
        unit: "changes per week".into(),
        value: Some(round(delivered.len() as f64 / weeks)),
        p50: None,
        p90: None,
        count: delivered.len() as u32,
        basis: "changes landed on the branch (reverts of landed changes left out)".into(),
    });
    measures.push(deployments(input, weeks));
    measures.push(failures(delivered.len(), reverts.len(), unlanded));
    let recovery: Vec<f64> = reverts.iter().filter_map(|r| failed_at(r).map(|at| r.at - at)).collect();
    measures.push(if reverts.is_empty() {
        absent(
            "recovery-time",
            "hours",
            "no revert of a landed change in the window: incidents and their repair are not recorded anywhere FORJEN reads",
        )
    } else {
        spread("recovery-time", "hours", recovery, HOUR, "from a change landing to its revert landing")
    });
    measures.extend(per_change(input, delivered.len()));
    VelocityReport {
        schema: forjen_contract::SCHEMA,
        forjen: forjen.into(),
        repo: input.repo.into(),
        branch: input.branch.into(),
        since: input.since,
        until: input.until,
        measures,
    }
}

/// What verification and agents spent per change landed: totals of the window divided, not joined change
/// by change (the planner does not record which landed commit a plan became).
fn per_change(input: &Input<'_>, delivered: usize) -> Vec<Measure> {
    let ratio = |name: &str, unit: &str, total: Option<f64>, basis: &str, missing: &str| match (total, delivered) {
        (_, 0) => absent(name, unit, "no change landed in the window"),
        (None, _) => absent(name, unit, missing),
        (Some(total), n) => Measure {
            name: name.into(),
            unit: unit.into(),
            value: Some(round(total / n as f64)),
            p50: None,
            p90: None,
            count: n as u32,
            basis: basis.into(),
        },
    };
    // The planner's gates only: the engine's runs may be the same executions, and are never added to them.
    let verification = input
        .flow
        .map(|f| f.verifications.iter().filter(|v| v.repo == input.repo && v.source.starts_with("rein")).map(|v| v.seconds).sum::<f64>() / 60.0);
    let sessions: Vec<&Session> =
        input.sessions.iter().filter(|s| s.repo == input.repo && s.started >= input.since && s.started <= input.until).collect();
    let tokens = (!sessions.is_empty()).then(|| sessions.iter().map(|s| s.tokens().total() as f64).sum::<f64>());
    vec![
        ratio(
            "verification-minutes-per-change",
            "minutes",
            verification.filter(|m| *m > 0.0),
            "minutes the planner's gates spent in this repository, divided by the changes landed (supervised and CI runs are not added: they may be the same executions)",
            "no verification recorded for this repository (`forjen lab ingest --source rein`)",
        ),
        ratio(
            "tokens-per-change",
            "tokens",
            tokens,
            "tokens of the agent sessions in this repository, divided by the changes landed (not joined change by change)",
            "no agent session of this repository in the lab (`forjen lab ingest`)",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landed(sha: &str, at: f64, authored: f64, reverts: Option<&str>) -> Landed {
        Landed { sha: sha.into(), at, first_authored: authored, merged: true, reverts: reverts.map(String::from), reverted_landed: None }
    }

    fn input<'a>(landed: &'a [Landed], releases: Option<&'a [Release]>) -> Input<'a> {
        Input { repo: "api", branch: "main", since: 0.0, until: WEEK * 2.0, landed, releases, flow: None, sessions: &[] }
    }

    fn measure<'a>(r: &'a VelocityReport, name: &str) -> &'a Measure {
        r.measures.iter().find(|m| m.name == name).expect(name)
    }

    #[test]
    fn lead_time_throughput_failures_and_recovery_come_from_the_history() {
        let history = [
            landed("aaaa111", 10.0 * HOUR, 0.0, None),
            landed("bbbb222", 30.0 * HOUR, 26.0 * HOUR, None),
            landed("cccc333", 40.0 * HOUR, 39.0 * HOUR, Some("bbbb222")),
            landed("dddd444", 50.0 * HOUR, 48.0 * HOUR, None),
            // Reverts a commit of its own branch that never landed: not a failure.
            landed("eeee555", 60.0 * HOUR, 58.0 * HOUR, Some("ffff666")),
        ];
        let r = report(&input(&history, None), "t");
        let lead = measure(&r, "lead-time");
        assert_eq!((lead.count, lead.p50), (4, Some(4.0)));
        assert_eq!(measure(&r, "throughput").value, Some(2.0));
        let cfr = measure(&r, "change-failure-rate");
        assert_eq!((cfr.value, cfr.count), (Some(25.0), 1));
        assert!(cfr.basis.contains("1 revert(s) of commits that never landed"), "{}", cfr.basis);
        assert_eq!(measure(&r, "recovery-time").p50, Some(10.0));
    }

    #[test]
    fn a_commit_made_on_the_branch_has_no_lead_time_and_is_said() {
        let direct = |sha: &str, at: f64| Landed { merged: false, ..landed(sha, at, at, None) };
        let r = report(&input(&[landed("aaaa111", 10.0 * HOUR, 4.0 * HOUR, None), direct("bbbb222", 20.0 * HOUR)], None), "t");
        let lead = measure(&r, "lead-time");
        assert_eq!((lead.count, lead.p50), (1, Some(6.0)), "the direct commit is not a zero");
        assert!(lead.basis.contains("1 commit(s) made on the branch itself left out"), "{}", lead.basis);
        assert_eq!(measure(&r, "throughput").count, 2, "it still landed");
        let only_direct = report(&input(&[direct("cccc333", 5.0 * HOUR)], None), "t");
        let lead = measure(&only_direct, "lead-time");
        assert!(lead.value.is_none() && lead.p50.is_none() && lead.basis.starts_with("no change landed as a merge"), "{lead:?}");
    }

    #[test]
    fn what_has_no_evidence_is_absent_with_its_reason_never_zero() {
        let r = report(&input(&[landed("a", 1.0, 0.0, None)], None), "t");
        for name in ["deployment-frequency", "recovery-time", "verification-minutes-per-change", "tokens-per-change"] {
            let m = measure(&r, name);
            assert!(m.value.is_none() && !m.basis.is_empty(), "{name}: {m:?}");
        }
        let releases = [Release { name: "v1".into(), at: 5.0 }, Release { name: "v2".into(), at: WEEK * 3.0 }];
        let r = report(&input(&[], Some(&releases)), "t");
        assert_eq!(measure(&r, "deployment-frequency").count, 1);
        assert!(measure(&r, "change-failure-rate").value.is_none());
    }
}

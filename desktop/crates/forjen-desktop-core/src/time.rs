//! Where time goes: which checks take the most time, what is wrong with each and where its fix stands,
//! from the bottlenecks, the experiments and the flow FORJEN already gave.
//!
//! FORJEN measures one check several times over (the time it ran; of it, the time on failures, on failures
//! of code that also passed and on passes made again; apart, the time it waited). Here a check is one line:
//! the time it ran, and the part of it that says the most about what is wrong. Hours of different checks
//! are never added: a CI job and a check that ran inside it may both be listed.

use crate::i18n::{later, tr, trn};
use crate::model::lab::ExperimentResult;
use crate::model::org::{Bottleneck, BottleneckReport, ExperimentList, ListedExperiment, Tried};
use crate::org::{openable_runs, window_days};
use crate::{fmt, trf};
use forjen_contract::flow::FlowReport;

/// The checks told one by one before the rest is asked for.
pub const FIRST: usize = 3;
/// A part of a check's time names what is wrong with it from this share on.
const TELLING: f64 = 1.0 / 3.0;
/// A check whose runs take less than this on average costs by how often it runs, not by how slow it is.
const SHORT: f64 = 60.0;
/// Waiting speaks up from this share of the check's own running time on.
const LONG_WAIT: f64 = 0.5;
/// A wait below this share of the costliest check is small beside the rest, however short its check is.
const SMALL: f64 = 0.1;
/// A name longer than this is cut: some checks are named after their whole command.
const NAME: usize = 56;

/// What is wrong with a check, in one word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wrong {
    Slow,
    Frequent,
    Fails,
    Unreliable,
    Repeated,
    /// A kind FORJEN adds later, by its own name.
    Other(String),
}

impl Wrong {
    fn of(kind: &str) -> Wrong {
        match kind {
            "slow" => Wrong::Slow,
            "failing" => Wrong::Fails,
            "flaky" => Wrong::Unreliable,
            "repeated" => Wrong::Repeated,
            other => Wrong::Other(other.replace('-', " ")),
        }
    }

    pub fn word(&self) -> String {
        match self {
            Wrong::Slow => tr("Slow").to_owned(),
            Wrong::Frequent => tr("Runs very often").to_owned(),
            Wrong::Fails => tr("Fails often").to_owned(),
            Wrong::Unreliable => tr("Unreliable").to_owned(),
            Wrong::Repeated => tr("Repeated").to_owned(),
            Wrong::Other(name) => name.clone(),
        }
    }
}

/// One check and the time it took.
#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub id: String,
    pub repo: String,
    pub check: String,
    /// The time its runs took, summed.
    pub hours: f64,
    pub runs: u32,
    /// FORJEN listed only a part of its time (its failures, say): `hours` is that part, a floor.
    pub partial: bool,
    pub wrong: Wrong,
    /// What its runs did, in a sentence.
    pub says: String,
    pub fix: Fix,
    /// A run to look at first: one of those that show what is wrong.
    pub open: Option<String>,
}

impl Check {
    pub fn name(&self) -> String {
        name(&self.repo, &self.check)
    }
}

/// Where the fix of a check stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    pub detail: String,
    /// An experiment of the organization answers it: Experiments has the whole of it.
    pub written: bool,
}

/// The time a check spent waiting for a turn to run.
#[derive(Clone, Debug, PartialEq)]
pub struct Wait {
    pub repo: String,
    pub check: String,
    pub hours: f64,
    pub runs: u32,
    /// The time the runs of the same check took, when FORJEN listed it.
    pub ran: Option<f64>,
}

impl Wait {
    pub fn name(&self) -> String {
        name(&self.repo, &self.check)
    }

    /// How long each of its runs waited, on average.
    pub fn each(&self) -> Option<f64> {
        mean(self.hours, self.runs)
    }

    /// Its wait as a share of the time it ran.
    fn share(&self) -> Option<f64> {
        self.ran.filter(|ran| *ran > 0.0).map(|ran| self.hours / ran)
    }
}

/// The screen's answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WhereTimeGoes {
    /// The most hours first.
    pub checks: Vec<Check>,
    pub waits: Vec<Wait>,
    pub days: Option<f64>,
    pub runs: u32,
}

/// A check as a person calls it: without its repository's name in front, which is said beside it.
fn name(repo: &str, check: &str) -> String {
    let own =
        check.strip_prefix(repo).map(str::trim_start).filter(|rest| !rest.is_empty() && !repo.is_empty() && rest.len() + repo.len() < check.len());
    let words = own.unwrap_or(check).split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(NAME) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
    }
}

fn mean(hours: f64, runs: u32) -> Option<f64> {
    (runs > 0).then(|| hours * 3600.0 / f64::from(runs))
}

/// Groups by repository and check, in the order they first appear.
fn grouped(list: &[Bottleneck]) -> Vec<Vec<&Bottleneck>> {
    let mut groups: Vec<Vec<&Bottleneck>> = Vec::new();
    for b in list {
        match groups.iter_mut().find(|g| g[0].repo == b.repo && g[0].check == b.check) {
            Some(group) => group.push(b),
            None => groups.push(vec![b]),
        }
    }
    groups
}

fn costliest<'a>(list: impl Iterator<Item = &'a Bottleneck>) -> Option<&'a Bottleneck> {
    list.max_by(|a, b| a.hours.total_cmp(&b.hours))
}

/// `experiments` is the organization's list when it was read; `folder`, whether it has one at all.
pub fn read(report: &BottleneckReport, experiments: Option<&ExperimentList>, folder: bool) -> WhereTimeGoes {
    let waiting = |b: &&Bottleneck| b.kind == "waiting";
    let mut checks: Vec<Check> = grouped(&report.bottlenecks).into_iter().filter_map(|g| check(&g, experiments, folder)).collect();
    checks.sort_by(|a, b| b.hours.total_cmp(&a.hours));
    let mut waits: Vec<Wait> = report
        .bottlenecks
        .iter()
        .filter(waiting)
        .map(|b| Wait {
            ran: checks.iter().find(|c| !c.partial && c.repo == b.repo && c.check == b.check).map(|c| c.hours),
            repo: b.repo.clone(),
            check: b.check.clone(),
            hours: b.hours,
            runs: b.runs,
        })
        .collect();
    waits.sort_by(|a, b| b.hours.total_cmp(&a.hours));
    let mut all = WhereTimeGoes { checks, waits, days: window_days(report), runs: report.runs };
    for i in 0..all.checks.len() {
        if let Some(w) = all.long_wait(&all.checks[i]) {
            let waited = trf!("They also waited {time} for a turn.", time = hours(w.hours));
            all.checks[i].says = format!("{} {waited}", all.checks[i].says);
        }
    }
    all
}

fn check(group: &[&Bottleneck], experiments: Option<&ExperimentList>, folder: bool) -> Option<Check> {
    let ran = || group.iter().copied().filter(|b| b.kind != "waiting");
    let whole = ran().find(|b| b.kind == "slow");
    let parts: Vec<&Bottleneck> = ran().filter(|b| b.kind != "slow").collect();
    let part = costliest(parts.iter().copied());
    let base = whole.or(part)?;
    let telling = match whole {
        Some(w) => part.filter(|p| p.hours >= w.hours * TELLING),
        None => part,
    };
    let wrong = match telling {
        Some(p) => Wrong::of(&p.kind),
        None if mean(base.hours, base.runs).is_some_and(|m| m < SHORT) => Wrong::Frequent,
        None => Wrong::Slow,
    };
    let shows = telling.unwrap_or(base);
    Some(Check {
        id: base.id.clone(),
        repo: base.repo.clone(),
        check: base.check.clone(),
        hours: base.hours,
        runs: base.runs,
        partial: whole.is_none(),
        says: says(whole, &parts),
        fix: fix(group, &wrong, experiments, folder),
        open: openable_runs(shows).first().map(|id| (*id).to_owned()),
        wrong,
    })
}

/// "64 runs, about 9 minutes each on average. 14 of 64 failed, and the same code passed in other runs."
fn says(whole: Option<&Bottleneck>, parts: &[&Bottleneck]) -> String {
    let ran = whole.map(|w| {
        let runs = trn(w.runs as usize, "{n} run", "{n} runs");
        match mean(w.hours, w.runs) {
            Some(m) => trf!("{runs}, {time} each on average.", runs = runs, time = fmt::about(m)),
            None => format!("{runs}."),
        }
    });
    let did = costliest(parts.iter().copied()).map(|p| {
        // A failure is counted either as failing or as flaky: together they are the runs that failed.
        let failed = parts.iter().filter(|b| matches!(b.kind.as_str(), "failing" | "flaky")).map(|b| b.runs).sum::<u32>();
        match (p.kind.as_str(), whole.map(|w| w.runs)) {
            ("failing", Some(all)) => trf!("{n} of {all} failed.", n = failed, all = all),
            ("failing", None) => trn(failed as usize, "{n} run failed.", "{n} runs failed."),
            ("flaky", Some(all)) => trf!("{n} of {all} failed, and the same code passed in other runs.", n = p.runs, all = all),
            ("flaky", None) => trn(
                p.runs as usize,
                "{n} run failed, and the same code passed in another run.",
                "{n} runs failed, and the same code passed in other runs.",
            ),
            ("repeated", Some(all)) => trf!("{n} of {all} checked code that had already passed.", n = p.runs, all = all),
            ("repeated", None) => {
                trn(p.runs as usize, "{n} run checked code that had already passed.", "{n} runs checked code that had already passed.")
            }
            _ => p.measure.clone(),
        }
    });
    ran.into_iter().chain(did).collect::<Vec<_>>().join(" ")
}

/// Which status is told when a check has several experiments: what is under way before what was decided.
const TOLD: [&str; 5] = ["running", "proposed", "adopted", "rejected", "rolled-back"];

fn fix(group: &[&Bottleneck], wrong: &Wrong, experiments: Option<&ExperimentList>, folder: bool) -> Fix {
    let mut tried: Vec<&Tried> = Vec::new();
    for t in group.iter().filter(|b| b.kind != "waiting").flat_map(|b| &b.tried) {
        if !tried.iter().any(|seen| seen.file == t.file) {
            tried.push(t);
        }
    }
    let told = TOLD.into_iter().find(|s| tried.iter().any(|t| t.status == *s));
    let Some(status) = told.or_else(|| tried.first().map(|t| t.status.as_str())) else {
        return untried(wrong, folder);
    };
    let of: Vec<&Tried> = tried.iter().copied().filter(|t| t.status == status).collect();
    let results: Vec<&ListedExperiment> =
        of.iter().filter_map(|t| experiments?.experiments.iter().find(|e| e.file == t.file)).filter(|e| measures(&e.result, group[0])).collect();
    let many = of.len();
    let name = of[0].name.as_str();
    let (title, detail) = match status {
        "running" if many == 1 => (trf!("Being tried: {name}", name = name), so_far(&results)),
        "running" => (trf!("{n} changes being tried", n = many), so_far(&results)),
        "proposed" if many == 1 => (trf!("Proposed: {name}", name = name), tr("Not started").to_owned()),
        "proposed" => (trf!("{n} changes proposed", n = many), tr("Not started").to_owned()),
        "adopted" if many == 1 => (trf!("Changed: {name}", name = name), since(&results)),
        "adopted" => (trf!("{n} changes already made", n = many), since(&results)),
        "rejected" | "rolled-back" if many == 1 => (trf!("Tried and dropped: {name}", name = name), tr("Nothing else is under way").to_owned()),
        "rejected" | "rolled-back" => (trf!("{n} changes tried and dropped", n = many), tr("Nothing else is under way").to_owned()),
        other => (format!("{other}: {name}"), String::new()),
    };
    Fix { title, detail, written: true }
}

/// Where to start when nothing was tried; what is not known to have been tried is said, not taken for none.
fn untried(wrong: &Wrong, folder: bool) -> Fix {
    let start = match wrong {
        Wrong::Fails | Wrong::Unreliable => tr("Start with a run that failed").to_owned(),
        Wrong::Repeated => tr("Start with why the first pass was not reused").to_owned(),
        Wrong::Frequent => tr("Start with what runs it so often").to_owned(),
        Wrong::Slow | Wrong::Other(_) => tr("Start with one of its runs").to_owned(),
    };
    let title = if folder { tr("Nothing tried yet") } else { tr("Not known if anything was tried") };
    Fix { title: title.to_owned(), detail: start, written: false }
}

/// Whether what an experiment compares is this check's running time: its figures then speak of it.
fn measures(result: &ExperimentResult, b: &Bottleneck) -> bool {
    let of = |key: &str| result.experiment.get("baseline").and_then(|s| s.get(key)).and_then(|v| v.as_str()).unwrap_or_default();
    result.metric() == "run_seconds" && of("repo") == b.repo && (of("check") == b.check || of("label") == b.check)
}

const TOO_FEW: &str = later("Too few runs yet to compare");

/// What the candidate takes so far; with several under way, Experiments has each.
fn so_far(results: &[&ListedExperiment]) -> String {
    let [only] = results else { return tr("Experiments shows each comparison").to_owned() };
    let r = &only.result;
    match (r.candidate_median, r.baseline_median) {
        (Some(new), Some(old)) if !r.insufficient() => {
            trf!("{new} so far, instead of {old}", new = fmt::seconds(new), old = fmt::seconds(old))
        }
        _ => tr(TOO_FEW).to_owned(),
    }
}

/// Whether the check's runs take less since the changes adopted: what was compared, never a cause.
fn since(results: &[&ListedExperiment]) -> String {
    let verdicts: Vec<&str> = results.iter().filter_map(|e| e.after.as_ref()).map(|a| a.verdict.as_str()).collect();
    let (less, more) = (verdicts.contains(&"lower"), verdicts.contains(&"higher"));
    match (less, more) {
        (true, true) => tr("The comparisons since then do not agree"),
        (true, false) => tr("Its runs take less time since then"),
        (false, true) => tr("Its runs take longer since then"),
        _ if verdicts.contains(&"no-difference") => tr("No clear difference since then"),
        _ if verdicts.is_empty() => tr("Not compared since then"),
        _ => tr(TOO_FEW),
    }
    .to_owned()
}

/// Hours as a person reads them: "9.4 h", "168 h".
pub fn hours(value: f64) -> String {
    if value >= 99.95 { format!("{value:.0} h") } else { format!("{value:.1} h") }
}

impl WhereTimeGoes {
    /// More time went in waiting, in one check, than in running any.
    fn waiting_first(&self) -> Option<&Wait> {
        self.waits.first().filter(|w| self.checks.first().is_none_or(|c| w.hours > c.hours))
    }

    /// Whether a wait is a problem: as big as the biggest checks, or a good part of what its own check ran.
    fn speaks(&self, w: &Wait) -> bool {
        let first = self.checks.first().map_or(0.0, |c| c.hours);
        let third = self.checks.iter().take(FIRST).next_back().map_or(0.0, |c| c.hours);
        w.hours >= third || (w.hours >= first * SMALL && w.share().is_some_and(|s| s >= LONG_WAIT))
    }

    /// The wait of a check, when it is long beside the time the check ran.
    fn long_wait(&self, c: &Check) -> Option<&Wait> {
        self.waits.iter().find(|w| w.repo == c.repo && w.check == c.check && w.share().is_some_and(|s| s >= LONG_WAIT) && self.speaks(w))
    }

    /// The answer, in one sentence.
    pub fn title(&self) -> String {
        match (self.waiting_first(), self.checks.first()) {
            (Some(_), _) => tr("Waiting for a turn takes the most time").to_owned(),
            (None, Some(c)) if self.long_wait(c).is_some() => {
                trf!("{check} takes the most time, and waits long for its turn", check = placed(&c.name(), &c.repo))
            }
            (None, Some(c)) => trf!("{check} takes the most time", check = placed(&c.name(), &c.repo)),
            (None, None) => tr("No check takes much time").to_owned(),
        }
    }

    /// How much it is, over how long, and what comes next: never a total, the checks' hours may overlap.
    pub fn lead(&self) -> String {
        let period = match self.days.map(|d| d.round().max(1.0)) {
            Some(d) => trn(d as usize, "the last day", "the last {n} days"),
            None => tr("the period read").to_owned(),
        };
        let Some(first) = self.checks.first() else {
            return trf!("In {period}, {runs} read.", period = period, runs = trn(self.runs as usize, "{n} run", "{n} runs"));
        };
        let spent = if first.partial { trf!("At least {hours}", hours = hours(first.hours)) } else { hours(first.hours) };
        let said = match self.waiting_first() {
            Some(w) => trf!("{check} waited {hours} in {period}.", check = placed(&w.name(), &w.repo), hours = hours(w.hours), period = period),
            None => trf!("{hours} in {period}.", hours = spent, period = period),
        };
        match self.checks.get(1).filter(|_| self.waiting_first().is_none()) {
            Some(next) => {
                let then = trf!("Next comes {check}, with {hours}.", check = placed(&next.name(), &next.repo), hours = hours(next.hours));
                format!("{said} {then}")
            }
            None => said,
        }
    }

    /// Whether waiting is a problem, and the line that says how much there was: its biggest case, beside
    /// the time the same check ran. A quiet line gives the figures and judges nothing.
    pub fn waiting(&self) -> (bool, String) {
        let loud = self.waits.iter().find(|w| self.speaks(w));
        let Some(w) = loud.or(self.waits.first()) else {
            return (false, tr("FORJEN lists no wait for a turn among the biggest costs.").to_owned());
        };
        let (check, time) = (placed(&w.name(), &w.repo), hours(w.hours));
        let said = match (w.share(), w.ran.map(hours)) {
            (Some(s), Some(ran)) if s > 1.0 => {
                trf!("The runs of {check} waited {time} for a turn, longer than the {ran} they ran.", check = check, time = time, ran = ran)
            }
            (Some(s), Some(ran)) if s >= 0.75 => {
                trf!("The runs of {check} waited {time} for a turn, almost as long as the {ran} they ran.", check = check, time = time, ran = ran)
            }
            (Some(s), Some(ran)) if s >= LONG_WAIT => {
                trf!(
                    "The runs of {check} waited {time} for a turn, at least half as long as the {ran} they ran.",
                    check = check,
                    time = time,
                    ran = ran
                )
            }
            (_, Some(ran)) => trf!("The runs of {check} waited {time} for a turn, and ran for {ran}.", check = check, time = time, ran = ran),
            _ => {
                let each = w.each().map_or_else(|| fmt::UNKNOWN.to_owned(), fmt::about);
                trf!("The runs of {check} waited {time} for a turn, {each} each on average.", check = check, time = time, each = each)
            }
        };
        if loud.is_some() { (true, said) } else { (false, trf!("The longest wait: {said}", said = said)) }
    }
}

/// A check and the repository it is of, in a sentence.
fn placed(check: &str, repo: &str) -> String {
    if repo.is_empty() { check.to_owned() } else { trf!("{check} in {repo}", check = check, repo = repo) }
}

/// How long the runs of one check take, where they ran.
#[derive(Clone, Debug, PartialEq)]
pub struct Length {
    pub name: String,
    pub repo: String,
    /// In CI or outside it, when the check ran in both: the same name can be very different work.
    pub place: Option<&'static str>,
    pub runs: u32,
    /// Half of the runs take less.
    pub usual: f64,
    /// One in twenty takes longer.
    pub slowest: f64,
}

/// How long each of `checks` takes, from the flow: the runs CI reported and the others, apart. A check the
/// flow does not have, or has too few runs of, is left out.
pub fn lengths(checks: &[Check], flow: &FlowReport) -> Vec<Length> {
    checks
        .iter()
        .flat_map(|c| {
            let of: Vec<_> = flow
                .verifications
                .iter()
                .filter(|v| !crate::delivery::planned(v) && v.repo == c.repo && v.tier == c.check && v.executions >= crate::perf::MIN_RUNS)
                .collect();
            let both = of.len() > 1;
            of.into_iter().map(move |v| Length {
                name: c.name(),
                repo: c.repo.clone(),
                place: both.then(|| if v.source == "ci" { tr("in CI") } else { tr("outside CI") }),
                runs: v.executions,
                usual: v.p50,
                slowest: v.p95,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n;
    use crate::model::org::AfterResult;
    use forjen_contract::flow::Verification;

    fn b(kind: &str, repo: &str, check: &str, hours: f64, runs: u32) -> Bottleneck {
        let evidence = vec![format!("{kind:a<8}{}", "0".repeat(24)).replace(|c: char| !c.is_ascii_hexdigit(), "b")];
        Bottleneck {
            id: format!("{kind}:{repo}:{check}"),
            kind: kind.into(),
            repo: repo.into(),
            check: check.into(),
            hours,
            runs,
            evidence,
            ..Default::default()
        }
    }

    fn report(bottlenecks: Vec<Bottleneck>) -> BottleneckReport {
        BottleneckReport { from: 1.0, to: 1.0 + 30.0 * 86_400.0, runs: 900, bottlenecks, ..Default::default() }
    }

    fn tried(mut b: Bottleneck, list: &[(&str, &str)]) -> Bottleneck {
        b.tried = list.iter().map(|(name, status)| Tried { file: format!("{name}.toml"), name: (*name).into(), status: (*status).into() }).collect();
        b
    }

    fn experiment(name: &str, verdict: &str, after: Option<&str>) -> ListedExperiment {
        let result = serde_json::from_value(serde_json::json!({
            "experiment": {"name": name, "metric": "run_seconds", "baseline": {"repo": "api", "label": "test"}},
            "baseline_runs": 20, "baseline_median": 530.0, "candidate_runs": 12, "candidate_median": 260.0, "verdict": verdict
        }))
        .unwrap();
        ListedExperiment {
            file: format!("{name}.toml"),
            result,
            after: after.map(|v| AfterResult { verdict: v.into(), ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn a_check_is_one_line_however_many_ways_it_was_measured() {
        let t = read(
            &report(vec![
                b("slow", "web", "e2e", 6.0, 30),
                b("flaky", "web", "e2e", 3.1, 14),
                b("failing", "web", "e2e", 1.0, 4),
                b("waiting", "web", "e2e", 2.0, 20),
                b("slow", "api", "test", 9.4, 64),
                b("failing", "api", "test", 1.1, 8),
            ]),
            None,
            true,
        );
        assert_eq!(t.checks.len(), 2);
        let (first, second) = (&t.checks[0], &t.checks[1]);
        assert_eq!((first.name().as_str(), first.hours, &first.wrong), ("test", 9.4, &Wrong::Slow), "the most hours first");
        assert_eq!(first.says, "64 runs, about 9 minutes each on average. 8 of 64 failed.");
        assert_eq!((second.hours, &second.wrong), (6.0, &Wrong::Unreliable), "its parts are not added to it, nor its wait");
        assert_eq!(second.says, "30 runs, about 12 minutes each on average. 14 of 30 failed, and the same code passed in other runs.");
        assert_eq!(second.fix.detail, "Start with a run that failed");
        assert_eq!(t.title(), "test in api takes the most time");
        assert_eq!(t.lead(), "9.4 h in the last 30 days. Next comes e2e in web, with 6.0 h.");
    }

    #[test]
    fn a_short_check_costs_by_how_often_it_runs() {
        let t = read(&report(vec![b("slow", "web", "lint", 21.6, 3140)]), None, true);
        assert_eq!(t.checks[0].wrong, Wrong::Frequent);
        assert_eq!(t.checks[0].says, "3140 runs, about 25 seconds each on average.");
        assert_eq!(t.lead(), "21.6 h in the last 30 days.", "nothing comes next");
    }

    #[test]
    fn a_part_listed_without_its_whole_is_a_floor() {
        let t = read(&report(vec![b("repeated", "api", "lint", 1.2, 7)]), None, false);
        assert!(t.checks[0].partial);
        assert_eq!(t.lead(), "At least 1.2 h in the last 30 days.");
        assert_eq!(t.checks[0].says, "7 runs checked code that had already passed.");
        assert_eq!(t.checks[0].fix.title, "Not known if anything was tried", "no folder of experiments: not the same as none");
    }

    /// Three checks that ran 20, 10 and 8 hours, and a wait of `check`.
    fn with_wait(check: &str, hours: f64) -> WhereTimeGoes {
        let ran = [b("slow", "a", "x", 20.0, 10), b("slow", "a", "y", 10.0, 10), b("slow", "a", "z", 8.0, 10), b("slow", "a", "tiny", 0.2, 10)];
        read(&report(ran.into_iter().chain([b("waiting", "a", check, hours, 60)]).collect()), None, true)
    }

    #[test]
    fn a_wait_speaks_up_beside_the_biggest_checks() {
        // Its own check is not listed: only the ranking can tell.
        assert_eq!(
            with_wait("w", 7.9).waiting(),
            (false, "The longest wait: The runs of w in a waited 7.9 h for a turn, about 8 minutes each on average.".into())
        );
        assert_eq!(with_wait("w", 8.0).waiting(), (true, "The runs of w in a waited 8.0 h for a turn, about 8 minutes each on average.".into()));
        assert_eq!(with_wait("x", 9.0).waiting(), (true, "The runs of x in a waited 9.0 h for a turn, and ran for 20.0 h.".into()));
    }

    #[test]
    fn a_wait_speaks_up_beside_the_time_its_own_check_ran() {
        assert_eq!(
            with_wait("y", 4.9).waiting(),
            (false, "The longest wait: The runs of y in a waited 4.9 h for a turn, and ran for 10.0 h.".into())
        );
        let half = with_wait("y", 5.0);
        assert_eq!(half.waiting(), (true, "The runs of y in a waited 5.0 h for a turn, at least half as long as the 10.0 h they ran.".into()));
        assert_eq!(half.checks[1].says, "10 runs, about 60 minutes each on average. They also waited 5.0 h for a turn.");
        assert!(with_wait("y", 7.5).waiting().1.contains("almost as long as the 10.0 h they ran"));
        assert!(with_wait("y", 10.1).waiting().1.contains("longer than the 10.0 h they ran"));
        assert!(!with_wait("tiny", 1.9).waiting().0, "many times what it ran, and still small beside the rest");
        assert!(!read(&report(vec![b("slow", "a", "x", 9.0, 10)]), None, true).waiting().0);
    }

    #[test]
    fn a_long_wait_outside_the_biggest_one_speaks_up_too() {
        let t = read(
            &report(vec![
                b("slow", "a", "x", 40.0, 10),
                b("slow", "a", "y", 30.0, 10),
                b("slow", "a", "z", 20.0, 10),
                b("slow", "a", "short", 6.0, 10),
                b("waiting", "a", "x", 10.0, 10),
                b("waiting", "a", "short", 5.0, 10),
            ]),
            None,
            true,
        );
        assert_eq!(t.waiting(), (true, "The runs of short in a waited 5.0 h for a turn, almost as long as the 6.0 h they ran.".into()));
    }

    #[test]
    fn the_title_follows_the_same_rule() {
        assert_eq!(with_wait("x", 9.9).title(), "x in a takes the most time");
        assert_eq!(with_wait("x", 10.0).title(), "x in a takes the most time, and waits long for its turn");
        assert_eq!(with_wait("y", 10.0).title(), "x in a takes the most time", "another check's wait is told under it");
        assert_eq!(with_wait("w", 20.1).title(), "Waiting for a turn takes the most time");
        assert_eq!(with_wait("w", 20.1).lead(), "w in a waited 20.1 h in the last 30 days.");
    }

    #[test]
    fn failures_are_counted_together_beside_their_total() {
        let of = |list: Vec<Bottleneck>| read(&report(list), None, true).checks[0].says.clone();
        let both = of(vec![b("slow", "a", "x", 9.0, 90), b("failing", "a", "x", 2.0, 20), b("flaky", "a", "x", 1.0, 5)]);
        assert!(both.ends_with("25 of 90 failed."), "{both}");
        assert_eq!(of(vec![b("failing", "a", "x", 2.0, 20)]), "20 runs failed.");
        assert!(of(vec![b("slow", "a", "x", 9.0, 90), b("repeated", "a", "x", 2.0, 20)]).ends_with("20 of 90 checked code that had already passed."));
    }

    #[test]
    fn nothing_listed_is_said_with_what_was_read() {
        let t = read(&report(vec![]), None, true);
        assert_eq!((t.title().as_str(), t.lead().as_str()), ("No check takes much time", "In the last 30 days, 900 runs read."));
        assert_eq!(read(&BottleneckReport::default(), None, true).lead(), "In the period read, 0 runs read.");
    }

    #[test]
    fn a_fix_under_way_is_told_before_what_was_decided() {
        let list = |e: Vec<ListedExperiment>| ExperimentList { experiments: e, ..Default::default() };
        let of = |tries: &[(&str, &str)], e: Vec<ListedExperiment>| {
            read(&report(vec![tried(b("slow", "api", "test", 9.4, 64), tries)]), Some(&list(e)), true).checks[0].fix.clone()
        };
        let running = of(&[("old", "adopted"), ("shards", "running")], vec![experiment("shards", "lower", None)]);
        assert_eq!((running.title.as_str(), running.detail.as_str()), ("Being tried: shards", "4m 20s so far, instead of 8m 50s"));
        let few = of(&[("shards", "running")], vec![experiment("shards", "insufficient-evidence", None)]);
        assert_eq!(few.detail, "Too few runs yet to compare");
        let adopted =
            of(&[("a", "adopted"), ("b", "adopted"), ("c", "rejected")], vec![experiment("a", "", Some("higher")), experiment("b", "", None)]);
        assert_eq!((adopted.title.as_str(), adopted.detail.as_str()), ("2 changes already made", "Its runs take longer since then"));
        assert_eq!(of(&[("a", "adopted")], vec![]).detail, "Not compared since then", "the experiments were not read");
        assert_eq!(of(&[("a", "proposed")], vec![]).detail, "Not started");
        assert!(running.written && !of(&[], vec![]).written);
    }

    #[test]
    fn an_experiment_on_something_else_gives_no_figure() {
        let mut other = experiment("shards", "lower", None);
        other.result.experiment["baseline"]["label"] = "build".into();
        let list = ExperimentList { experiments: vec![other], ..Default::default() };
        let t = read(&report(vec![tried(b("slow", "api", "test", 9.4, 64), &[("shards", "running")])]), Some(&list), true);
        assert_eq!(t.checks[0].fix.detail, "Experiments shows each comparison");
    }

    #[test]
    fn a_check_keeps_its_repository_out_of_its_name_and_a_command_is_cut() {
        assert_eq!(name("api", "api test:one"), "test:one");
        assert_eq!(name("api", "apiary"), "apiary", "another word");
        assert_eq!(name("api", "api"), "api");
        assert_eq!(name("web", &"pnpm build  ".repeat(9)).chars().count(), NAME + 1);
    }

    #[test]
    fn a_length_keeps_ci_apart_and_leaves_out_what_is_too_little() {
        let v = |source: &str, runs: u32, p50: f64| Verification {
            repo: "api".into(),
            tier: "test".into(),
            source: source.into(),
            executions: runs,
            p50,
            p95: p50 * 3.0,
            ..Default::default()
        };
        let checks = read(&report(vec![b("slow", "api", "test", 9.4, 64), b("slow", "api", "build", 1.0, 9)]), None, true).checks;
        let flow = |list: Vec<Verification>| FlowReport { verifications: list, ..Default::default() };
        let both = lengths(&checks, &flow(vec![v("ci", 50, 600.0), v("engine", 14, 15.0), v("rein-local", 99, 1.0)]));
        assert_eq!(both.iter().map(|l| (l.place, l.usual)).collect::<Vec<_>>(), [(Some("in CI"), 600.0), (Some("outside CI"), 15.0)]);
        assert_eq!(lengths(&checks, &flow(vec![v("ci", 50, 600.0)]))[0].place, None);
        assert!(lengths(&checks, &flow(vec![v("ci", 2, 600.0)])).is_empty());
    }

    #[test]
    fn it_reads_well_in_spanish() {
        i18n::isolate();
        i18n::set(i18n::Lang::Spanish);
        let t = read(&report(vec![b("slow", "api", "test", 9.4, 64), b("flaky", "api", "test", 5.0, 14)]), None, true);
        assert_eq!(t.title(), "test en api es lo que más tiempo toma");
        assert_eq!(t.lead(), "9.4 h en los últimos 30 días.");
        assert_eq!(
            t.checks[0].says,
            "64 ejecuciones, unos 9 minutos cada una en promedio. Fallaron 14 de 64, y el mismo código pasó en otras ejecuciones."
        );
    }
}

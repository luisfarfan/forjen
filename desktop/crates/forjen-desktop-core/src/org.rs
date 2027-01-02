//! Organization: one organization's harness, bottlenecks and experiments, kept strictly apart from every
//! other organization's. What is shown is what FORJEN answered for that organization (`FORJEN_ORG` on each
//! request); nothing is ranked, scored or counted again here beyond grouping what the documents list.
//!
//! The documents are read when their view opens, kept until the person reads them again, and forgotten
//! when another organization is chosen: an answer to a read made for an organization no longer chosen
//! (or chosen again since) is dropped by its [`Ticket`].

use crate::i18n::tr;
use std::path::{Path, PathBuf};

use forjen_contract::harness::{DiscoveredRepo, HarnessState, KnowledgeClass};

use crate::model::org::{Bottleneck, BottleneckReport, ExperimentList, ListedExperiment};
use crate::model::{CheckoutReport, HarnessDiscovery, HarnessReport, InventoryReport, InventoryTasks};
use crate::overview::Level;
use crate::request::{Org, run_id_ok};
use crate::settings::OrgEntry;
use crate::source::Source;

/// The views of an organization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OrgView {
    #[default]
    Harness,
    Bottlenecks,
    Experiments,
}

impl OrgView {
    pub const ALL: [OrgView; 3] = [OrgView::Harness, OrgView::Bottlenecks, OrgView::Experiments];

    pub fn title(self) -> &'static str {
        match self {
            OrgView::Harness => "Harness",
            OrgView::Bottlenecks => "Bottlenecks",
            OrgView::Experiments => "Experiments",
        }
    }
}

/// One of an organization's documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrgDoc {
    /// `harness status`: cheap, read when Harness opens.
    Status,
    /// `harness plan`: minutes on a fleet; read only when asked.
    Plan,
    /// `harness discover ROOT`: reads a whole workspace; read only when asked, for a folder chosen.
    Discovery,
    /// `harness checkouts ROOT`: every checkout of each repository; read only when asked.
    Checkouts,
    /// `harness inventory ROOT`: reads every repository's files; read only when asked, for the workspace
    /// chosen, with `InventoryTasks` (`--tasks`, FORJEN 0.9.0) beside it.
    Inventory,
    InventoryTasks,
    Bottlenecks,
    Experiments,
    /// `tools check` in the harness root: milliseconds, read with the status.
    Tools,
}

/// What was read for the organization chosen.
#[derive(Default)]
pub struct OrgDocs {
    pub status: Source<HarnessReport>,
    pub plan: Source<HarnessReport>,
    pub discovery: Source<HarnessDiscovery>,
    pub checkouts: Source<CheckoutReport>,
    pub inventory: Source<InventoryReport>,
    pub inventory_tasks: Source<InventoryTasks>,
    pub bottlenecks: Source<BottleneckReport>,
    pub experiments: Source<ExperimentList>,
    /// `tools check` in the harness root: the tools the harness requires.
    pub tools: Source<forjen_contract::lifecycle::ToolsReport>,
}

impl OrgDocs {
    pub fn idle(&self, doc: OrgDoc) -> bool {
        match doc {
            OrgDoc::Status => matches!(self.status, Source::Idle),
            OrgDoc::Plan => matches!(self.plan, Source::Idle),
            OrgDoc::Discovery => matches!(self.discovery, Source::Idle),
            OrgDoc::Checkouts => matches!(self.checkouts, Source::Idle),
            OrgDoc::Inventory => matches!(self.inventory, Source::Idle),
            OrgDoc::InventoryTasks => matches!(self.inventory_tasks, Source::Idle),
            OrgDoc::Bottlenecks => matches!(self.bottlenecks, Source::Idle),
            OrgDoc::Experiments => matches!(self.experiments, Source::Idle),
            OrgDoc::Tools => matches!(self.tools, Source::Idle),
        }
    }
}

/// Which organization a read was made for, and in which turn of choosing it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub org: Org,
    generation: u64,
}

/// The organization chosen, what was read for it, and the view open.
#[derive(Default)]
pub struct OrgState {
    pub selected: Option<OrgEntry>,
    pub view: OrgView,
    pub docs: OrgDocs,
    /// The workspace discovered last, chosen by the person.
    pub workspace: Option<PathBuf>,
    generation: u64,
    /// The person chose this machine (no organization): kept when the settings change.
    this_machine: bool,
    /// Looking for the organizations of this machine (their harness roots): how many were found.
    pub finding: Source<usize>,
}

impl OrgState {
    /// Chooses `entry`. Another organization, or the same one with another harness root or experiments
    /// folder, forgets everything read; true when it did.
    pub fn select(&mut self, entry: Option<OrgEntry>) -> bool {
        self.this_machine = false;
        if self.selected == entry {
            return false;
        }
        let same = |a: &OrgEntry, b: &OrgEntry| a.name == b.name && a.harness == b.harness;
        if let (Some(now), Some(next)) = (&self.selected, &entry)
            && same(now, next)
        {
            // Only its experiments folder changed: what depends on it is read again; the harness stays.
            self.selected = entry;
            self.docs.experiments = Source::Idle;
            self.docs.bottlenecks = Source::Idle;
            return true;
        }
        self.selected = entry;
        self.docs = OrgDocs::default();
        self.workspace = None;
        self.generation += 1;
        true
    }

    /// Chooses this machine, no organization: what was read for one is forgotten, and the choice stays
    /// when the settings change. True when it changed what is shown.
    pub fn choose_machine(&mut self) -> bool {
        let changed = self.select(None);
        self.this_machine = true;
        changed
    }

    /// After the settings changed: the organization chosen stays if it is still listed (as it is listed
    /// now), else the first one is chosen.
    pub fn reconcile(&mut self, list: &[OrgEntry]) -> bool {
        if self.this_machine {
            return false;
        }
        let kept = self.selected.as_ref().and_then(|s| list.iter().find(|o| o.name == s.name));
        let next = kept.or_else(|| list.iter().find(|o| o.org().is_some())).cloned();
        self.select(next)
    }

    /// The organization chosen, when its name is one FORJEN accepts.
    /// The name of the organization chosen, if any.
    pub fn name(&self) -> Option<String> {
        self.selected.as_ref().map(|o| o.name.clone())
    }

    pub fn org(&self) -> Option<Org> {
        self.selected.as_ref().and_then(OrgEntry::org)
    }

    pub fn harness_root(&self) -> Option<&Path> {
        self.selected.as_ref().and_then(|o| o.harness.as_deref())
    }

    pub fn experiments_dir(&self) -> Option<&Path> {
        self.selected.as_ref().and_then(|o| o.experiments.as_deref())
    }

    /// Chooses the workspace whose repositories are discovered and inventoried. Another one forgets what
    /// was read of the one before: two workspaces are never shown as one.
    pub fn choose_workspace(&mut self, dir: PathBuf) {
        if self.workspace.as_ref() != Some(&dir) {
            self.docs.discovery = Source::Idle;
            self.docs.checkouts = Source::Idle;
            self.docs.inventory = Source::Idle;
            self.docs.inventory_tasks = Source::Idle;
            self.workspace = Some(dir);
        }
    }

    /// The ticket a read made now carries.
    pub fn ticket(&self) -> Option<Ticket> {
        self.org().map(|org| Ticket { org, generation: self.generation })
    }

    /// Whether an answer to a read made under `ticket` still belongs here.
    pub fn accepts(&self, ticket: &Ticket) -> bool {
        self.ticket().as_ref() == Some(ticket)
    }

    /// What to read for `view`: what it shows the first time it opens, or (`again`, ⌘R) everything it
    /// shows that was read. The costly documents (plan, discovery) are read only once asked for.
    pub fn to_read(&self, view: OrgView, again: bool) -> Vec<OrgDoc> {
        let (opening, asked): (&[OrgDoc], &[OrgDoc]) = match view {
            OrgView::Harness => {
                (&[OrgDoc::Status, OrgDoc::Tools], &[OrgDoc::Plan, OrgDoc::Discovery, OrgDoc::Checkouts, OrgDoc::Inventory, OrgDoc::InventoryTasks])
            }
            OrgView::Bottlenecks => (&[OrgDoc::Bottlenecks, OrgDoc::Experiments], &[]),
            OrgView::Experiments => (&[OrgDoc::Experiments], &[]),
        };
        let possible = |d: &&OrgDoc| match d {
            OrgDoc::Status | OrgDoc::Plan | OrgDoc::Tools => self.harness_root().is_some(),
            OrgDoc::Experiments => self.experiments_dir().is_some(),
            OrgDoc::Discovery | OrgDoc::Checkouts | OrgDoc::Inventory | OrgDoc::InventoryTasks => self.workspace.is_some(),
            OrgDoc::Bottlenecks => true,
        };
        let first = opening.iter().filter(|d| again || self.docs.idle(**d));
        let read_before = asked.iter().filter(|d| again && !self.docs.idle(**d));
        first.chain(read_before).filter(possible).copied().collect()
    }
}

/// Where the harness or one of its repositories stands, as a level and a word.
pub fn harness_state(state: HarnessState) -> (Level, &'static str) {
    match state {
        HarnessState::Current => (Level::Ok, tr("up to date")),
        HarnessState::Drift => (Level::Attention, tr("behind")),
        HarnessState::Moved => (Level::Attention, tr("moved")),
        HarnessState::Unable => (Level::Unknown, tr("can’t be read")),
        HarnessState::Absent => (Level::Unknown, tr("not on this machine")),
    }
}

/// The repositories of a report by state, in a fixed order, only the states present.
pub fn by_state(report: &HarnessReport) -> Vec<(HarnessState, usize)> {
    [HarnessState::Current, HarnessState::Drift, HarnessState::Moved, HarnessState::Unable, HarnessState::Absent]
        .into_iter()
        .map(|s| (s, report.repos.iter().filter(|r| r.state == s).count()))
        .filter(|(_, n)| *n > 0)
        .collect()
}

/// A knowledge class in words: which of them the harness can take in.
pub fn class_text(class: KnowledgeClass) -> &'static str {
    match class {
        KnowledgeClass::ForjenOwned => tr("FORJEN's"),
        KnowledgeClass::Portable => tr("portable"),
        KnowledgeClass::RepoSpecific => tr("repository's own"),
        KnowledgeClass::Adapter => tr("adapter"),
        KnowledgeClass::SecretBearing => tr("holds a credential"),
    }
}

/// A repository's agent files by class, most first.
pub fn by_class(repo: &DiscoveredRepo) -> Vec<(KnowledgeClass, usize)> {
    let classes =
        [KnowledgeClass::Portable, KnowledgeClass::RepoSpecific, KnowledgeClass::Adapter, KnowledgeClass::SecretBearing, KnowledgeClass::ForjenOwned];
    let mut list: Vec<(KnowledgeClass, usize)> =
        classes.into_iter().map(|c| (c, repo.files.iter().filter(|f| f.class == c).count())).filter(|(_, n)| *n > 0).collect();
    list.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    list
}

/// What a bottleneck's kind adds up, in a sentence; one FORJEN adds later by its own name.
pub fn kind_text(kind: &str) -> String {
    match kind {
        "slow" => "time the check's runs took".into(),
        "waiting" => "time its runs waited for room".into(),
        "failing" => "failed runs of a proof that never passed".into(),
        "flaky" => "failed runs of a proof that also passed: where to look, not proof".into(),
        "repeated" => "passes of a proof already proven, run again instead of reused".into(),
        other => other.replace('-', " "),
    }
}

/// How much the runs behind a figure can carry, as FORJEN graded it.
pub fn confidence_level(confidence: &str) -> Level {
    match confidence {
        "high" => Level::Ok,
        "medium" => Level::Attention,
        _ => Level::Unknown,
    }
}

/// What the bottleneck document does not measure, said on every bottleneck rather than left out.
pub const NOT_MEASURED: [(&str, &str); 2] = [("Cost to fix", "not measured"), ("Risk of the fix", "not measured")];

/// The runs of the evidence a person can open (run ids), in FORJEN's order.
pub fn openable_runs(b: &Bottleneck) -> Vec<&str> {
    b.evidence.iter().map(String::as_str).filter(|id| run_id_ok(id)).collect()
}

/// The window of a report, in days.
pub fn window_days(report: &BottleneckReport) -> Option<f64> {
    (report.to > report.from && report.from > 0.0).then(|| (report.to - report.from) / 86_400.0)
}

/// Where an experiment stands, as a level and a word (`proposed` when its file keeps no record).
pub fn experiment_status(e: &ListedExperiment) -> (Level, String) {
    let status = e.record.as_ref().map_or("proposed", |r| if r.status.is_empty() { "proposed" } else { r.status.as_str() });
    let level = match status {
        "adopted" => Level::Ok,
        "rejected" | "rolled-back" => Level::Attention,
        _ => Level::Unknown,
    };
    (level, status.to_owned())
}

/// A verdict in words: too few runs is never "no difference".
pub fn verdict_text(verdict: &str) -> &str {
    match verdict {
        "insufficient-evidence" => tr("insufficient evidence: nothing is said"),
        "no-difference" => tr("no difference the runs can tell from chance"),
        "lower" => tr("lower"),
        "higher" => tr("higher"),
        other => other,
    }
}

/// At most this many folders are asked whether they are a harness root: each answer takes ~10 ms when
/// it is not one.
pub const MAX_PROBED: usize = 60;

/// The folders worth asking whether they are an organization's harness root: the repositories the run
/// history names, each once, shortest path first (a main checkout before the worktrees under it), at most
/// [`MAX_PROBED`]. FORJEN has no command that lists organizations; each harness names its own.
pub fn harness_candidates(roots: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut list: Vec<PathBuf> = roots.into_iter().collect();
    list.sort_by_key(|p| (p.components().count(), p.clone()));
    list.dedup();
    list.truncate(MAX_PROBED);
    list
}

/// The main checkout a worktree belongs to, from git's own pointer in it (`.git` is then a file:
/// `gitdir: <main>/.git/worktrees/<name>`); `root` itself when it is a main checkout or not git's.
pub fn main_checkout(root: &Path, dot_git: Option<&str>) -> PathBuf {
    let main = dot_git
        .and_then(|text| text.trim().strip_prefix("gitdir:"))
        .and_then(|dir| dir.trim().split_once("/.git/worktrees/"))
        .map(|(main, _)| PathBuf::from(main));
    main.filter(|m| m.is_absolute()).unwrap_or_else(|| root.to_path_buf())
}

/// One organization FORJEN named for a harness root, with its experiments folder when it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub org: String,
    pub harness: PathBuf,
    pub experiments: Option<PathBuf>,
}

/// `list` with the organizations found added: one per name, the first harness found for it. An
/// organization already named keeps what the person set; one named without a harness root gets it.
pub fn with_found(list: &[OrgEntry], found: &[Found]) -> Vec<OrgEntry> {
    let mut out = list.to_vec();
    for f in found {
        match out.iter_mut().find(|o| o.name == f.org) {
            Some(entry) if entry.harness.is_none() => {
                entry.harness = Some(f.harness.clone());
                entry.experiments = entry.experiments.clone().or_else(|| f.experiments.clone());
            }
            Some(_) => {}
            None => out.push(OrgEntry { name: f.org.clone(), harness: Some(f.harness.clone()), experiments: f.experiments.clone() }),
        }
    }
    out
}

/// The folder an organization's repositories sit in beside its harness: the harness's parent, only when
/// the report places every repository there (`../<name>`). Any other layout has no default: the person
/// chooses the folder, so nothing outside the fleet is read without asking.
pub fn sibling_workspace(root: &Path, report: &HarnessReport) -> Option<PathBuf> {
    let beside = |p: &str| p.strip_prefix("../").is_some_and(|n| !n.is_empty() && !n.contains('/') && n != "..");
    (!report.repos.is_empty() && report.repos.iter().all(|r| beside(&r.path))).then(|| root.parent().map(Path::to_path_buf)).flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_workspace_is_the_harness_folder_only_when_every_repository_sits_beside_it() {
        use forjen_contract::harness::HarnessRepo;
        let report = |paths: &[&str]| HarnessReport {
            repos: paths
                .iter()
                .map(|p| HarnessRepo { path: (*p).into(), ..serde_json::from_str(r#"{"path":"x","state":"current"}"#).unwrap() })
                .collect(),
            ..serde_json::from_str(r#"{"schema":1,"forjen":"0","org":"acme","state":"current","repos":[]}"#).unwrap()
        };
        let root = Path::new("/w/acme-harness");
        assert_eq!(super::sibling_workspace(root, &report(&["../api", "../web"])), Some(PathBuf::from("/w")));
        assert_eq!(super::sibling_workspace(root, &report(&["../api", "/elsewhere/web"])), None, "a repository elsewhere: ask");
        assert_eq!(super::sibling_workspace(root, &report(&["../a/b"])), None);
        assert_eq!(super::sibling_workspace(root, &report(&[])), None, "no fleet read: ask");
    }

    #[test]
    fn organizations_are_found_where_their_harness_is_and_nothing_set_is_overwritten() {
        use super::{Found, harness_candidates, with_found};
        use crate::settings::OrgEntry;
        use std::path::PathBuf;
        let roots = ["/w/acme-harness/worktrees/x", "/w/api", "/w/acme-harness", "/w/api"].map(PathBuf::from);
        assert_eq!(
            harness_candidates(roots),
            ["/w/acme-harness", "/w/api", "/w/acme-harness/worktrees/x"].map(PathBuf::from),
            "each once, main checkout before its worktrees"
        );
        let found = |org: &str, h: &str| Found { org: org.into(), harness: h.into(), experiments: None };
        let set = OrgEntry { name: "beta".into(), harness: Some("/mine".into()), experiments: None };
        let list = with_found(
            std::slice::from_ref(&set),
            &[found("acme", "/w/acme-harness"), found("acme", "/w/acme-harness/worktrees/x"), found("beta", "/other")],
        );
        assert_eq!(list.len(), 2, "one per name");
        assert_eq!(list[0], set, "what the person set is kept");
        assert_eq!(list[1].harness.as_deref(), Some(std::path::Path::new("/w/acme-harness")), "the first harness found");
        let p = std::path::Path::new;
        assert_eq!(
            super::main_checkout(p("/o/hotfix"), Some("gitdir: /w/acme-harness/.git/worktrees/hotfix\n")),
            p("/w/acme-harness"),
            "a worktree: its main checkout"
        );
        assert_eq!(super::main_checkout(p("/w/acme-harness"), None), p("/w/acme-harness"), "a main checkout: itself");
        assert_eq!(super::main_checkout(p("/w/x"), Some("gitdir: ../relative/.git/worktrees/x")), p("/w/x"), "nothing guessed");
    }

    use super::*;
    use forjen_contract::harness::HarnessRepo;

    fn entry(name: &str, harness: Option<&str>) -> OrgEntry {
        OrgEntry { name: name.into(), harness: harness.map(PathBuf::from), experiments: None }
    }

    #[test]
    fn choosing_another_organization_forgets_what_was_read_and_drops_late_answers() {
        let mut state = OrgState::default();
        assert!(state.reconcile(&[entry("acme", Some("/a")), entry("beta", Some("/b"))]));
        assert_eq!(state.org().map(|o| o.as_str().to_owned()).as_deref(), Some("acme"), "the first is chosen");
        let acme = state.ticket().unwrap();
        state.docs.status.begin();

        assert!(state.select(Some(entry("beta", Some("/b")))));
        assert!(state.docs.idle(OrgDoc::Status), "nothing of acme's is kept");
        assert!(!state.accepts(&acme), "an answer for acme arriving now is dropped");
        assert!(state.accepts(&state.ticket().unwrap()));

        assert!(state.select(Some(entry("acme", Some("/a")))));
        assert!(!state.accepts(&acme), "nor after acme is chosen again: that read was of another turn");
        assert!(!state.select(Some(entry("acme", Some("/a")))), "choosing it again changes nothing");
    }

    #[test]
    fn a_change_of_harness_root_is_another_organization_to_read() {
        let mut state = OrgState::default();
        state.reconcile(&[entry("acme", Some("/a"))]);
        let before = state.ticket().unwrap();
        assert!(!state.reconcile(&[entry("acme", Some("/a")), entry("beta", None)]), "kept as it was");
        assert!(state.reconcile(&[entry("acme", Some("/elsewhere"))]));
        assert!(!state.accepts(&before));
        assert!(state.reconcile(&[]));
        assert!(state.org().is_none() && state.ticket().is_none(), "none listed: none chosen, nothing read");
    }

    #[test]
    fn this_machine_chosen_stays_chosen_when_the_settings_change() {
        let mut state = OrgState::default();
        state.reconcile(&[entry("acme", Some("/a"))]);
        let acme = state.ticket().unwrap();
        assert!(state.choose_machine(), "the organization's reads are forgotten");
        assert!(state.org().is_none() && !state.accepts(&acme));
        assert!(!state.reconcile(&[entry("acme", Some("/a"))]), "saving the settings does not choose an organization back");
        assert!(state.select(Some(entry("acme", Some("/a")))));
        assert!(state.reconcile(&[entry("beta", None)]), "an organization chosen again follows the settings as before");
    }

    #[test]
    fn choosing_its_experiments_folder_reads_again_only_what_depends_on_it() {
        let mut state = OrgState::default();
        state.reconcile(&[entry("acme", Some("/a"))]);
        let ticket = state.ticket().unwrap();
        state.docs.status.begin();
        state.docs.bottlenecks.begin();
        let with_folder = OrgEntry { experiments: Some("/e".into()), ..entry("acme", Some("/a")) };
        assert!(state.reconcile(&[with_folder]));
        assert!(!state.docs.idle(OrgDoc::Status), "the harness read stays");
        assert!(state.docs.idle(OrgDoc::Bottlenecks), "bottlenecks are marked against the experiments: read again");
        assert!(state.accepts(&ticket), "still the same organization");
        assert_eq!(state.to_read(OrgView::Experiments, false), [OrgDoc::Experiments]);
    }

    #[test]
    fn a_view_reads_what_it_shows_once_and_the_costly_documents_only_when_asked() {
        let mut state = OrgState::default();
        state.reconcile(&[entry("acme", Some("/a"))]);
        assert_eq!(state.to_read(OrgView::Harness, false), [OrgDoc::Status, OrgDoc::Tools]);
        state.docs.status.begin();
        state.docs.tools.begin();
        assert!(state.to_read(OrgView::Harness, false).is_empty(), "not on every visit");
        assert_eq!(state.to_read(OrgView::Harness, true), [OrgDoc::Status, OrgDoc::Tools], "plan and discovery wait to be asked");
        state.docs.plan.begin();
        assert_eq!(state.to_read(OrgView::Harness, true), [OrgDoc::Status, OrgDoc::Tools, OrgDoc::Plan], "and are read again once they were");
        assert_eq!(state.to_read(OrgView::Bottlenecks, false), [OrgDoc::Bottlenecks], "the experiments too, once their folder is chosen");
        assert!(state.to_read(OrgView::Experiments, false).is_empty(), "no folder of experiments chosen yet");
        state.select(Some(entry("beta", None)));
        assert!(state.to_read(OrgView::Harness, false).is_empty(), "no harness root, nothing asked");
    }

    #[test]
    fn another_workspace_forgets_what_was_read_of_the_one_before() {
        let mut state = OrgState::default();
        state.reconcile(&[entry("acme", Some("/a"))]);
        state.choose_workspace("/w".into());
        state.docs.discovery.begin();
        state.docs.inventory.begin();
        assert_eq!(
            state.to_read(OrgView::Harness, true),
            [OrgDoc::Status, OrgDoc::Tools, OrgDoc::Discovery, OrgDoc::Inventory],
            "read again once read"
        );
        assert!(state.docs.idle(OrgDoc::Checkouts), "what was not asked for is not read");
        state.choose_workspace("/w".into());
        assert!(!state.docs.idle(OrgDoc::Inventory), "the same workspace keeps what was read");
        state.choose_workspace("/other".into());
        assert!([OrgDoc::Discovery, OrgDoc::Checkouts, OrgDoc::Inventory, OrgDoc::InventoryTasks].iter().all(|d| state.docs.idle(*d)));
    }

    #[test]
    fn repositories_are_grouped_by_the_state_forjen_gave_them() {
        let repo = |state| HarnessRepo { path: "r".into(), id: None, state, new_path: None, changes: vec![], problems: vec![] };
        let report = HarnessReport {
            schema: 1,
            forjen: "0.7.1".into(),
            org: "acme".into(),
            state: HarnessState::Drift,
            repos: vec![repo(HarnessState::Current), repo(HarnessState::Drift), repo(HarnessState::Current)],
            conflicts: vec![],
            problems: vec![],
        };
        assert_eq!(by_state(&report), [(HarnessState::Current, 2), (HarnessState::Drift, 1)]);
        assert_eq!(harness_state(HarnessState::Unable), (Level::Unknown, "can’t be read"), "not judged is never shown as current");
        assert_eq!(harness_state(HarnessState::Absent), (Level::Unknown, "not on this machine"), "nor is a repository this machine lacks");
    }

    #[test]
    fn bottlenecks_say_what_is_not_measured_and_which_runs_can_be_opened() {
        let b = Bottleneck { evidence: vec!["f6bc4f9b97951993d03ba48a6b90886e".into(), "not a run".into()], ..Default::default() };
        assert_eq!(openable_runs(&b), ["f6bc4f9b97951993d03ba48a6b90886e"]);
        assert!(NOT_MEASURED.iter().all(|(_, v)| *v == "not measured"));
        assert_eq!(confidence_level("low"), Level::Unknown);
        assert_eq!(kind_text("queue-depth"), "queue depth", "a kind FORJEN adds later keeps its name");
        assert_eq!(window_days(&BottleneckReport::default()), None, "no runs, no window: unknown, not 0");
        assert_eq!(verdict_text("insufficient-evidence"), "insufficient evidence: nothing is said");
    }

    mod recorded {
        //! The organization's documents through the gateway, against answers recorded from a real `forjen`
        //! 0.7.1 (harness status and discover, anonymised and varied by hand) and written from the schemas of
        //! the unreleased `lab bottlenecks` and `lab experiments` (no released binary offers them yet).

        use super::super::*;
        use crate::exec::CancelToken;
        use crate::gateway::{Capabilities, Client, Recording, recorded_as};
        use crate::request::Request;
        use crate::source::Problem;

        const STATUS: &str = include_str!("../../forjen-desktop/tests/fixtures/harness-status.json");
        const DISCOVERY: &str = include_str!("../../forjen-desktop/tests/fixtures/harness-discovery.json");
        const INVENTORY: &str = include_str!("../../forjen-desktop/tests/fixtures/inventory.json");
        const TASKS: &str = include_str!("../../forjen-desktop/tests/fixtures/inventory-tasks.json");
        const CHECKOUTS: &str = include_str!("../../forjen-desktop/tests/fixtures/checkouts.json");
        const BOTTLENECKS: &str = include_str!("../../forjen-desktop/tests/fixtures/bottlenecks.json");
        const EXPERIMENTS: &str = include_str!("../../forjen-desktop/tests/fixtures/experiments.json");

        fn caps(extra: &[&str]) -> Capabilities {
            let schemas = ["harness-report", "harness-discovery"].iter().chain(extra).map(|s| (*s).to_owned()).collect();
            Capabilities { version: "0.7.1".into(), schemas, features: vec![] }
        }

        fn key(org: &str, request: Request) -> String {
            recorded_as(&Request::InOrg { org: Org::new(org).unwrap(), request: Box::new(request) }).unwrap()
        }

        #[test]
        fn each_organization_is_asked_with_its_own_name_and_gets_only_its_own_answer() {
            let root = Path::new("/work/acme-harness");
            let recording = Recording::default().answer(&key("acme", Request::HarnessStatus { root: root.into() }), 0, STATUS);
            let client = Client::new(recording);
            let (acme, beta, cancel) = (Org::new("acme").unwrap(), Org::new("beta").unwrap(), CancelToken::new());

            let report = client.org(&acme).harness_status(&caps(&[]), root, &cancel).unwrap();
            assert_eq!(report.org, "acme");
            assert_eq!(
                by_state(&report),
                [(HarnessState::Current, 2), (HarnessState::Drift, 1), (HarnessState::Moved, 1), (HarnessState::Unable, 1)]
            );
            assert_eq!(report.conflicts.len(), 1);
            assert!(client.org(&beta).harness_status(&caps(&[]), root, &cancel).is_err(), "the same command for beta is not acme's answer");
            assert_eq!(client.gateway.asked(&key("acme", Request::HarnessStatus { root: root.into() })), 1);
            assert_eq!(
                recorded_as(&Request::HarnessStatus { root: root.into() }).unwrap(),
                "-C /work/acme-harness harness status --json",
                "a request without an organization carries none"
            );
        }

        #[test]
        fn a_discovery_is_read_with_its_files_by_class() {
            let recording = Recording::default().answer(&key("acme", Request::HarnessDiscover { root: "/work/acme".into() }), 0, DISCOVERY);
            let client = Client::new(recording);
            let found = client.org(&Org::new("acme").unwrap()).discover(&caps(&[]), Path::new("/work/acme"), &CancelToken::new()).unwrap();
            assert_eq!(found.repos.len(), 4);
            assert!(by_class(&found.repos[0]).iter().any(|(c, _)| *c == KnowledgeClass::ForjenOwned));
            assert!(found.repos.iter().any(|r| !r.problems.is_empty()), "a repository that could not be judged says why");
        }

        #[test]
        fn checkouts_are_read_for_the_organization_and_only_when_offered() {
            let request = Request::HarnessCheckouts { root: "/work/acme".into() };
            let client = Client::new(Recording::default().answer(&key("acme", request.clone()), 0, CHECKOUTS));
            let (acme, cancel, root) = (Org::new("acme").unwrap(), CancelToken::new(), Path::new("/work/acme"));
            let report = client.org(&acme).checkouts(&caps(&["checkout-report"]), root, &cancel).unwrap();
            let search = crate::workspace::checkout_summary(&report.repos[0].checkouts);
            assert_eq!((search.total, search.uncommitted, search.missing, search.harness_differs), (3, 1, 1, 1));
            assert!(report.repos[1].checkouts.is_empty() && !report.unknowns.is_empty());
            assert!(matches!(client.org(&acme).checkouts(&caps(&[]), root, &cancel), Err(Problem::Unsupported { .. })));
            assert_eq!(client.gateway.asked(&key("acme", request)), 1, "a FORJEN without the document is not asked");
        }

        #[test]
        fn an_inventory_is_read_for_the_organization_and_only_when_offered() {
            let request = Request::HarnessInventory { root: "/work/acme".into() };
            let client = Client::new(Recording::default().answer(&key("acme", request.clone()), 126, INVENTORY));
            let acme = Org::new("acme").unwrap();
            let cancel = CancelToken::new();
            let report = client.org(&acme).inventory(&caps(&["inventory-report"]), Path::new("/work/acme"), &cancel).unwrap();
            assert_eq!(report.repos.len(), 3, "exit 126 (a repository not judged) still carries the report");
            assert_eq!(crate::workspace::totals(&report, None).suites, 5, "without the tasks' reading, no suite is a variant of another");
            let tasks_request = Request::HarnessInventoryTasks { root: "/work/acme".into() };
            let client = Client::new(Recording::default().answer(&key("acme", tasks_request), 0, TASKS));
            let tasks = client.org(&acme).inventory_tasks(&caps(&["inventory-tasks"]), Path::new("/work/acme"), &cancel).unwrap();
            let totals = crate::workspace::totals(&report, Some(&tasks));
            assert_eq!((totals.tasks, totals.unknown_tools, totals.suites), (11, 2, 4), "{totals:?}");
            assert!(matches!(client.org(&acme).inventory_tasks(&caps(&[]), Path::new("/work/acme"), &cancel), Err(Problem::Unsupported { .. })));
        }

        #[test]
        fn bottlenecks_and_experiments_keep_forjens_order_and_say_what_is_unknown() {
            let acme = Org::new("acme").unwrap();
            let ranked = Request::LabBottlenecks { since_days: 30, experiments: Some("/work/acme/experiments".into()) };
            let listed = Request::LabExperiments { dir: "/work/acme/experiments".into() };
            let recording = Recording::default().answer(&key("acme", ranked), 0, BOTTLENECKS).answer(&key("acme", listed), 126, EXPERIMENTS);
            let client = Client::new(recording);
            let caps = caps(&["bottleneck-report", "perf-experiment-list"]);
            let dir = Path::new("/work/acme/experiments");
            let cancel = CancelToken::new();

            let report = client.org(&acme).bottlenecks(&caps, 30, Some(dir), &cancel).unwrap();
            let ids: Vec<&str> = report.bottlenecks.iter().map(|b| b.id.as_str()).collect();
            assert_eq!(ids, ["slow:api:test", "flaky:web:e2e", "repeated:api:lint"], "FORJEN's order, not ranked again");
            assert_eq!(openable_runs(&report.bottlenecks[0]).len(), 10);
            assert_eq!(report.bottlenecks[0].tried[0].status, "running");
            assert!(report.unknowns.iter().any(|u| u.contains("not measured")));
            assert!(window_days(&report).is_some_and(|d| (d - 30.0).abs() < 0.01));

            let list = client.org(&acme).experiments(&caps, dir, &cancel).unwrap();
            assert_eq!(list.experiments.len(), 3, "exit 126 still carries the list");
            assert_eq!(list.problems.len(), 1, "and the file that is not an experiment, with why");
            let statuses: Vec<String> = list.experiments.iter().map(|e| experiment_status(e).1).collect();
            assert_eq!(statuses, ["running", "rejected", "proposed"], "a file without a record is proposed");
            assert!(list.experiments[1].result.insufficient());
            assert_eq!(list.experiments[1].after.as_ref().map(|a| a.runs), Some(4));
        }

        #[test]
        fn a_forjen_without_the_command_is_said_not_to_offer_it() {
            let acme = Org::new("acme").unwrap();
            let cancel = CancelToken::new();
            let older = Client::new(Recording::default());
            let problem = older.org(&acme).bottlenecks(&caps(&[]), 30, None, &cancel).unwrap_err();
            assert!(matches!(problem, Problem::Unsupported { .. }), "not asked at all: {problem:?}");
            assert_eq!(older.gateway.asked(&key("acme", Request::LabBottlenecks { since_days: 30, experiments: None })), 0);

            // A binary that lists the schema but not the command (a build between releases) refuses with clap.
            let refusal = "error: unrecognized subcommand 'bottlenecks'\n\nUsage: forjen lab <COMMAND>\n\nFor more information, try '--help'.";
            let between = Recording::default().refuse(&key("acme", Request::LabBottlenecks { since_days: 30, experiments: None }), 2, refusal);
            let problem = Client::new(between).org(&acme).bottlenecks(&caps(&["bottleneck-report"]), 30, None, &cancel).unwrap_err();
            assert!(matches!(problem, Problem::Unsupported { .. }), "{problem:?}");
            assert!(problem.message().contains("lab bottlenecks"), "{}", problem.message());
        }
    }
}

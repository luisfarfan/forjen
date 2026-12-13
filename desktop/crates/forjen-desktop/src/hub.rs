//! The application's state: what was read from FORJEN, how old it is, and what is being read now. One
//! entity, observed by every screen. Reads run on the background executor; only their results touch
//! the state, on the main thread. Each part of the state is owned by a collaborator in `state`; the hub
//! decides what is read when.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use forjen_desktop_core::audit::Audit;
use forjen_desktop_core::cadence::{self, Kind};
use forjen_desktop_core::gateway::{Capabilities, Gateway};
use forjen_desktop_core::model::snapshot::{DoctorReport, Reservations, Snapshot};
use forjen_desktop_core::ops::Plan;
use forjen_desktop_core::org::OrgState;
use forjen_desktop_core::projects::{self, Project};
use forjen_desktop_core::request::{Machine, Request};
use forjen_desktop_core::settings::{Settings, data_dir};
use forjen_desktop_core::source::Source;
use gpui_kit::{AsyncApp, Context, Subscription, Task, WeakEntity};

use crate::actions::Module;
pub use crate::state::focus::Focus;
pub use crate::state::histories::Histories;
pub use crate::state::lab::{Lab, LabDoc};
pub use crate::state::operations::{ActivityState, Operations};
use crate::state::reader::Reader;
pub use crate::state::repos::{Repo, Repos};

/// Projects discovered, with the history revisions and the number added by hand they were found from.
type ProjectsMemo = (Vec<u64>, usize, Vec<Project>);

pub struct Hub {
    pub settings: Settings,
    pub settings_problem: Option<String>,
    pub dir: PathBuf,
    pub reader: Reader,
    pub ops: Operations,
    pub caps: Source<Capabilities>,
    pub snapshots: BTreeMap<Machine, Source<Snapshot>>,
    pub histories: Histories,
    pub focus: Option<Focus>,
    pub repos: Repos,
    pub lab: Lab,
    /// What is being developed now, followed while its screen is open.
    pub live: crate::state::live::Live,
    /// The organization chosen and what was read for it, apart from every other organization's.
    pub org: OrgState,
    /// Whether HEAD's tree of each repository in view is certified (Assurance → Certification).
    pub certification: crate::state::certify::Certification,
    pub doctor: Source<DoctorReport>,
    /// What this machine's engine holds for another engine on it to count.
    pub reservations: Source<Reservations>,
    pub module: Module,
    /// The screen last shown in each area: an area opens where it was left.
    pub last_in_area: HashMap<crate::actions::Area, Module>,
    pub window_active: bool,
    pub selected_machine: Machine,
    pub selected_project: Option<PathBuf>,
    /// Why the repository in view was opened when nobody chose it (the most recent activity): said on the
    /// screen, and cleared when the person chooses one.
    pub project_reason: Option<String>,
    /// The person asked for the list of repositories: none is opened for them meanwhile.
    pub choosing_project: bool,
    /// Runs shows every organization's runs, not only the chosen one's repositories.
    pub runs_every_org: bool,
    /// What the last search for a repository to open for the person looked at (histories' revisions,
    /// projects added, organization): an unchanged search that found none is not repeated on every
    /// notification, since without an organization it asks the disk which working trees still exist.
    default_project_seen: Option<(Vec<u64>, usize, Option<String>)>,
    /// How the Performance Lab ranks its groups, and which grouping it shows.
    pub perf_rank: forjen_desktop_core::perf::Rank,
    pub perf_by: Option<String>,
    last_asked: HashMap<Machine, Instant>,
    poll: Option<Task<()>>,
    /// Bumped on every change, for views that rebuild rows only when needed.
    pub revision: u64,
    /// The local history was read before FORJEN said it offers cursors: read it again once.
    pending_reload: bool,
    /// A change touched the lab's documents: the screen in view reads them again.
    stale_lab: bool,
    /// The screen in view was opened while FORJEN's capabilities were still unknown: it reads what it shows
    /// once they arrive.
    pub(crate) stale_org: bool,
    /// Projects discovered, kept until a history or the list added by hand changes.
    projects_memo: std::cell::RefCell<Option<ProjectsMemo>>,
    _quit: Subscription,
}

impl Hub {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::open(data_dir(), None, cx)
    }

    /// A hub over `dir`, reaching FORJEN through `gateway` when one is given, else the binary.
    pub fn open(dir: PathBuf, gateway: Option<Arc<dyn Gateway>>, cx: &mut Context<Self>) -> Self {
        let (settings, settings_problem) = match Settings::load(&dir) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(e)),
        };
        let mut hub = Hub {
            ops: Operations::new(Audit::new(&dir)),
            reader: Reader::new(gateway),
            dir,
            settings,
            settings_problem,
            caps: Source::default(),
            snapshots: BTreeMap::new(),
            histories: Histories::default(),
            focus: None,
            repos: Repos::default(),
            lab: Lab::default(),
            live: Default::default(),
            org: OrgState::default(),
            certification: Default::default(),
            doctor: Source::default(),
            reservations: Source::default(),
            module: Module::Overview,
            last_in_area: HashMap::new(),
            window_active: true,
            selected_machine: Machine::Local,
            selected_project: None,
            project_reason: None,
            choosing_project: false,
            runs_every_org: false,
            default_project_seen: None,
            perf_rank: forjen_desktop_core::perf::Rank::QueueP95,
            perf_by: None,
            last_asked: HashMap::new(),
            poll: None,
            revision: 0,
            pending_reload: false,
            stale_lab: false,
            stale_org: false,
            projects_memo: Default::default(),
            // Every command started (a gate, a follow) is stopped when the app quits, and given a moment.
            _quit: cx.on_app_quit(|hub: &mut Hub, cx| {
                let wait = if hub.reader.shutdown() { Duration::from_millis(700) } else { Duration::ZERO };
                cx.background_executor().timer(wait)
            }),
        };
        let orgs = hub.settings.organizations.clone();
        hub.org.reconcile(&orgs);
        crate::state::lab::follow_manifest(&mut hub);
        hub.connect(cx);
        hub
    }

    /// Finds the binary, asks what it offers, and starts reading.
    pub fn connect(&mut self, cx: &mut Context<Self>) {
        self.reader.connect(self.settings.binary.as_deref());
        self.caps = Source::Loading;
        self.reader.fetch_latest(
            "caps",
            "caps".into(),
            cx,
            |c, k| c.capabilities(k),
            |hub, r| {
                hub.caps.settle(r, SystemTime::now());
                // What the screen in view could not ask before FORJEN said what it offers, it asks now.
                hub.stale_org = true;
                // Pages and log positions depend on what this FORJEN offers: the local history is read again
                // with them once known.
                let cursors = hub.caps.value().is_some_and(|c| c.cursors());
                if let Some(hist) = hub.histories.get(&Machine::Local)
                    && cursors
                    && !hist.cursors
                {
                    hub.pending_reload = true;
                }
            },
        );
        self.snapshots = self.machines().into_iter().map(|m| (m, Source::default())).collect();
        self.refresh_all(cx);
        self.schedule(cx);
    }

    /// This machine first, then the remotes the settings name.
    /// This machine, the remotes named in Settings, then the ones the local engine declares (FORJEN
    /// 0.4.1 `snapshot.remotes`), each once.
    pub fn machines(&self) -> Vec<Machine> {
        let declared = self.snapshots.get(&Machine::Local).and_then(|s| s.value()).map(|s| s.remotes.clone()).unwrap_or_default();
        let mut list: Vec<Machine> = std::iter::once(Machine::Local).chain(self.settings.machines()).collect();
        for name in declared {
            if let Some(m) = Machine::remote(&name).filter(|m| !list.contains(m)) {
                list.push(m);
            }
        }
        list
    }

    /// After every answer: read again the histories a snapshot showed a gap in.
    pub fn settled(&mut self, cx: &mut Context<Self>) {
        for machine in self.histories.take_gaps() {
            self.ensure_history(&machine, true, cx);
        }
        if std::mem::take(&mut self.pending_reload) {
            self.ensure_history(&Machine::Local, true, cx);
        }
        if std::mem::take(&mut self.lab.want_opportunities) && self.lab.opportunity_pack().is_some() {
            self.refresh_lab(LabDoc::Opportunities, cx);
        }
        crate::state::discover::ensure(self, cx);
        if std::mem::take(&mut self.stale_org) {
            self.refresh_visible(cx);
        }
        if self.certification.want && !self.org.docs.status.is_loading() {
            self.certification.want = false;
            crate::state::certify::refresh(self, false, cx);
        }
        if std::mem::take(&mut self.stale_lab) {
            self.refresh_visible(cx);
        }
        self.revision += 1;
        cx.notify();
    }

    /// Everything the current screen shows, now (⌘R).
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        for machine in self.machines() {
            self.refresh_snapshot(&machine, cx);
        }
        self.ensure_history(&Machine::Local, false, cx);
        match self.module {
            Module::Executions => self.ensure_history(&self.selected_machine.clone(), true, cx),
            Module::Agents | Module::Skills | Module::Performance | Module::Evolution | Module::Governance | Module::Flow => {
                for doc in docs_of(self.module) {
                    self.refresh_lab(doc, cx);
                }
            }
            Module::Settings => self.refresh_doctor(cx),
            Module::Live => crate::state::live::restart(self, cx),
            Module::Projects | Module::Quality => {
                if let Some(path) = self.selected_project.clone() {
                    self.repos.refresh(&path, &mut self.reader, cx);
                }
            }
            Module::Machines => self.refresh_reservations(cx),
            Module::Delivery | Module::Pipelines => refresh_repo_doc(self, true, cx),
            Module::Organization | Module::Bottlenecks | Module::Experiments => crate::state::org::refresh(self, true, cx),
            Module::Certification => crate::state::certify::refresh(self, true, cx),
            Module::Overview => crate::state::org::overview(self, true, cx),
        }
    }

    pub fn refresh_snapshot(&mut self, machine: &Machine, cx: &mut Context<Self>) {
        self.last_asked.insert(machine.clone(), Instant::now());
        self.snapshots.entry(machine.clone()).or_default().begin();
        let (m, m2) = (machine.clone(), machine.clone());
        self.reader.fetch_latest(
            &format!("snapshot:{}", machine.name()),
            format!("snapshot:{}", machine.name()),
            cx,
            move |c, k| c.snapshot(&m, k),
            move |hub, r| hub.snapshot_arrived(&m2, r),
        );
    }

    /// A snapshot is applied only if it is newer than the one shown (its own capture time): an answer that
    /// took longer than a later one never brings an older state back.
    pub(crate) fn snapshot_arrived(&mut self, machine: &Machine, result: Result<Snapshot, forjen_desktop_core::source::Problem>) {
        if let (Ok(new), Some(shown)) = (&result, self.snapshots.get(machine).and_then(|s| s.value()))
            && new.captured > 0.0
            && new.captured < shown.captured
        {
            return;
        }
        if let Ok(snapshot) = &result {
            self.histories.merge(machine, snapshot);
            self.ops.reconcile(machine, snapshot);
        }
        self.snapshots.entry(machine.clone()).or_default().settle(result, SystemTime::now());
    }

    /// Loads a machine's history once (or again when `force`); later snapshots keep it current.
    pub fn ensure_history(&mut self, machine: &Machine, force: bool, cx: &mut Context<Self>) {
        let cursors = *machine == Machine::Local && self.caps.value().is_some_and(|c| c.cursors());
        self.histories.ensure(machine, force, self.settings.history_limit, cursors, &mut self.reader, cx);
    }

    /// The host the snapshot of `machine` names: runs from another host are not acted on from there.
    pub fn home_of(&self, machine: &Machine) -> Option<String> {
        self.snapshots.get(machine).and_then(|s| s.value()).map(|s| s.host.id.clone()).filter(|id| !id.is_empty())
    }

    /// Carries out a plan the person confirmed. Everything that changes something or starts work on a
    /// machine comes here, through the record.
    pub fn execute(&mut self, plan: Plan, acknowledged: bool, cx: &mut Context<Self>) {
        match plan.request() {
            Request::Verify { repo } => self.repos.started(&repo, false),
            Request::Mutate { repo } => self.repos.started(&repo, true),
            _ => {}
        }
        self.ops.execute(plan, acknowledged, &mut self.reader, cx);
        cx.notify();
    }

    pub fn select_run(&mut self, machine: Machine, id: String, cx: &mut Context<Self>) {
        if self.focus.as_ref().is_some_and(|f| f.is(&machine, &id)) {
            return;
        }
        self.focus = None;
        // Log positions are offered by this FORJEN; a remote's follow is resumed by count if it refuses them.
        let offsets = machine == Machine::Local && self.caps.value().is_some_and(|c| c.log_offsets());
        let focus = Focus::new(machine, id, offsets);
        focus.load(&mut self.reader, cx);
        self.focus = Some(focus);
    }

    /// Reads one of the lab's documents again (governance also reads its repository).
    pub fn refresh_lab(&mut self, doc: LabDoc, cx: &mut Context<Self>) {
        let scope = crate::state::lab::Scope {
            caps: self.caps.value().cloned(),
            days: self.settings.lab_days,
            manifest: crate::state::lab::fleet_scope(self),
            pack: self.lab.opportunity_pack(),
            org: self.org.org(),
        };
        self.lab.refresh(doc, scope, &mut self.reader, cx);
        if doc == LabDoc::Fleet
            && let Some(repo) = crate::state::lab::policy_repo(self)
        {
            self.repos.refresh(&repo, &mut self.reader, cx);
        }
    }

    pub fn refresh_doctor(&mut self, cx: &mut Context<Self>) {
        let repo = self.selected_project.clone().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"));
        let Some(caps) = self.caps.value().cloned() else { return };
        self.doctor.begin();
        let key = format!("doctor:{}", repo.display());
        self.reader.fetch_latest("doctor", key, cx, move |c, k| c.doctor(&caps, &repo, k), |hub, r| hub.doctor.settle(r, SystemTime::now()));
    }

    /// Opens a pack: its versions are read, and what the sessions say is worth changing in it.
    pub fn select_pack(&mut self, pack: String, cx: &mut Context<Self>) {
        let caps = self.caps.value().cloned();
        let org = self.org.org();
        self.lab.refresh_pack_history(&pack, caps, org, &mut self.reader, cx);
        let changed = self.lab.selected_pack.as_deref() != Some(pack.as_str());
        self.lab.selected_pack = Some(pack);
        if changed || self.lab.opportunities.value().is_none() {
            self.refresh_lab(LabDoc::Opportunities, cx);
        }
        cx.notify();
    }

    /// What this machine's engine holds for another engine on it.
    pub fn refresh_reservations(&mut self, cx: &mut Context<Self>) {
        let Some(caps) = self.caps.value().cloned() else { return };
        self.reservations.begin();
        self.reader.fetch_latest(
            "reservations",
            "reservations".into(),
            cx,
            move |c, k| c.reservations(&caps, k),
            |hub, r| hub.reservations.settle(r, SystemTime::now()),
        );
    }

    pub fn projects(&self) -> Vec<Project> {
        let key = self.histories.revisions();
        let added = self.settings.projects.len();
        if let Some((k, a, list)) = self.projects_memo.borrow().as_ref()
            && *k == key
            && *a == added
        {
            return list.clone();
        }
        let histories: Vec<(&str, &[_])> = self.histories.iter().map(|(m, h)| (m.name(), h.history.runs())).collect();
        let list = projects::discover(&histories, &self.settings.projects);
        *self.projects_memo.borrow_mut() = Some((key, added, list.clone()));
        list
    }

    /// After a change, read again what it touched: the machine's queue, the repository's files, the
    /// packs or the proposals. A gate or mutation run changes no file: what was read stays.
    pub fn after_change(&mut self, machine: Option<Machine>, request: &Request) {
        if let Some(machine) = machine {
            self.last_asked.remove(&machine);
        }
        match request {
            Request::Init { .. } | Request::Rollback { .. } | Request::FleetApply { .. } => self.repos.clear(),
            Request::PackRollback { .. } => {
                self.lab.packs = Source::Idle;
                self.lab.pack_history.clear();
            }
            Request::LabPropose { .. } | Request::LabEvaluate(_) | Request::LabPublish { .. } => {
                self.lab.proposals = Source::Idle;
                self.lab.proposal.clear();
            }
            _ => {}
        }
        self.stale_lab = true;
    }

    pub fn save_settings(&mut self, cx: &mut Context<Self>) {
        self.settings.organizations_named |= !self.settings.organizations.is_empty();
        self.settings_problem = self.settings.save(&self.dir).err();
        let orgs = self.settings.organizations.clone();
        if self.org.reconcile(&orgs) {
            crate::state::certify::forget(self);
            self.lab.forget_org_reads();
            self.selected_project = None;
        }
        crate::state::lab::follow_manifest(self);
        self.connect(cx);
    }

    pub fn set_module(&mut self, module: Module, cx: &mut Context<Self>) {
        if self.module == module {
            return;
        }
        self.module = module;
        self.last_in_area.insert(module.area(), module);
        if let Some(view) = org_view(module) {
            self.org.view = view;
        }
        self.refresh_visible(cx);
        self.schedule(cx);
        // What the new screen shows live and is already due is read now, not at the next tick.
        self.tick(cx);
        cx.notify();
    }

    /// What a screen needs the first time it is shown.
    pub fn refresh_visible(&mut self, cx: &mut Context<Self>) {
        // Followed on its own screen, ended on any other: nothing is followed behind what is shown.
        crate::state::live::ensure(self, cx);
        match self.module {
            Module::Executions => return self.ensure_history(&self.selected_machine.clone(), false, cx),
            Module::Overview => {
                self.ensure_history(&Machine::Local, false, cx);
                crate::state::lab::ensure_report(self, cx);
                return crate::state::org::overview(self, false, cx);
            }
            Module::Projects | Module::Quality => return crate::state::org::refresh_repository_screen(self, self.module, cx),
            Module::Delivery | Module::Pipelines => {
                crate::state::org::refresh_repository_screen(self, self.module, cx);
                return refresh_repo_doc(self, false, cx);
            }
            Module::Settings if self.doctor.value().is_none() => return self.refresh_doctor(cx),
            Module::Organization | Module::Bottlenecks | Module::Experiments => {
                if self.module == Module::Organization {
                    crate::state::lab::ensure_harness_fleet(self, cx);
                }
                return crate::state::org::refresh(self, false, cx);
            }
            Module::Certification => return crate::state::certify::refresh(self, false, cx),
            Module::Machines if self.reservations.value().is_none() => return self.refresh_reservations(cx),
            Module::Agents | Module::Performance => self.ensure_history(&Machine::Local, false, cx),
            _ => {}
        }
        for doc in docs_of(self.module) {
            if doc == LabDoc::Fleet || !self.lab.has(doc) {
                self.refresh_lab(doc, cx);
            }
        }
    }

    pub fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active != active {
            self.window_active = active;
            self.schedule(cx);
        }
    }

    /// Which machines the current screen shows live.
    fn watched(&self) -> Vec<Machine> {
        match self.module {
            Module::Overview | Module::Machines => self.machines(),
            Module::Executions => vec![self.selected_machine.clone()],
            _ => vec![],
        }
    }

    /// One timer for everything that is shown live, at the pace of the fastest; nothing when nothing is.
    pub fn schedule(&mut self, cx: &mut Context<Self>) {
        let watched = self.watched();
        let tick = watched.iter().filter_map(|m| cadence::interval(self.settings.cadence, kind_of(m), true, self.window_active)).min();
        let Some(tick) = tick else {
            self.poll = None;
            return;
        };
        self.poll = Some(cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            loop {
                cx.background_executor().timer(tick).await;
                if this.update(cx, |hub, cx| hub.tick(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        for machine in self.watched() {
            let Some(every) = cadence::interval(self.settings.cadence, kind_of(&machine), true, self.window_active) else { continue };
            let due = self.last_asked.get(&machine).is_none_or(|at| at.elapsed() + Duration::from_millis(200) >= every);
            if due {
                self.refresh_snapshot(&machine, cx);
            }
        }
        if let Some(focus) = self.focus.as_ref().filter(|f| f.is_live()) {
            focus.load_meta(&mut self.reader, cx);
        }
    }
}

/// The repository the person chose: nothing was opened for them, and they are no longer choosing. A
/// function of the hub, like [`open_default_project`]: the two decide the same three fields.
pub fn choose_project(hub: &mut Hub, path: PathBuf) {
    hub.selected_project = Some(path);
    hub.project_reason = None;
    hub.choosing_project = false;
}

/// The screens read per repository open one when none is chosen: the repository of the organization in
/// view with the most recent activity in this machine's history, else its first. Never while the person
/// is choosing, never on another screen. Returns whether one was opened.
pub fn open_default_project(hub: &mut Hub, cx: &mut Context<Hub>) -> bool {
    if hub.selected_project.is_some()
        || hub.choosing_project
        || !matches!(hub.module, Module::Projects | Module::Quality | Module::Delivery | Module::Pipelines)
    {
        return false;
    }
    let seen = (hub.histories.revisions(), hub.settings.projects.len(), hub.org.name());
    if hub.default_project_seen.as_ref() == Some(&seen) {
        return false;
    }
    hub.default_project_seen = Some(seen);
    let Some(repos) = crate::state::org::in_view(hub) else { return false };
    // Matched by the paths the history records, never the disk (with an organization chosen, `in_view`
    // lists its repositories without asking the disk either).
    let paths: Vec<&std::path::Path> = repos.iter().map(|r| r.path.as_path()).collect();
    let best = forjen_desktop_core::projects::most_recent(&paths, &hub.projects()).map(|i| &repos[i]);
    let (path, reason) = match best {
        Some(r) => (r.path.clone(), format!("{}: the most recent activity on this machine", r.name)),
        None => match repos.first() {
            Some(r) => (r.path.clone(), format!("{}: the first listed (no run of any is recorded on this machine)", r.name)),
            None => return false,
        },
    };
    hub.selected_project = Some(path.clone());
    hub.project_reason = Some(reason);
    if hub.repos.get(&path).is_none() {
        hub.repos.refresh(&path, &mut hub.reader, cx);
    }
    refresh_repo_doc(hub, false, cx);
    cx.notify();
    true
}

/// What Delivery or Pipelines shows of the project open: read when it was never read, or `again`. A
/// function of the hub rather than a method: the repository's documents are owned by `Repos`.
pub fn refresh_repo_doc(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    let Some(path) = hub.selected_project.clone() else { return };
    let caps = hub.caps.value().cloned();
    let read = hub.repos.get(&path).map_or((false, false), |r| (r.velocity.value().is_some(), r.pipelines.value().is_some()));
    match hub.module {
        Module::Delivery if again || !read.0 => hub.repos.refresh_velocity(&path, caps, hub.settings.lab_days, &mut hub.reader, cx),
        Module::Pipelines if again || !read.1 => hub.repos.refresh_pipelines(&path, caps, &mut hub.reader, cx),
        _ => {}
    }
}

/// The lab's documents a screen shows.
pub fn docs_of(module: Module) -> Vec<LabDoc> {
    match module {
        Module::Agents => vec![LabDoc::Report],
        Module::Skills => vec![LabDoc::Report, LabDoc::Packs, LabDoc::Opportunities],
        Module::Performance => vec![LabDoc::Perf, LabDoc::Report],
        Module::Evolution => vec![LabDoc::Proposals, LabDoc::Opportunities],
        Module::Governance => vec![LabDoc::Fleet, LabDoc::Packs],
        Module::Flow => vec![LabDoc::Flow],
        _ => vec![],
    }
}

/// The organization's view a screen shows, for the screens of the organization.
pub fn org_view(module: Module) -> Option<forjen_desktop_core::org::OrgView> {
    use forjen_desktop_core::org::OrgView;
    match module {
        Module::Organization => Some(OrgView::Harness),
        Module::Bottlenecks => Some(OrgView::Bottlenecks),
        Module::Experiments => Some(OrgView::Experiments),
        _ => None,
    }
}

pub fn kind_of(machine: &Machine) -> Kind {
    if *machine == Machine::Local { Kind::LocalSnapshot } else { Kind::RemoteSnapshot }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.focus = None;
    }
}

//! The application's state: what was read from FORJEN, how old it is, and what is being read now. One
//! entity, observed by every screen. Reads run on the background executor; only their results touch
//! the state, on the main thread. Each part of the state is owned by a collaborator in `state`; the hub
//! decides what is read when.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use forjen_desktop_core::audit::Audit;
use forjen_desktop_core::cadence::{self, Kind};
use forjen_desktop_core::gateway::{Capabilities, Gateway};
use forjen_desktop_core::model::snapshot::{DoctorReport, Reservations, Snapshot};
use forjen_desktop_core::ops::Plan;
use forjen_desktop_core::projects::{self, Project};
use forjen_desktop_core::request::{Machine, Request};
use forjen_desktop_core::settings::{Settings, data_dir};
use forjen_desktop_core::source::Source;
use gpui_kit::{AsyncApp, Context, PathPromptOptions, Subscription, Task, WeakEntity};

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
    pub doctor: Source<DoctorReport>,
    /// What this machine's engine holds for another engine on it to count.
    pub reservations: Source<Reservations>,
    pub module: Module,
    pub window_active: bool,
    pub selected_machine: Machine,
    pub selected_project: Option<PathBuf>,
    /// The pack open in Skills and Governance.
    pub selected_pack: Option<String>,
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
            doctor: Source::default(),
            reservations: Source::default(),
            module: Module::Overview,
            window_active: true,
            selected_machine: Machine::Local,
            selected_project: None,
            selected_pack: None,
            perf_rank: forjen_desktop_core::perf::Rank::QueueP95,
            perf_by: None,
            last_asked: HashMap::new(),
            poll: None,
            revision: 0,
            pending_reload: false,
            stale_lab: false,
            projects_memo: Default::default(),
            // Every command started (a gate, a follow) is stopped when the app quits, and given a moment.
            _quit: cx.on_app_quit(|hub: &mut Hub, cx| {
                let wait = if hub.reader.shutdown() { Duration::from_millis(700) } else { Duration::ZERO };
                cx.background_executor().timer(wait)
            }),
        };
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
        if std::mem::take(&mut self.lab.want_opportunities) && self.opportunity_pack().is_some() {
            self.refresh_lab(LabDoc::Opportunities, cx);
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
            Module::Agents | Module::Skills | Module::Performance | Module::Evolution | Module::Governance => {
                for doc in docs_of(self.module) {
                    self.refresh_lab(doc, cx);
                }
            }
            Module::Settings => self.refresh_doctor(cx),
            Module::Projects | Module::Quality => {
                if let Some(path) = self.selected_project.clone() {
                    self.repos.refresh(&path, &mut self.reader, cx);
                }
            }
            Module::Machines => self.refresh_reservations(cx),
            Module::Overview => {}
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
        self.close_focus();
        // Log positions are offered by this FORJEN; a remote's follow is resumed by count if it refuses them.
        let offsets = machine == Machine::Local && self.caps.value().is_some_and(|c| c.log_offsets());
        let focus = Focus::new(machine, id, offsets);
        focus.load(&mut self.reader, cx);
        self.focus = Some(focus);
    }

    pub fn close_focus(&mut self) {
        if let Some(mut focus) = self.focus.take() {
            focus.stop();
        }
    }

    /// Reads one of the lab's documents again (governance also reads its repository).
    pub fn refresh_lab(&mut self, doc: LabDoc, cx: &mut Context<Self>) {
        let scope = crate::state::lab::Scope {
            caps: self.caps.value().cloned(),
            days: self.settings.lab_days,
            manifest: self.settings.fleet_manifest.clone(),
            pack: self.opportunity_pack(),
        };
        self.lab.refresh(doc, scope, &mut self.reader, cx);
        if doc == LabDoc::Fleet
            && let Some(repo) = self.settings.governance_repo.clone()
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
        self.lab.refresh_pack_history(&pack, caps, &mut self.reader, cx);
        let changed = self.selected_pack.as_deref() != Some(pack.as_str());
        self.selected_pack = Some(pack);
        if changed || self.lab.opportunities.value().is_none() {
            self.refresh_lab(LabDoc::Opportunities, cx);
        }
        cx.notify();
    }

    /// The pack opportunities are looked for in: the one open, else the first installed pack that has
    /// skills (the embedded `core` pack has none).
    pub fn opportunity_pack(&self) -> Option<String> {
        self.selected_pack.clone().or_else(|| self.lab.packs.value()?.packs.iter().find(|p| !p.skills.is_empty()).map(|p| p.name.clone()))
    }

    /// Asks the person for an experiment file (TOML, written down before the change) and compares it
    /// against the runs of the last 30 days. Reading it changes nothing.
    pub fn pick_experiment(&mut self, cx: &mut Context<Self>) {
        let picked =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Compare experiment".into()) });
        cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(file) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |hub, cx| hub.compare_experiment(&file, cx));
        })
        .detach();
    }

    pub fn compare_experiment(&mut self, file: &std::path::Path, cx: &mut Context<Self>) {
        let caps = self.caps.value().cloned();
        self.lab.compare(file, 30, caps, &mut self.reader, cx);
        cx.notify();
    }

    /// Reads one proposal again, with what an approval would bind to.
    pub fn open_proposal(&mut self, id: &str, cx: &mut Context<Self>) {
        let caps = self.caps.value().cloned();
        self.lab.refresh_proposal(id, caps, &mut self.reader, cx);
        cx.notify();
    }

    /// What applying the fleet manifest would change, without changing it.
    pub fn preview_fleet(&mut self, cx: &mut Context<Self>) {
        if let Some(manifest) = self.settings.fleet_manifest.clone() {
            self.lab.refresh_fleet_plan(&manifest, &mut self.reader, cx);
            cx.notify();
        }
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

    /// The name the history gives the repository at `path` (one of its working trees), else the folder's.
    pub fn project_name(&self, path: &Path) -> String {
        self.projects()
            .into_iter()
            .find(|p| p.worktrees.iter().any(|w| w == path))
            .map(|p| p.name)
            .unwrap_or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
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
        self.settings_problem = self.settings.save(&self.dir).err();
        self.connect(cx);
    }

    pub fn set_module(&mut self, module: Module, cx: &mut Context<Self>) {
        if self.module == module {
            return;
        }
        self.module = module;
        self.refresh_visible(cx);
        self.schedule(cx);
        // What the new screen shows live and is already due is read now, not at the next tick.
        self.tick(cx);
        cx.notify();
    }

    /// What a screen needs the first time it is shown.
    fn refresh_visible(&mut self, cx: &mut Context<Self>) {
        match self.module {
            Module::Executions => return self.ensure_history(&self.selected_machine.clone(), false, cx),
            Module::Overview | Module::Projects | Module::Quality => return self.ensure_history(&Machine::Local, false, cx),
            Module::Settings if self.doctor.value().is_none() => return self.refresh_doctor(cx),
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

/// The lab's documents a screen shows.
pub fn docs_of(module: Module) -> Vec<LabDoc> {
    match module {
        Module::Agents => vec![LabDoc::Report],
        Module::Skills => vec![LabDoc::Report, LabDoc::Packs, LabDoc::Opportunities],
        Module::Performance => vec![LabDoc::Perf, LabDoc::Report],
        Module::Evolution => vec![LabDoc::Proposals, LabDoc::Opportunities],
        Module::Governance => vec![LabDoc::Fleet, LabDoc::Packs],
        _ => vec![],
    }
}

pub fn kind_of(machine: &Machine) -> Kind {
    if *machine == Machine::Local { Kind::LocalSnapshot } else { Kind::RemoteSnapshot }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.close_focus();
    }
}

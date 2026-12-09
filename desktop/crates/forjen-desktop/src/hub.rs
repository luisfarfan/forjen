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
use forjen_desktop_core::model::snapshot::Snapshot;
use forjen_desktop_core::projects::{self, Project};
use forjen_desktop_core::request::Machine;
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
    pub doctor: Source<(bool, String)>,
    pub module: Module,
    pub window_active: bool,
    pub selected_machine: Machine,
    pub selected_project: Option<PathBuf>,
    last_asked: HashMap<Machine, Instant>,
    poll: Option<Task<()>>,
    /// Bumped on every change, for views that rebuild rows only when needed.
    pub revision: u64,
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
            module: Module::Overview,
            window_active: true,
            selected_machine: Machine::Local,
            selected_project: None,
            last_asked: HashMap::new(),
            poll: None,
            revision: 0,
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
        self.reader.fetch("caps".into(), cx, |c, k| c.capabilities(k), |hub, r| hub.caps.settle(r, SystemTime::now()));
        self.snapshots = self.machines().into_iter().map(|m| (m, Source::default())).collect();
        self.refresh_all(cx);
        self.schedule(cx);
    }

    /// This machine first, then the remotes the settings name.
    pub fn machines(&self) -> Vec<Machine> {
        std::iter::once(Machine::Local).chain(self.settings.machines()).collect()
    }

    /// After every answer: read again the histories a snapshot showed a gap in.
    pub fn settled(&mut self, cx: &mut Context<Self>) {
        for machine in self.histories.take_gaps() {
            self.ensure_history(&machine, true, cx);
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
            Module::Agents | Module::Skills => self.refresh_lab(LabDoc::Report, cx),
            Module::Performance => self.refresh_lab(LabDoc::Perf, cx),
            Module::Evolution => self.refresh_lab(LabDoc::Proposals, cx),
            Module::Governance => self.refresh_lab(LabDoc::Fleet, cx),
            Module::Settings => self.refresh_doctor(cx),
            Module::Projects | Module::Quality => {
                if let Some(path) = self.selected_project.clone() {
                    self.repos.refresh(&path, &mut self.reader, cx);
                }
            }
            Module::Overview | Module::Machines => {}
        }
    }

    pub fn refresh_snapshot(&mut self, machine: &Machine, cx: &mut Context<Self>) {
        self.last_asked.insert(machine.clone(), Instant::now());
        self.snapshots.entry(machine.clone()).or_default().begin();
        let (m, m2) = (machine.clone(), machine.clone());
        self.reader.fetch(
            format!("snapshot:{}", machine.name()),
            cx,
            move |c, k| c.snapshot(&m, k),
            move |hub, r| {
                if let Ok(snapshot) = &r {
                    hub.histories.merge(&m2, snapshot);
                }
                hub.snapshots.entry(m2).or_default().settle(r, SystemTime::now());
            },
        );
    }

    /// Loads a machine's history once (or again when `force`); later snapshots keep it current.
    pub fn ensure_history(&mut self, machine: &Machine, force: bool, cx: &mut Context<Self>) {
        self.histories.ensure(machine, force, self.settings.history_limit, &mut self.reader, cx);
    }

    pub fn select_run(&mut self, machine: Machine, id: String, cx: &mut Context<Self>) {
        if self.focus.as_ref().is_some_and(|f| f.is(&machine, &id)) {
            return;
        }
        self.close_focus();
        let focus = Focus::new(machine, id);
        focus.load(&mut self.reader, cx);
        self.focus = Some(focus);
    }

    pub fn close_focus(&mut self) {
        if let Some(focus) = self.focus.take() {
            focus.stop();
        }
    }

    /// Reads one of the lab's documents again (governance also reads its repository).
    pub fn refresh_lab(&mut self, doc: LabDoc, cx: &mut Context<Self>) {
        let caps = self.caps.value().cloned();
        let manifest = self.settings.fleet_manifest.clone();
        self.lab.refresh(doc, caps, self.settings.lab_days, manifest, &mut self.reader, cx);
        if doc == LabDoc::Fleet
            && let Some(repo) = self.settings.governance_repo.clone()
        {
            self.repos.refresh(&repo, &mut self.reader, cx);
        }
    }

    pub fn refresh_doctor(&mut self, cx: &mut Context<Self>) {
        let repo = self.selected_project.clone().or_else(|| std::env::current_dir().ok()).unwrap_or_else(|| PathBuf::from("/"));
        self.doctor.begin();
        self.reader.fetch("doctor".into(), cx, move |c, k| c.doctor(&repo, k), |hub, r| hub.doctor.settle(r, SystemTime::now()));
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

    /// After a change, read again what it touched.
    pub fn after_change(&mut self, machine: Option<Machine>) {
        if let Some(machine) = machine {
            self.last_asked.remove(&machine);
        }
        self.repos.clear();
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
        let doc = match self.module {
            Module::Executions => return self.ensure_history(&self.selected_machine.clone(), false, cx),
            Module::Overview | Module::Projects | Module::Quality => return self.ensure_history(&Machine::Local, false, cx),
            Module::Settings if self.doctor.value().is_none() => return self.refresh_doctor(cx),
            Module::Agents => {
                self.ensure_history(&Machine::Local, false, cx);
                LabDoc::Report
            }
            Module::Skills => LabDoc::Report,
            Module::Performance => LabDoc::Perf,
            Module::Evolution => LabDoc::Proposals,
            Module::Governance => return self.refresh_lab(LabDoc::Fleet, cx),
            Module::Machines | Module::Settings => return,
        };
        if !self.lab.has(doc) {
            self.refresh_lab(doc, cx);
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

pub fn kind_of(machine: &Machine) -> Kind {
    if *machine == Machine::Local { Kind::LocalSnapshot } else { Kind::RemoteSnapshot }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.close_focus();
    }
}

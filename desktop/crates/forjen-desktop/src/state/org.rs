//! How the organization chosen is read: each document on demand, with `FORJEN_ORG` set for that request
//! alone, and settled only if the organization is still the one chosen (its ticket) when it answers.

use forjen_desktop_core::i18n::tr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_contract::harness::HarnessState;
use forjen_desktop_core::certify;
use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Organization, Shared};
use forjen_desktop_core::org::{OrgDoc, OrgDocs, Ticket};
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::{AsyncApp, Context, PathPromptOptions, WeakEntity};

use crate::hub::Hub;

/// Where one document lives in `OrgDocs`.
type Slot<T> = fn(&mut OrgDocs) -> &mut Source<T>;

/// Reads `doc` for the organization chosen. Nothing is asked before FORJEN said what it offers, nor
/// without an organization (or the harness root, workspace or folder the document needs).
pub fn read(hub: &mut Hub, doc: OrgDoc, cx: &mut Context<Hub>) {
    let (Some(ticket), Some(caps)) = (hub.org.ticket(), hub.caps.value().cloned()) else { return };
    let days = hub.settings.lab_days;
    let experiments = hub.org.experiments_dir().map(Path::to_path_buf);
    match doc {
        OrgDoc::Status | OrgDoc::Plan => {
            let Some(root) = hub.org.harness_root().map(Path::to_path_buf) else { return };
            let input = Some(root.clone());
            if doc == OrgDoc::Status {
                fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.status, move |o, k| o.harness_status(&caps, &root, k));
            } else {
                fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.plan, move |o, k| o.harness_plan(&caps, &root, k));
            }
        }
        OrgDoc::Tools => {
            let Some(root) = hub.org.harness_root().map(Path::to_path_buf) else { return };
            let input = Some(root.clone());
            fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.tools, move |o, k| o.tools(&caps, &root, k));
        }
        OrgDoc::Discovery => {
            let Some(root) = hub.org.workspace.clone() else { return };
            let input = Some(root.clone());
            fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.discovery, move |o, k| o.discover(&caps, &root, k));
        }
        OrgDoc::Checkouts => {
            let Some(root) = hub.org.workspace.clone() else { return };
            let input = Some(root.clone());
            fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.checkouts, move |o, k| o.checkouts(&caps, &root, k));
        }
        OrgDoc::Inventory => {
            let Some(root) = hub.org.workspace.clone() else { return };
            let input = Some(root.clone());
            fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.inventory, move |o, k| o.inventory(&caps, &root, k));
        }
        OrgDoc::InventoryTasks => {
            let Some(root) = hub.org.workspace.clone() else { return };
            let input = Some(root.clone());
            fetch(hub, doc, ticket, (None, input), cx, |d| &mut d.inventory_tasks, move |o, k| o.inventory_tasks(&caps, &root, k));
        }
        OrgDoc::Bottlenecks => {
            let dir = experiments.clone();
            fetch(hub, doc, ticket, (Some(experiments), None), cx, |d| &mut d.bottlenecks, move |o, k| o.bottlenecks(&caps, days, dir.as_deref(), k));
        }
        OrgDoc::Experiments => {
            let Some(dir) = experiments.clone() else { return };
            fetch(hub, doc, ticket, (Some(experiments), None), cx, |d| &mut d.experiments, move |o, k| o.experiments(&caps, &dir, k));
        }
    }
}

/// What a read depends on besides the organization: its experiments folder (for what reads one), and the
/// path it reads (a harness root, a workspace). Both are part of the question, so a read of another
/// workspace is never taken for the one on its way.
type Inputs = (Option<Option<PathBuf>>, Option<PathBuf>);

/// Starts one read. Its answer is kept only if the organization (and, for what depends on them, its
/// experiments folder or the workspace chosen) is still the one it was asked for, and it is still the
/// newest read of its slot.
fn fetch<T, J>(hub: &mut Hub, doc: OrgDoc, ticket: Ticket, (folder, input): Inputs, cx: &mut Context<Hub>, slot: Slot<T>, job: J)
where
    T: Send + 'static,
    J: FnOnce(&Organization<'_, std::sync::Arc<dyn forjen_desktop_core::gateway::Gateway>>, &CancelToken) -> Result<T, Problem> + Send + 'static,
{
    slot(&mut hub.org.docs).begin();
    let slot_name = format!("org-{doc:?}");
    let key = format!("{slot_name}:{ticket:?}:{folder:?}:{input:?}");
    let org = ticket.org.clone();
    hub.reader.fetch_latest(
        &slot_name,
        key,
        cx,
        move |c: &Shared, k| job(&c.org(&org), k),
        move |hub, r| {
            let same_folder = folder.as_ref().is_none_or(|f| f.as_deref() == hub.org.experiments_dir());
            let of_workspace = matches!(doc, OrgDoc::Discovery | OrgDoc::Checkouts | OrgDoc::Inventory | OrgDoc::InventoryTasks);
            let same_workspace = !of_workspace || hub.org.workspace == input;
            if hub.org.accepts(&ticket) && same_folder && same_workspace {
                slot(&mut hub.org.docs).settle(r, SystemTime::now());
            }
        },
    );
}

/// What `view` shows: read the first time it opens, or everything it shows again (`again`, ⌘R).
pub fn refresh(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    for doc in hub.org.to_read(hub.org.view, again) {
        read(hub, doc, cx);
    }
}

/// What the Overview answers from, for the organization chosen: its harness status and its bottlenecks
/// (each read once, or again with `again`), then the certification of its repositories.
pub fn overview(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    for doc in [OrgDoc::Status, OrgDoc::Bottlenecks] {
        let possible = match doc {
            OrgDoc::Status => hub.org.harness_root().is_some(),
            _ => hub.org.selected.is_some(),
        };
        if possible && (again || hub.org.docs.idle(doc)) {
            read(hub, doc, cx);
        }
    }
    crate::state::certify::refresh(hub, again, cx);
}

/// Chooses the organization named `name`: what was read for the one before is forgotten, and the view
/// open reads what it shows for this one.
pub fn choose(hub: &mut Hub, name: &str, cx: &mut Context<Hub>) {
    let entry = hub.settings.organizations.iter().find(|o| o.name == name).cloned();
    if hub.org.select(entry) {
        changed(hub, cx);
    }
    cx.notify();
}

/// Chooses this machine, no organization: every screen shows this machine's projects.
pub fn choose_machine(hub: &mut Hub, cx: &mut Context<Hub>) {
    if hub.org.choose_machine() {
        changed(hub, cx);
    }
    cx.notify();
}

/// After the organization in view changed: what was read for the one before (its certification, a fleet
/// from its harness, the repository open) is forgotten, and the screen open reads what it shows now.
pub fn changed(hub: &mut Hub, cx: &mut Context<Hub>) {
    crate::state::certify::forget(hub);
    crate::state::lab::follow_manifest(hub);
    hub.lab.forget_org_reads();
    hub.selected_project = None;
    hub.refresh_visible(cx);
}

/// One repository in view: its name, its folder on this machine, and, for an organization's, where its
/// harness says it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct InView {
    pub name: String,
    pub path: PathBuf,
    pub state: Option<HarnessState>,
}

/// The repositories in view: the chosen organization's harness repositories this machine has, or, with
/// this machine chosen, its projects. `None` while the organization's harness status is not read (or
/// could not be: `hub.org.docs.status` says why).
pub fn in_view(hub: &Hub) -> Option<Vec<InView>> {
    let Some(entry) = &hub.org.selected else {
        let projects = hub.projects().into_iter().filter_map(|p| Some(InView { path: p.root()?.clone(), name: p.name, state: None }));
        return Some(projects.collect());
    };
    let Some(root) = &entry.harness else { return Some(Vec::new()) };
    let status = hub.org.docs.status.value()?;
    let repos = status
        .repos
        .iter()
        // A repository this machine does not have has no folder here: its absence is said in Harness.
        .filter(|r| r.state != HarnessState::Absent)
        .map(|r| {
            let path = certify::under(root, r.new_path.as_deref().unwrap_or(&r.path));
            // The folder's name reads; the identity (`git:…`) is the harness's to show.
            let name = path.file_name().map_or_else(|| r.path.clone(), |n| n.to_string_lossy().into_owned());
            InView { name, path, state: Some(r.state) }
        });
    Some(repos.collect())
}

/// What a screen of one repository at a time needs: the repositories in view and the run history; Code
/// quality also says whether HEAD's tree is certified (the same read as Repositories).
pub fn refresh_repository_screen(hub: &mut Hub, module: crate::actions::Module, cx: &mut Context<Hub>) {
    ensure_status(hub, cx);
    if module == crate::actions::Module::Quality {
        crate::state::certify::refresh(hub, false, cx);
    }
    // Its code is read when a page that shows it opens, not when it is chosen in the list.
    let shows_code = matches!(module, crate::actions::Module::Quality | crate::actions::Module::Setup);
    if let Some(path) = hub.selected_project.clone().filter(|_| shows_code)
        && hub.repos.get(&path).is_none_or(|r| matches!(r.check, Source::Idle))
    {
        hub.repos.refresh(&path, &mut hub.reader, cx);
    }
    hub.ensure_history(&forjen_desktop_core::request::Machine::Local, false, cx);
}

/// What Repositories lists: where each stands, whether its code is proven, the packs it receives and its
/// runs. Read once, or again with `again`.
pub fn repositories(hub: &mut Hub, again: bool, cx: &mut Context<Hub>) {
    if again && hub.org.harness_root().is_some() {
        read(hub, OrgDoc::Status, cx);
    }
    crate::state::certify::refresh(hub, again, cx);
    crate::state::lab::ensure_harness_fleet(hub, cx);
    hub.ensure_history(&forjen_desktop_core::request::Machine::Local, false, cx);
}

/// Reads the organization's harness status when a screen lists its repositories and it is not read.
pub fn ensure_status(hub: &mut Hub, cx: &mut Context<Hub>) {
    if hub.org.harness_root().is_some() && hub.org.docs.idle(OrgDoc::Status) {
        read(hub, OrgDoc::Status, cx);
    }
}

/// Asks the person for a folder; `then` gets it on the hub.
pub fn pick_folder(prompt: &'static str, cx: &mut Context<Hub>, then: impl FnOnce(&mut Hub, PathBuf, &mut Context<Hub>) + 'static) {
    let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(prompt.into()) });
    cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
        let Ok(Ok(Some(paths))) = picked.await else { return };
        let Some(dir) = paths.into_iter().next() else { return };
        let _ = this.update(cx, |hub, cx| then(hub, dir, cx));
    })
    .detach();
}

/// Reads `docs` (`harness discover`, `checkouts` or `inventory` of ROOT) of a workspace the person
/// chooses: reads it, runs nothing. Another workspace than the one before forgets what was read of that one.
pub fn pick_workspace(docs: &'static [OrgDoc], cx: &mut Context<Hub>) {
    pick_folder(tr("Read this workspace"), cx, move |hub, dir, cx| {
        hub.org.choose_workspace(dir);
        read_all(hub, docs, cx);
    });
}

/// The workspace to read: the one chosen, else the folder the harness sits in when its status places
/// every repository there.
pub fn workspace_or_default(hub: &Hub) -> Option<PathBuf> {
    hub.org.workspace.clone().or_else(|| {
        let root = hub.org.harness_root()?;
        forjen_desktop_core::org::sibling_workspace(root, hub.org.docs.status.value()?)
    })
}

/// Reads `docs` of the workspace in view, asking for a folder only when there is none.
pub fn read_workspace(hub: &mut Hub, docs: &'static [OrgDoc], cx: &mut Context<Hub>) {
    match workspace_or_default(hub) {
        Some(dir) => {
            hub.org.choose_workspace(dir);
            read_all(hub, docs, cx);
        }
        None => pick_workspace(docs, cx),
    }
}

/// Reads `docs` of the workspace chosen.
pub fn read_all(hub: &mut Hub, docs: &[OrgDoc], cx: &mut Context<Hub>) {
    for doc in docs {
        read(hub, *doc, cx);
    }
    cx.notify();
}

/// Chooses the folder of the organization's experiments, kept in the desktop's settings.
pub fn pick_experiments(cx: &mut Context<Hub>) {
    pick_folder(tr("Read the experiments of this folder"), cx, set_experiments);
}

/// The organization chosen keeps `dir` as its experiments folder; what depends on it is read again.
pub fn set_experiments(hub: &mut Hub, dir: PathBuf, cx: &mut Context<Hub>) {
    let Some(name) = hub.org.selected.as_ref().map(|o| o.name.clone()) else { return };
    if let Some(entry) = hub.settings.organizations.iter_mut().find(|o| o.name == name) {
        entry.experiments = Some(dir);
    }
    hub.settings_problem = hub.settings.save(&hub.dir).err();
    let list = hub.settings.organizations.clone();
    if hub.org.reconcile(&list) {
        crate::state::certify::forget(hub);
    }
    refresh(hub, false, cx);
    cx.notify();
}

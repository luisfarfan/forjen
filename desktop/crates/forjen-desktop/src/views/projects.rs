//! Projects: the repositories the history names and the ones added by hand; what FORJEN reads in each
//! (stack, commands, debt, harness), and adopting FORJEN step by step, starting in shadow mode.

use std::path::{Path, PathBuf};

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::CheckReport;
use forjen_desktop_core::onboarding::{self, Stage};
use forjen_desktop_core::ops::{plan_adoption, plan_rollback};
use forjen_desktop_core::projects::Project;
use forjen_desktop_core::request::AdoptionMode;
use forjen_desktop_core::source::Source;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{Button, ControlSize, IconButton, IconName};

use crate::hub::{Hub, Repo};
use crate::ui::{self, Tone};

pub struct ProjectsView {
    hub: Entity<Hub>,
    add: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl ProjectsView {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let add = cx.new(|cx| InputState::new(window, cx).placeholder("/absolute/path/to/a/repository"));
        let subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.subscribe_in(&add, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let text = state.read(cx).value().trim().to_owned();
                    this.add_project(&text, cx);
                    state.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }),
        ];
        ProjectsView { hub, add, _subscriptions: subscriptions }
    }

    fn add_project(&mut self, text: &str, cx: &mut Context<Self>) {
        let path = PathBuf::from(text);
        if !path.is_absolute() || !path.is_dir() {
            return;
        }
        self.hub.update(cx, |hub, cx| {
            if !hub.settings.projects.contains(&path) {
                hub.settings.projects.push(path.clone());
                hub.settings_problem = hub.settings.save(&hub.dir).err();
            }
            crate::hub::choose_project(hub, path.clone());
            hub.repos.refresh(&path, &mut hub.reader, cx);
        });
    }

    /// Asks for a folder: an existing repository to read, or an empty one to start a project in.
    fn pick(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Add project".into()) });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            if let Some(dir) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| this.add_project(&dir.display().to_string(), cx));
            }
        })
        .detach();
    }

    fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            crate::hub::choose_project(hub, path.clone());
            if hub.repos.get(&path).is_none() {
                hub.repos.refresh(&path, &mut hub.reader, cx);
            }
            cx.notify();
        });
    }

    fn list(&self, projects: &[Project], selected: Option<&PathBuf>, hub_org: Option<String>, empty: String, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .id("project-list")
            .w(px(300.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .gap_1()
            // A project added by hand is this machine's: added with this machine chosen.
            .when(hub_org.is_none(), |this| {
                this.child(
                    h_flex().pb_2().gap_1().child(div().flex_1().child(Input::new(&self.add).small())).child(ui::tip(
                        "project-pick",
                        "Choose a folder",
                        IconButton::new("project-pick", IconName::FolderOpen, "Choose a folder to add as a project")
                            .size(ControlSize::Small)
                            .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
                    )),
                )
            })
            .when(projects.is_empty(), |this| this.child(ui::muted(empty, cx)))
            .children(projects.iter().map(|p| {
                let root = p.root().cloned();
                let active = root.as_ref().is_some_and(|r| Some(r) == selected);
                let target = root.clone();
                v_flex()
                    .id(SharedString::from(format!("project-{}", p.name)))
                    .p_2()
                    .gap_0p5()
                    .rounded(ui::radius(cx))
                    .when(active, |this| this.bg(ui::selected_fill(cx)))
                    .hover(|s| s.bg(ui::hover_fill(cx)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(path) = target.clone() {
                            this.select(path, cx);
                        }
                    }))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(ui::strong_child(cx).child(p.name.clone()))
                            .when(p.failed > 0, |this| this.child(ui::pill(format!("{} failed", p.failed), Tone::Bad, cx))),
                    )
                    .child(ui::caption(
                        match p.last_activity {
                            Some(t) => format!("{} runs · {} · {}", p.runs, p.machines.join(", "), fmt::ago(t, now())),
                            None if p.added_by_hand => "added by hand".to_owned(),
                            None => "no run in the runs read (Runs › Load older reads further back)".to_owned(),
                        },
                        cx,
                    ))
                    .when(root.is_none(), |this| this.child(ui::caption("No working tree on this machine", cx)))
            }))
    }
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl Render for ProjectsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        // The organization's repositories, or this machine's projects with this machine chosen.
        let projects = match (&hub.org.selected, crate::state::org::in_view(hub)) {
            (None, _) => hub.projects(),
            (Some(_), Some(repos)) => {
                let repos: Vec<_> = repos.into_iter().map(|r| (r.name, r.path)).collect();
                forjen_desktop_core::projects::of_repositories(&hub.projects(), &repos)
            }
            (Some(_), None) => Vec::new(),
        };
        let selected = hub.selected_project.clone();
        // Why an organization's list is empty: its status unread, refused, or no repository here.
        let empty = match (&hub.org.selected, &hub.org.docs.status) {
            (None, _) => "No project yet: none in the history read, none added.".to_owned(),
            (Some(e), _) if e.harness.is_none() => "The organization names no harness: its repositories are not known.".to_owned(),
            (Some(_), Source::Failed(problem)) => format!("The harness status could not be read: {}", problem.message()),
            (Some(_), Source::Idle | Source::Loading) => "Reading the harness status…".to_owned(),
            (Some(_), _) => "No repository of the organization's harness is on this machine.".to_owned(),
        };
        let list = self.list(&projects, selected.as_ref(), hub.org.name(), empty, cx);
        let detail = match &selected {
            Some(path) => project(&hub_entity, hub, path, cx).into_any_element(),
            None => ui::empty(
                IconName::Folder,
                "Choose a repository",
                "Its stack, the commands FORJEN found, its debt and how far FORJEN is adopted there.",
                cx,
            )
            .into_any_element(),
        };
        ui::screen(cx)
            .size_full()
            .child(ui::header(
                "Repositories",
                match hub.org.name() {
                    Some(org) => format!("{org}'s repositories on this machine. Choose one to see its stack, its commands, its debt and how far FORJEN is adopted. Nothing of it is run."),
                    None => "This machine's projects, found in its run history or added by path. Choose one to see its stack, its commands and its debt. Nothing of it is run.".to_owned(),
                },
                cx,
            ))
            .child(
                h_flex()
                    .gap_6()
                    .items_start()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    // The detail scrolls on its own, beside the list: all of it is reachable.
                    .child(div().id("project-detail").flex_1().min_w_0().h_full().overflow_y_scroll().pb_8().child(detail)),
            )
    }
}

fn project(entity: &Entity<Hub>, hub: &Hub, path: &Path, cx: &App) -> impl IntoElement {
    let empty = Repo::default();
    let repo = hub.repos.get(path).unwrap_or(&empty);
    let (h1, p1) = (entity.clone(), path.to_path_buf());
    v_flex()
        .gap_4()
        .child(
            h_flex()
                .justify_between()
                .child(
                    v_flex()
                        .child(ui::title_child(cx).child(forjen_desktop_core::projects::project_name(&hub.projects(), path)))
                        .child(ui::mono_muted(path.display().to_string(), cx)),
                )
                .child(
                    Button::new("read-project", "Read again")
                        .small()
                        .outline()
                        .icon(IconName::RefreshCw)
                        .on_click(move |_, _, cx| h1.update(cx, |hub, cx| hub.repos.refresh(&p1, &mut hub.reader, cx))),
                ),
        )
        .child(ui::source(&repo.check, cx, |c| overview(c, cx).into_any_element()))
        .child(adoption(entity, repo, path, cx))
        .when_some(repo.check.value(), |this, c| this.child(improvement(c, path, cx)))
}

fn overview(c: &CheckReport, cx: &App) -> impl IntoElement {
    let lines: u32 = c.code_lines.values().sum();
    let debt: u32 = c.debt.iter().map(|d| d.count).sum();
    v_flex()
        .gap_3()
        .when(lines == 0, |this| {
            this.child(ui::pending(
                "An empty project",
                "No code yet. Start it so that mistakes are caught by commands from the first change: formatter, linter, types, a first test (`forjen guide start`), then adopt FORJEN below.",
                cx,
            ))
        })
        .child(
            h_flex()
                .gap_3()
                .flex_wrap()
                .child(ui::stat(
                    "Stack",
                    c.stacks.iter().map(|s| s.name.clone()).collect::<Vec<_>>().join(", ").chars().take(40).collect::<String>(),
                    if c.git { "git repository" } else { "not a git repository" },
                    Tone::Muted,
                    cx,
                ))
                .child(ui::stat("Code lines", fmt::count(u64::from(lines)), format!("{} languages", c.code_lines.len()), Tone::Muted, cx))
                .child(ui::stat(
                    "Over the limits now",
                    debt.to_string(),
                    format!("{} hotspots", c.hotspots.len()),
                    if debt > 0 { Tone::Warn } else { Tone::Good },
                    cx,
                ))
                .child(ui::stat(
                    "Import cycles",
                    c.cycle_count.to_string(),
                    format!("{} repeated groups", c.duplication_groups),
                    if c.cycle_count > 0 { Tone::Warn } else { Tone::Muted },
                    cx,
                )),
        )
        .child(
            ui::card("projects-1", cx)
                .child(ui::card_title("Commands FORJEN found (none was run)", cx))
                .children(c.proposals.iter().map(|p| ui::kv(format!("{} ({:?})", p.id, p.kind).to_lowercase(), p.run.clone(), cx)))
                .when(!c.absent.is_empty(), |this| this.child(ui::kv("Missing kinds of verification", c.absent.join(", "), cx))),
        )
        .children(ui::unknowns(&c.limitations, cx))
}

fn adoption(entity: &Entity<Hub>, repo: &Repo, path: &Path, cx: &App) -> impl IntoElement {
    let installed = repo.check.value().map(|c| c.harness.installed);
    let stage = Stage::of(repo.check.value(), repo.approval.value().map(|a| a.approved));
    let show = |id: &'static str, label: &'static str, mode: AdoptionMode| {
        let (hub, path) = (entity.clone(), path.to_path_buf());
        Button::new(id, label)
            .small()
            .outline()
            .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.repos.refresh_plan(&path, mode, &mut hub.reader, cx)))
    };
    let (h_back, p_back) = (entity.clone(), path.to_path_buf());
    let plan_text = repo.plan.value().cloned();
    // A repository an organization's harness manages is adopted through it, whatever its own files say.
    let managed = crate::state::org::in_view(entity.read(cx))
        .and_then(|list| list.into_iter().find(|r| r.path == path).and_then(|r| r.state))
        .zip(entity.read(cx).org.name());
    ui::card("projects-2", cx)
        .child(ui::card_title("Adoption", cx))
        .when_some(managed, |this, (state, org)| {
            let (_, word) = forjen_desktop_core::org::harness_state(state);
            // A sentence, not a key-value row: a row truncates it.
            this.child(ui::kv("Managed by", format!("{org}'s harness ({word})"), cx))
                .child(ui::caption("`forjen harness update` in the harness keeps it in step. The steps below adopt a repository on its own.", cx))
        })
        .child(stepper(stage, cx))
        .when_some(repo.check.value().map(|c| c.harness.clone()), |this, h| {
            this.child(ui::kv("Agents", if h.agents.is_empty() { fmt::UNKNOWN.to_owned() } else { h.agents.join(", ") }, cx))
                .children(h.warnings.iter().map(|w| ui::pill(w.clone(), Tone::Warn, cx)))
        })
        .child(
            h_flex()
                .gap_2()
                .child(show("plan-local", "What shadow mode would write", AdoptionMode::Local))
                .child(show("plan-versioned", "What versioned mode would write", AdoptionMode::Versioned))
                .when(installed == Some(true), |this| {
                    this.child(
                        Button::new("rollback", "Roll back FORJEN's last change")
                            .small()
                            .outline()
                            .icon(IconName::Undo2)
                            .on_click(move |_, window, cx| crate::confirm::ask(&h_back, plan_rollback(&p_back), window, cx)),
                    )
                }),
        )
        .when(!matches!(repo.plan, forjen_desktop_core::source::Source::Idle), |this| {
            this.child(ui::source(&repo.plan, cx, |(_, text)| ui::mono(text.clone(), cx).into_any_element()))
        })
        // The adoption offered is the one whose plan is shown: the confirmation previews exactly that.
        .when_some(plan_text, |this, (mode, text)| {
            let (hub, path) = (entity.clone(), path.to_path_buf());
            let label = match mode {
                AdoptionMode::Local => "Adopt in shadow mode (local)…",
                AdoptionMode::Versioned => "Adopt versioned…",
            };
            this.child(
                h_flex().child(
                    Button::new("adopt", label)
                        .small()
                        .primary()
                        .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan_adoption(&path, mode, &text), window, cx)),
                ),
            )
        })
        .child(ui::muted("Approving the repository's commands is a person's decision, at a terminal of their own:", cx))
        .child(ui::terminal_command(format!("cd {} && forjen trust", fmt::shell_word(&path.display().to_string())), cx))
}

/// The adoption's steps, the ones done ticked and the next one marked.
fn stepper(stage: Stage, cx: &App) -> impl IntoElement {
    h_flex().gap_3().items_start().children(Stage::STEPS.into_iter().enumerate().map(|(i, (after, title, what))| {
        // A step is done once the project is past the stage it starts from.
        let done = stage > after;
        let next = stage == after;
        let tone = if done {
            Tone::Good
        } else if next {
            Tone::Info
        } else {
            Tone::Muted
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_0p5()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(ui::pill(if done { "done".to_owned() } else { (i + 1).to_string() }, tone, cx))
                    .child(ui::strong_child(cx).child(title))
                    .when(next, |this| this.child(ui::pill("next", Tone::Info, cx))),
            )
            .child(ui::caption(what, cx))
    }))
}

/// What to improve first, from what FORJEN read; each with the guide or rule that explains it.
fn improvement(c: &CheckReport, path: &Path, cx: &App) -> impl IntoElement {
    let steps = onboarding::plan(c);
    let dir = fmt::shell_word(&path.display().to_string());
    ui::card("projects-3", cx)
        .gap_2()
        .child(ui::card_title("Improvement plan", cx))
        .when(steps.is_empty(), |this| {
            this.child(ui::muted("Nothing stands out: every kind of verification exists, nothing is over its limits.", cx))
        })
        .children(steps.into_iter().take(8).enumerate().map(|(i, s)| {
            v_flex()
                .gap_0p5()
                .child(h_flex().gap_2().child(ui::pill((i + 1).to_string(), Tone::Muted, cx)).child(ui::strong_child(cx).child(s.title)))
                .when(!s.why.is_empty(), |this| this.child(ui::muted(s.why, cx)))
                .when_some(s.command, |this, c| this.child(ui::mono_muted(format!("cd {dir} && {c}"), cx)))
        }))
        .child(ui::muted("Each step is a change of its own, judged by `forjen verify` like any other; no limit is raised to get there.", cx))
}

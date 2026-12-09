//! Projects: the repositories the history names and the ones added by hand; what FORJEN reads in each
//! (stack, commands, debt, harness), and adopting FORJEN step by step, starting in shadow mode.

use std::path::{Path, PathBuf};

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::CheckReport;
use forjen_desktop_core::ops::{plan_adoption, plan_rollback};
use forjen_desktop_core::projects::Project;
use forjen_desktop_core::request::AdoptionMode;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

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
            hub.selected_project = Some(path.clone());
            hub.repos.refresh(&path, &mut hub.reader, cx);
        });
    }

    fn select(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.selected_project = Some(path.clone());
            if hub.repos.get(&path).is_none() {
                hub.repos.refresh(&path, &mut hub.reader, cx);
            }
            cx.notify();
        });
    }

    fn list(&self, projects: &[Project], selected: Option<&PathBuf>, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .id("project-list")
            .w(px(300.))
            .flex_shrink_0()
            .h_full()
            .overflow_y_scroll()
            .gap_1()
            .child(div().pb_2().child(Input::new(&self.add).small()))
            .when(projects.is_empty(), |this| this.child(ui::muted("No project yet: none in the history read, none added.", cx)))
            .children(projects.iter().map(|p| {
                let root = p.root().cloned();
                let active = root.as_ref().is_some_and(|r| Some(r) == selected);
                let target = root.clone();
                v_flex()
                    .id(SharedString::from(format!("project-{}", p.name)))
                    .p_2()
                    .gap_0p5()
                    .rounded(cx.theme().radius)
                    .when(active, |this| this.bg(cx.theme().list_active))
                    .hover(|s| s.bg(cx.theme().list_hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(path) = target.clone() {
                            this.select(path, cx);
                        }
                    }))
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_sm().font_semibold().child(p.name.clone()))
                            .when(p.failed > 0, |this| this.child(ui::pill(format!("{} failed", p.failed), Tone::Bad, cx))),
                    )
                    .child(
                        ui::muted(
                            format!(
                                "{} runs · {} · {}",
                                p.runs,
                                p.machines.join(", "),
                                p.last_activity.map_or("added by hand".to_owned(), |t| fmt::ago(t, now()))
                            ),
                            cx,
                        )
                        .text_xs(),
                    )
                    .when(root.is_none(), |this| this.child(ui::muted("No working tree on this machine", cx).text_xs()))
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
        let projects = hub.projects();
        let selected = hub.selected_project.clone();
        let list = self.list(&projects, selected.as_ref(), cx);
        let detail = match &selected {
            Some(path) => project(&hub_entity, hub, path, cx).into_any_element(),
            None => ui::empty(
                IconName::Folder,
                "Choose a project",
                "Its stack, the commands FORJEN found, its debt and how far FORJEN is adopted there.",
                cx,
            )
            .into_any_element(),
        };
        v_flex()
            .size_full()
            .p_6()
            .gap_4()
            .child(ui::header("Projects", "Discovered from the history of runs, or added by path. Reading a project runs none of its commands.", cx))
            .child(h_flex().gap_6().items_start().flex_1().child(list).child(div().flex_1().min_w_0().child(detail)))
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
                        .child(div().text_lg().font_semibold().child(hub.project_name(path)))
                        .child(ui::mono(path.display().to_string(), cx).text_color(cx.theme().muted_foreground)),
                )
                .child(
                    Button::new("read-project")
                        .small()
                        .outline()
                        .icon(IconName::RefreshCw)
                        .label("Read again")
                        .on_click(move |_, _, cx| h1.update(cx, |hub, cx| hub.repos.refresh(&p1, &mut hub.reader, cx))),
                ),
        )
        .child(ui::source(&repo.check, cx, |c| overview(c, cx).into_any_element()))
        .child(adoption(entity, repo, path, cx))
}

fn overview(c: &CheckReport, cx: &App) -> impl IntoElement {
    let lines: u32 = c.code_lines.values().sum();
    let debt: u32 = c.debt.iter().map(|d| d.count).sum();
    v_flex()
        .gap_3()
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
            ui::card(cx)
                .child(ui::card_title("Commands FORJEN found (none was run)", cx))
                .children(c.proposals.iter().map(|p| ui::kv(format!("{} ({:?})", p.id, p.kind).to_lowercase(), p.run.clone(), cx)))
                .when(!c.absent.is_empty(), |this| this.child(ui::kv("Missing kinds of verification", c.absent.join(", "), cx))),
        )
        .children(ui::unknowns(&c.limitations, cx))
}

fn adoption(entity: &Entity<Hub>, repo: &Repo, path: &Path, cx: &App) -> impl IntoElement {
    let installed = repo.check.value().map(|c| c.harness.installed);
    let stage = match (installed, repo.approval.value()) {
        (None, _) => "Unknown until the project is read",
        (Some(false), _) => "Not adopted: FORJEN has written nothing here",
        (Some(true), Some(a)) if a.approved => "Adopted: profile and agents' files installed, commands approved",
        (Some(true), Some(_)) => "Adopted: commands not approved yet (a person runs forjen trust)",
        (Some(true), None) => "Adopted: whether its commands are approved is not known yet",
    };
    let show = |id: &'static str, label: &'static str, mode: AdoptionMode| {
        let (hub, path) = (entity.clone(), path.to_path_buf());
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.repos.refresh_plan(&path, mode, &mut hub.reader, cx)))
    };
    let (h_back, p_back) = (entity.clone(), path.to_path_buf());
    let plan_text = repo.plan.value().cloned();
    ui::card(cx)
        .child(ui::card_title("Adoption", cx))
        .child(ui::kv("Stage", stage, cx))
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
                        Button::new("rollback")
                            .small()
                            .outline()
                            .icon(IconName::Undo2)
                            .label("Roll back FORJEN's last change")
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
                    Button::new("adopt")
                        .small()
                        .primary()
                        .label(label)
                        .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan_adoption(&path, mode, &text), window, cx)),
                ),
            )
        })
        .child(ui::muted("Approving the repository's commands is a person's decision, at a terminal of their own:", cx))
        .child(ui::terminal_command(format!("cd {} && forjen trust", fmt::shell_word(&path.display().to_string())), cx))
}

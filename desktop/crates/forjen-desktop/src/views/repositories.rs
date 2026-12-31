//! Repositories: which of them need something and what, each with whether it follows the organization's
//! standard and whether its current code is proven. The one selected is told in the panel, with the
//! command that settles what it needs; its code, its CI and its setup are pages of it.

mod panel;

use forjen_desktop_core::i18n::{later, tr, trn};
use forjen_desktop_core::trf;
use std::path::PathBuf;
use std::time::SystemTime;

use forjen_desktop_core::i18n;
use forjen_desktop_core::projects::{self, Project};
use forjen_desktop_core::repositories::{self as list, Row};
use forjen_desktop_core::source::Source;
use forjen_desktop_core::{brief, fmt};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, ControlSize, Icon, IconButton, IconName, Text, TextRole, Tone as Ink};

use super::live::{PANEL, PANEL_FROM};
use crate::actions::{Module, Navigate};
use crate::hub::Hub;
use crate::state::certify::MOST;
use crate::ui::{self, Tone};

const NAME: Pixels = px(160.);
const STANDARD: Pixels = px(108.);
const CODE: Pixels = px(150.);
const ADD_HINT: &str = later("/absolute/path/to/a/repository");

/// The pages beside or inside Repositories, over the one in view; nothing on any other screen.
pub fn pages(hub: &Hub, cx: &App) -> Option<impl IntoElement + use<>> {
    let of_one = Module::OF_A_REPOSITORY.contains(&hub.module);
    let pages = if of_one { Module::OF_A_REPOSITORY } else { Module::OF_ALL_REPOSITORIES };
    if !pages.contains(&hub.module) {
        return None;
    }
    let spacing = cx.prism().tokens().spacing;
    let options = pages.map(|m| (m, m.title()));
    Some(
        h_flex()
            .w_full()
            .max_w(px(1180.))
            .mx_auto()
            .flex_shrink_0()
            .gap(px(spacing.md))
            .px(px(spacing.xxl))
            .pt(px(spacing.md))
            .when(of_one, |this| {
                this.child(
                    Button::new("repository-back", tr("Repositories"))
                        .small()
                        .ghost()
                        .icon(IconName::ChevronLeft)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Repositories)), cx)),
                )
            })
            .child(ui::choose("repository-pages", &options, hub.module, |m, window, cx| window.dispatch_action(Box::new(Navigate(m)), cx))),
    )
}

pub struct RepositoriesView {
    hub: Entity<Hub>,
    add: Entity<InputState>,
    /// The repositories that need nothing are listed too.
    all: bool,
    said_in: i18n::Lang,
    _subscriptions: Vec<Subscription>,
}

fn activity(p: Option<&Project>) -> Option<String> {
    let p = p.filter(|p| p.runs > 0)?;
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let failed = if p.failed > 0 { trf!(", {n} failed", n = p.failed) } else { String::new() };
    let last = p.last_activity.map_or_else(|| fmt::UNKNOWN.to_owned(), |t| fmt::ago(t, now));
    Some(trf!("{runs}{failed}, the last {last}", runs = trn(p.runs, "{n} run", "{n} runs"), failed = failed, last = last))
}

impl RepositoriesView {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let add = cx.new(|cx| InputState::new(window, cx).placeholder(tr(ADD_HINT)));
        let subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.subscribe_in(&add, window, |this, state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    let text = state.read(cx).value().trim().to_owned();
                    this.add_project(PathBuf::from(text), cx);
                    state.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }),
        ];
        RepositoriesView { hub, add, all: false, said_in: i18n::lang(), _subscriptions: subscriptions }
    }

    fn add_project(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if !path.is_absolute() || !path.is_dir() {
            return;
        }
        self.hub.update(cx, |hub, cx| {
            if !hub.settings.projects.contains(&path) {
                hub.settings.projects.push(path.clone());
                hub.settings_problem = hub.settings.save(&hub.dir).err();
            }
            crate::hub::choose_project(hub, path);
            crate::state::certify::refresh(hub, true, cx);
            cx.notify();
        });
    }

    /// Asks for a folder: an existing repository to read, or an empty one to start a project in.
    fn pick(&mut self, cx: &mut Context<Self>) {
        let picked =
            cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some(tr("Add project").into()) });
        cx.spawn(async move |this: WeakEntity<Self>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            if let Some(dir) = paths.into_iter().next() {
                let _ = this.update(cx, |this, cx| this.add_project(dir, cx));
            }
        })
        .detach();
    }

    /// The answer, in the largest type of the screen.
    fn headline(&self, hub: &Hub, rows: &[Row], cx: &Context<Self>) -> impl IntoElement {
        let spacing = cx.prism().tokens().spacing;
        let reading = hub.certification.set.is_loading() || hub.certification.want || hub.org.docs.status.is_loading();
        let scope = match hub.org.name() {
            Some(org) if rows.iter().any(|r| r.needs().is_some()) => {
                trf!("{org}’s repositories. Choose one to see what it needs and how to settle it.", org = org)
            }
            Some(org) => trf!("{org}’s repositories. Choose one to see its code, its CI and its setup.", org = org),
            None => tr("This machine’s projects. Choose one to see its code, its CI and its setup.").to_owned(),
        };
        h_flex()
            .items_start()
            .gap(px(spacing.lg))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(spacing.xs))
                    .child(Text::new(list::headline(rows)).role(TextRole::Title1))
                    .child(ui::lead(scope, cx)),
            )
            .when(reading, |this| this.child(ui::status(tr("Reading…"), Tone::Info, cx)))
    }

    /// A project added by hand is this machine's: added with this machine chosen.
    fn adding(&self, cx: &Context<Self>) -> impl IntoElement {
        h_flex().gap_1().max_w(px(420.)).child(div().flex_1().child(ui::field(&self.add, cx))).child(
            IconButton::new("project-pick", IconName::FolderOpen, tr("Choose a folder to add as a project"))
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
        )
    }

    fn table(&self, id: &'static str, rows: &[&Row], projects: &[Project], selected: Option<&PathBuf>, cx: &Context<Self>) -> impl IntoElement {
        let organization = rows.iter().any(|r| r.standard.is_some());
        let spacing = cx.prism().tokens().spacing;
        let title = |text: &'static str| ui::caption(tr(text), cx).flex_shrink_0();
        let head = h_flex()
            .gap(px(spacing.md))
            .px(px(spacing.lg))
            .py(px(spacing.sm))
            .child(title(later("Repository")).w(NAME))
            .when(organization, |this| this.child(title(later("Standard")).w(STANDARD)))
            .child(title(later("Current code")).w(CODE))
            .child(title(if id == "needs" { later("What it needs") } else { later("Checks on this machine") }));
        let lines = rows.iter().take(MOST).enumerate().map(|(i, r)| self.row((id, i), r, organization, projects, selected, cx));
        ui::card(SharedString::from(format!("repositories-{id}")), cx).padding(0.).child(v_flex().child(head).children(lines))
    }

    fn row(
        &self,
        id: (&'static str, usize),
        r: &Row,
        organization: bool,
        projects: &[Project],
        selected: Option<&PathBuf>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let spacing = cx.prism().tokens().spacing;
        // What is as it should be is said quietly: only what asks for something has colour.
        let word = |(level, word): (forjen_desktop_core::overview::Level, &'static str)| {
            use forjen_desktop_core::overview::Level;
            match level {
                Level::Attention | Level::Critical => ui::pill(word, ui::level_tone(level), cx).into_any_element(),
                _ => ui::muted(word, cx).into_any_element(),
            }
        };
        let needs = r.needs();
        let says = needs.clone().or_else(|| activity(projects.iter().find(|p| p.name == r.name)));
        let open = r.path.clone();
        h_flex()
            .id(id)
            .role(Role::Button)
            .aria_label(format!("{}: {}", r.name, needs.as_deref().unwrap_or(tr("needs nothing"))))
            .gap(px(spacing.md))
            .px(px(spacing.lg))
            .py(px(spacing.sm))
            .items_center()
            .border_t_1()
            .border_color(ui::separator_color(cx))
            .when(open.is_some() && open.as_ref() == selected, |this| this.bg(ui::selected_fill(cx)))
            .child(div().w(NAME).flex_shrink_0().child(ui::strong(r.name.clone(), cx).truncate()))
            .when(organization, |this| this.child(div().w(STANDARD).flex_shrink_0().child(word(r.standard_text()))))
            .child(div().w(CODE).flex_shrink_0().child(word(r.code_text())))
            .child(div().flex_1().min_w_0().child(Text::new(says.unwrap_or_default()).role(TextRole::Callout).tone(if needs.is_some() {
                Ink::Primary
            } else {
                Ink::Secondary
            })))
            .when_some(open, |this, path| {
                this.cursor_pointer()
                    .hover(|s| s.bg(ui::hover_fill(cx)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub.update(cx, |hub, cx| {
                            crate::hub::choose_project(hub, path.clone());
                            cx.notify();
                        })
                    }))
                    .child(Icon::new(IconName::ChevronRight).size(14.).color(cx.prism().colors().text_tertiary))
            })
            .test_support()
    }

    /// The ones that ask for nothing: a sentence, and the list when asked for or when it is all there is.
    fn quiet(&self, rows: &[&Row], projects: &[Project], selected: Option<&PathBuf>, needs: bool, cx: &Context<Self>) -> impl IntoElement {
        let spacing = cx.prism().tokens().spacing;
        let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
        let shown = self.all || !needs;
        v_flex()
            .gap(px(spacing.sm))
            .when(needs, |this| {
                this.child(
                    h_flex()
                        .pt(px(spacing.md))
                        .gap(px(spacing.md))
                        .justify_between()
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(ui::strong(trf!("{n} in order: {names}", n = rows.len(), names = brief::names(&names)), cx))
                                .child(ui::muted(list::in_order(rows), cx)),
                        )
                        .child(Button::new("repositories-all", if self.all { tr("Hide them") } else { tr("Show them") }).small().outline().on_click(
                            cx.listener(|this, _, _, cx| {
                                this.all = !this.all;
                                cx.notify();
                            }),
                        )),
                )
            })
            .when(!needs, |this| this.child(ui::muted(list::in_order(rows), cx)))
            .when(shown, |this| this.child(self.table("quiet", rows, projects, selected, cx)))
    }

    fn board(&self, hub: &Hub, rows: &[Row], projects: &[Project], selected: Option<&PathBuf>, cx: &Context<Self>) -> Div {
        let (needs, rest): (Vec<&Row>, Vec<&Row>) = rows.iter().partition(|r| r.needs().is_some());
        let (quiet, absent): (Vec<&Row>, Vec<&Row>) = rest.into_iter().partition(|r| r.path.is_some());
        let away: Vec<String> = absent.iter().map(|r| r.name.clone()).collect();
        let status = hub.org.docs.status.value();
        let decide: Vec<(String, String)> = status
            .iter()
            .flat_map(|s| {
                let problems = s.problems.iter().map(|p| (tr("A problem in the organization’s harness").to_owned(), p.clone()));
                s.conflicts.iter().filter(|c| !c.resolved).map(brief::conflict).chain(problems)
            })
            .collect();
        let hidden = needs.len().max(quiet.len()).saturating_sub(MOST);
        ui::screen(cx)
            .child(self.headline(hub, rows, cx))
            .when(hub.org.selected.is_none(), |this| this.child(self.adding(cx)))
            .children(hub.org.docs.status.problem().map(|p| ui::problem(p, cx)))
            .children(hub.certification.set.problem().filter(|_| hub.org.docs.status.problem().is_none()).map(|p| ui::problem(p, cx)))
            .when(!needs.is_empty(), |this| this.child(self.table("needs", &needs, projects, selected, cx)))
            .when(!decide.is_empty(), |this| this.child(ui::section(tr("Between repositories"), cx)).child(decisions(&decide, cx)))
            .when(!quiet.is_empty(), |this| this.child(self.quiet(&quiet, projects, selected, !needs.is_empty(), cx)))
            .when(!away.is_empty(), |this| this.child(ui::muted(trf!("Not on this machine: {names}.", names = away.join(", ")), cx)))
            .when(hidden > 0, |this| this.child(ui::muted(trf!("Only the first {n} of each list are shown.", n = MOST), cx)))
    }
}

/// What somebody has to decide for more than one repository.
fn decisions(all: &[(String, String)], cx: &App) -> impl IntoElement {
    let spacing = cx.prism().tokens().spacing;
    ui::card("repositories-between", cx).padding(0.).child(v_flex().children(all.iter().enumerate().map(|(i, (title, detail))| {
        h_flex()
            .gap(px(spacing.md))
            .px(px(spacing.lg))
            .py(px(spacing.md))
            .when(i > 0, |this| this.border_t_1().border_color(ui::separator_color(cx)))
            .child(Icon::new(IconName::TriangleAlert).size(18.).color(Tone::Warn.status().colors(cx).base))
            .child(v_flex().flex_1().min_w_0().child(ui::strong(title.clone(), cx)).child(ui::muted(detail.clone(), cx)))
    })))
}

impl Render for RepositoriesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::replace(&mut self.said_in, i18n::lang()) != i18n::lang() {
            self.add.update(cx, |s, cx| s.set_placeholder(tr(ADD_HINT), window, cx));
        }
        let entity = self.hub.clone();
        let hub = entity.read(cx);
        let set = hub.certification.set.value().filter(|s| s.org == hub.org.name());
        let (rows, projects) = match (&hub.org.selected, hub.org.harness_root(), hub.org.docs.status.value()) {
            (None, ..) => {
                let all = hub.projects();
                (list::of_machine(&all, set), all.to_vec())
            }
            (Some(_), Some(root), Some(status)) => {
                let rows = list::of_organization(root, status, set);
                let here: Vec<_> = rows.iter().filter_map(|r| Some((r.name.clone(), r.path.clone()?))).collect();
                (rows, projects::of_repositories(&hub.projects(), &here))
            }
            _ => (Vec::new(), Vec::new()),
        };
        // One opened by itself for another screen was not chosen here.
        let selected = hub.selected_project.clone().filter(|_| hub.project_reason.is_none());
        let board = if rows.is_empty() {
            self.nothing(hub, cx).into_any_element()
        } else {
            self.board(hub, &rows, &projects, selected.as_ref(), cx).into_any_element()
        };
        let panel = selected.map(|path| {
            let row = rows.iter().find(|r| r.path.as_ref() == Some(&path));
            let project = row.and_then(|r| projects.iter().find(|p| p.name == r.name));
            panel::render(hub, &path, row, activity(project), cx)
        });
        let alone = panel.is_some() && window.viewport_size().width < PANEL_FROM;
        let spacing = cx.prism().tokens().spacing;
        h_flex()
            .size_full()
            .items_stretch()
            .when(!alone, |this| this.child(div().id("repositories-board").flex_1().min_w_0().h_full().overflow_y_scroll().child(board)))
            .when_some(panel, |this, panel| {
                this.child(
                    div()
                        .id("repository-panel")
                        .test_support()
                        .map(|p| if alone { p.flex_1() } else { p.w(PANEL).flex_shrink_0().border_l_1().border_color(ui::separator_color(cx)) })
                        .h_full()
                        .overflow_y_scroll()
                        .p(px(spacing.lg))
                        .child(panel),
                )
            })
    }
}

impl RepositoriesView {
    /// Why there is no list: not read, refused, or no repository.
    fn nothing(&self, hub: &Hub, cx: &Context<Self>) -> impl IntoElement {
        let screen = ui::screen(cx);
        match (&hub.org.selected, &hub.org.docs.status) {
            (None, _) => screen.child(self.adding(cx)).child(ui::empty(
                IconName::Folder,
                tr("No project yet"),
                tr("None is in the runs read. Add one by its folder."),
                cx,
            )),
            (Some(o), _) if o.harness.is_none() => screen.child(ui::empty(
                IconName::Building2,
                tr("Its repositories are not known"),
                tr("The organization names no harness folder: add it in Settings."),
                cx,
            )),
            (_, Source::Failed(p)) => screen.child(ui::problem(p, cx)),
            (_, Source::Idle | Source::Loading) => screen.child(ui::reading(cx)),
            _ => screen.child(ui::empty(IconName::Folder, tr("No repository"), tr("The organization’s harness lists none."), cx)),
        }
    }
}

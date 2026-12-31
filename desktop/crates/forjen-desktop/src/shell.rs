//! The window: sidebar, top bar, the screen in view and a status bar. It owns the hub and routes the
//! actions of the keyboard, the menus and the palette.

use forjen_desktop_core::i18n::tr;
use forjen_desktop_core::trf;
use std::time::Instant;

use forjen_desktop_core::request::Machine;
use forjen_desktop_core::settings::ThemeChoice;
use gpui_kit::component::{WindowExt as _, h_flex, notification::Notification, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{
    ActivePrism as _, AppShell, Button, ControlSize, IconButton, IconName, Picker, Sidebar, SidebarItem, SidebarSection, StatusBar, Text, Toolbar,
    ToolbarGroup,
};

use crate::actions::{
    CloseDetail, Module, Navigate, OpenAllRuns, OpenPack, OpenProject, OpenRun, Refresh, SHELL_CONTEXT, TogglePalette, ToggleSidebar, ToggleTheme,
};
use crate::hub::{ActivityState, Hub};
use crate::ui::{self, Tone};
use crate::views;

/// Each machine's state in a word, judged as the Machines screen judges it (by the age of its last
/// snapshot, not only by whether it answered), so the two never disagree. Shown once, in the status bar.
fn machine_statuses(hub: &Hub, cx: &App) -> Vec<prism_ui::prelude::Badge> {
    hub.machines()
        .into_iter()
        .map(|m| {
            let source = hub.snapshots.get(&m).cloned().unwrap_or_default();
            ui::machine_state(m.name(), &source, forjen_desktop_core::cadence::max_age(crate::hub::kind_of(&m)), cx)
        })
        .collect()
}

/// The sidebar's width, before PRISM's inset.
const SIDEBAR_WIDTH: f32 = 224.;
/// Below this window width the sidebar is an icon rail.
const RAIL_BELOW: f32 = 1100.;

pub struct Shell {
    pub hub: Entity<Hub>,
    collapsed: bool,
    focus: FocusHandle,
    executions: Entity<views::executions::Executions>,
    settings: Entity<views::settings::SettingsView>,
    repositories: Entity<views::repositories::RepositoriesView>,
    live: Entity<views::live::LiveView>,
    notified: usize,
    started: Instant,
    first_frame: Option<f64>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(started: Instant, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = cx.new(Hub::new);
        Self::with_hub(hub, started, window, cx)
    }

    pub fn with_hub(hub: Entity<Hub>, started: Instant, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = hub.read(cx).settings.clone();
        crate::appearance::apply(&settings, cx);
        let executions = cx.new(|cx| views::executions::Executions::new(hub.clone(), window, cx));
        let settings = cx.new(|cx| views::settings::SettingsView::new(hub.clone(), window, cx));
        let repositories = cx.new(|cx| views::repositories::RepositoriesView::new(hub.clone(), window, cx));
        let live = cx.new(|cx| views::live::LiveView::new(hub.clone(), window, cx));
        let subscriptions = vec![
            cx.observe_in(&hub, window, Self::on_hub),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                this.hub.update(cx, |hub, cx| hub.set_window_active(active, cx));
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Shell {
            hub,
            collapsed: false,
            focus,
            executions,
            settings,
            repositories,
            live,
            notified: 0,
            started,
            first_frame: None,
            _subscriptions: subscriptions,
        }
    }

    /// After every change of the hub: tell the person what their operations came to, and follow a live log.
    fn on_hub(&mut self, hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) {
        let (settled, wants_follow) = {
            let h = hub.read(cx);
            let settled: Vec<_> =
                h.ops.activity.iter().skip(self.notified).take_while(|a| !matches!(a.state, ActivityState::Sending)).cloned().collect();
            (settled, h.focus.as_ref().is_some_and(|f| f.wants_follow(&h.reader)))
        };
        for activity in settled {
            self.notified += 1;
            let note = match &activity.state {
                ActivityState::Answered(a) if a.done() => {
                    Notification::success(format!("{}: {}", activity.title, if a.message.is_empty() { &a.state } else { &a.message }))
                }
                ActivityState::Answered(a) => {
                    Notification::warning(trf!("{title}: refused ({code}) {message}", title = activity.title, code = a.code, message = a.message))
                }
                ActivityState::Failed(e) => Notification::error(format!("{}: {e}", activity.title)),
                ActivityState::Sending => continue,
            };
            window.push_notification(note, cx);
        }
        // A screen read per repository never opens empty: it opens the most recently active one.
        hub.update(cx, |hub, cx| {
            crate::hub::open_default_project(hub, cx);
        });
        if wants_follow {
            hub.update(cx, |hub, cx| {
                if let Some(focus) = hub.focus.as_mut() {
                    focus.start_follow(&mut hub.reader, cx);
                }
            });
        }
        cx.notify();
    }

    fn open_all_runs(&mut self, _: &OpenAllRuns, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.runs_every_org = true;
            hub.set_module(Module::Executions, cx);
        });
    }

    fn navigate(&mut self, action: &Navigate, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.set_module(action.0, cx));
    }

    fn open_run(&mut self, action: &OpenRun, _: &mut Window, cx: &mut Context<Self>) {
        let machine = if action.machine == "local" { Some(Machine::Local) } else { Machine::remote(&action.machine) };
        let Some(machine) = machine else { return };
        self.hub.update(cx, |hub, cx| {
            hub.selected_machine = machine.clone();
            hub.set_module(Module::Executions, cx);
            hub.ensure_history(&machine, false, cx);
            hub.select_run(machine, action.id.clone(), cx);
        });
    }

    fn open_project(&mut self, action: &OpenProject, _: &mut Window, cx: &mut Context<Self>) {
        let path = std::path::PathBuf::from(&action.0);
        self.hub.update(cx, |hub, cx| {
            crate::hub::choose_project(hub, path);
            hub.set_module(Module::Repositories, cx);
            cx.notify();
        });
    }

    fn open_pack(&mut self, action: &OpenPack, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.set_module(Module::Governance, cx);
            hub.select_pack(action.0.clone(), cx);
        });
    }

    fn refresh(&mut self, _: &Refresh, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.refresh_all(cx));
    }

    fn toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.collapsed = !self.collapsed;
        cx.notify();
    }

    fn toggle_theme(&mut self, _: &ToggleTheme, _: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.prism().is_dark() { ThemeChoice::Light } else { ThemeChoice::Dark };
        crate::appearance::change(&self.hub, cx, |s| s.theme = next);
    }

    fn close_detail(&mut self, _: &CloseDetail, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.focus = None;
            if hub.module == Module::Repositories {
                hub.selected_project = None;
            }
            cx.notify();
        });
    }

    fn toggle_palette(&mut self, _: &TogglePalette, window: &mut Window, cx: &mut Context<Self>) {
        crate::palette::open(&self.hub, window, cx);
    }

    /// The navigation; an icon rail when the window is narrow, so the screen keeps its room.
    fn sidebar(&self, hub: &Hub, narrow: bool, cx: &App) -> impl IntoElement {
        let current = hub.module;
        // A screen this FORJEN cannot serve says so itself; a badge here would read as a count.
        let item = |m: Module| {
            SidebarItem::new(SharedString::from(format!("nav-{m:?}")), m.title(), m.icon())
                .selected(current == m || current.parent() == Some(m))
                .on_click(move |_, window, cx| window.dispatch_action(Box::new(Navigate(m)), cx))
        };
        // The menu's groups: each screen up to the next group's first.
        let group = |section: SidebarSection, from: Module, to: Module| {
            section.items(Module::menu().filter(move |m| (from as usize..to as usize).contains(&(*m as usize))).map(item))
        };
        let version = hub.caps.value().map_or_else(|| tr("not connected").to_owned(), |c| format!("FORJEN {}", c.version));
        let prism = cx.prism();
        let t = prism.tokens();
        let mark = img(crate::brand::symbol(prism.is_dark())).size(px(t.geometry.control_md)).flex_shrink_0();
        // What a person opens every day first; a screen inside another is reached from it.
        Sidebar::new("forjen-sidebar")
            .width(SIDEBAR_WIDTH)
            .collapsed(narrow)
            .header(
                v_flex().gap(px(t.spacing.sm)).child(
                    ui::h_row(cx).child(mark).child(v_flex().min_w_0().child(Text::headline("FORJEN")).child(Text::caption(version).truncate())),
                ),
            )
            .section(group(SidebarSection::untitled(), Module::Overview, Module::Flow))
            .section(group(SidebarSection::new(tr("Time and delivery")), Module::Flow, Module::Agents))
            .section(group(SidebarSection::new(tr("Agents and skills")), Module::Agents, Module::Settings))
            // Pinned below the scrolling list: always one click away, whatever the window's height.
            .footer_section(SidebarSection::untitled().item(item(Module::Settings)))
    }

    /// The organization every screen of an organization reads for, always in view and changed here.
    fn organizations(&self, hub: &Hub) -> AnyElement {
        let list = &hub.settings.organizations;
        if list.is_empty() {
            // Found by itself from the repositories the history names; else one click on its harness folder.
            let (looking, hub) = (crate::state::discover::looking(hub), self.hub.clone());
            let label = if looking { tr("Looking for your organization…") } else { tr("Choose an organization…") };
            return Button::new("org-pick", label)
                .small()
                .outline()
                .disabled(looking)
                .tooltip(tr("Its harness folder: none was found in this machine's history"))
                .on_click(move |_, _, cx| hub.update(cx, |_, cx| crate::state::discover::pick(cx)))
                .into_any_element();
        }
        let names: Vec<String> = list.iter().map(|o| o.name.clone()).collect();
        let chosen = hub.org.name().and_then(|name| names.iter().position(|n| *n == name));
        let hub = self.hub.clone();
        Picker::new("organization", tr("Organization"))
            .value_only()
            .size(ControlSize::Small)
            // This machine, no organization: its own projects, on every screen.
            .options(names.iter().cloned().chain([tr("This machine").to_owned()]))
            .selected(chosen.unwrap_or(names.len()))
            .on_select(move |i, _, cx| {
                hub.update(cx, |hub, cx| match names.get(i) {
                    Some(name) => crate::state::org::choose(hub, name, cx),
                    None => crate::state::org::choose_machine(hub, cx),
                });
            })
            .into_any_element()
    }

    fn toolbar(&self, hub: &Hub, cx: &App) -> impl IntoElement {
        let dark = cx.prism().is_dark();
        Toolbar::new("forjen-toolbar")
            // With the sidebar hidden the window's controls sit over the toolbar: leave them their room.
            .reserve_window_controls(self.collapsed)
            .leading(
                IconButton::new("toggle-sidebar", IconName::PanelLeft, tr("Show or hide the sidebar"))
                    .shortcut("⌘B")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleSidebar), cx)),
            )
            .title(Text::headline(hub.module.title()).heading("screen-title", 1).truncate())
            // The organization every screen reads for: global context, in view on every screen.
            .trailing(self.organizations(hub))
            .trailing(
                Button::new("search", tr("Search"))
                    .ghost()
                    .small()
                    .icon(IconName::Search)
                    .shortcut(crate::actions::PALETTE_LABEL)
                    .show_shortcut()
                    .tooltip(tr("Find a screen, repository, run, pack or machine"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(TogglePalette), cx)),
            )
            .trailing(
                ToolbarGroup::new("toolbar-actions")
                    .child(
                        IconButton::new("refresh", IconName::RefreshCw, tr("Read again"))
                            .shortcut("⌘R")
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Refresh), cx)),
                    )
                    .child(
                        IconButton::new("theme", if dark { IconName::Sun } else { IconName::Moon }, tr("Switch between light and dark"))
                            .shortcut("⇧⌘L")
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx)),
                    ),
            )
    }

    fn status_bar(&self, hub: &Hub, cx: &App) -> impl IntoElement {
        let live = hub.settings.cadence != forjen_desktop_core::settings::Cadence::Manual;
        StatusBar::new()
            // The one place machines are shown in every screen: one that stops answering is seen at once,
            // and a click opens Machines.
            .child(
                h_flex()
                    .id("status-machines")
                    .gap(px(cx.prism().tokens().spacing.xs))
                    .cursor_pointer()
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Machines)), cx))
                    .children(machine_statuses(hub, cx)),
            )
            .when_some(hub.settings_problem.clone(), |this, p| {
                this.child(
                    div()
                        .id("settings-problem")
                        .cursor_pointer()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Settings)), cx))
                        .child(ui::pill(trf!("settings not read, defaults in use: {why}", why = p), Tone::Bad, cx)),
                )
            })
            .child(div().flex_1())
            .when_some(self.first_frame.filter(|_| hub.module == Module::Settings), |this, ms| {
                this.child(trf!("first frame {ms} ms", ms = format!("{ms:.0}")))
            })
            .child(if live { tr("Updates by itself") } else { tr("Updates when asked (⌘R)") })
    }

    fn content(&self, hub: &Hub, cx: &App) -> AnyElement {
        match hub.module {
            Module::Overview => views::overview::render(hub, cx).into_any_element(),
            Module::Executions => self.executions.clone().into_any_element(),
            Module::Machines => views::machines::render(&self.hub, hub, cx).into_any_element(),
            Module::Repositories => self.repositories.clone().into_any_element(),
            Module::Live => self.live.clone().into_any_element(),
            Module::Quality => views::quality::render(&self.hub, hub, cx).into_any_element(),
            Module::Agents => views::agents::render(hub, cx).into_any_element(),
            Module::Skills => views::skills::render(&self.hub, hub, cx).into_any_element(),
            Module::Governance => views::packs::governance(&self.hub, hub, cx).into_any_element(),
            Module::Performance => views::lab::performance(&self.hub, hub, cx).into_any_element(),
            Module::Evolution => views::lab::evolution(&self.hub, hub, cx).into_any_element(),
            Module::Setup => views::setup::render(&self.hub, hub, cx).into_any_element(),
            Module::Flow | Module::Delivery | Module::Pipelines | Module::Organization | Module::Bottlenecks | Module::Experiments => {
                self.engineering(hub, cx)
            }
            Module::Settings => self.settings.clone().into_any_element(),
        }
    }

    /// The screens of the engineering flow and the organization: drawn from the hub alone.
    fn engineering(&self, hub: &Hub, cx: &App) -> AnyElement {
        match hub.module {
            Module::Flow => views::flow::render(&self.hub, hub, cx).into_any_element(),
            Module::Delivery => views::delivery::render(&self.hub, hub, cx).into_any_element(),
            Module::Pipelines => views::pipelines::render(&self.hub, hub, cx).into_any_element(),
            _ => views::organization::render(&self.hub, hub, cx).into_any_element(),
        }
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first_frame.is_none() {
            let ms = self.started.elapsed().as_secs_f64() * 1000.0;
            self.first_frame = Some(ms);
            if std::env::var_os("FORJEN_DESKTOP_REPORT_STARTUP").is_some() {
                eprintln!("forjen-desktop: first frame after {ms:.1} ms");
            }
        }
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        let toolbar = self.toolbar(hub, cx);
        let content = self.content(hub, cx);
        let status = self.status_bar(hub, cx);
        // One scroll per screen: a screen opens at its top, not where the previous one was left.
        let scroll_id = SharedString::from(format!("content-{:?}", hub.module));
        let shell = AppShell::new()
            .toolbar(toolbar)
            .content(
                v_flex()
                    .size_full()
                    .children(views::repositories::pages(hub, cx))
                    .child(div().id(scroll_id).flex_1().w_full().min_h_0().overflow_y_scroll().child(content)),
            )
            .status_bar(status);
        let narrow = window.viewport_size().width < px(RAIL_BELOW);
        let shell = if self.collapsed { shell } else { shell.sidebar(self.sidebar(hub, narrow, cx)) };
        div()
            .id("forjen-shell")
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::navigate))
            .on_action(cx.listener(Self::open_all_runs))
            .on_action(cx.listener(Self::open_run))
            .on_action(cx.listener(Self::open_project))
            .on_action(cx.listener(Self::open_pack))
            .on_action(cx.listener(Self::refresh))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::close_detail))
            .size_full()
            .child(shell)
    }
}

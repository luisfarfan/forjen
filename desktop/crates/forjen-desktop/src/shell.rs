//! The window: sidebar, top bar, the screen in view and a status bar. It owns the hub and routes the
//! actions of the keyboard, the menus and the palette.

use std::time::Instant;

use forjen_desktop_core::request::Machine;
use forjen_desktop_core::settings::ThemeChoice;
use forjen_desktop_core::source::Source;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::sidebar::{Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, Theme, ThemeMode, WindowExt as _, button::Button, button::ButtonVariants as _, h_flex, kbd::Kbd,
    notification::Notification, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::actions::{
    CloseDetail, Module, Navigate, OpenPack, OpenProject, OpenRun, Refresh, SHELL_CONTEXT, TogglePalette, ToggleSidebar, ToggleTheme,
};
use crate::hub::{ActivityState, Hub};
use crate::ui::{self, Tone};
use crate::views;

pub struct Shell {
    pub hub: Entity<Hub>,
    collapsed: bool,
    focus: FocusHandle,
    executions: Entity<views::executions::Executions>,
    settings: Entity<views::settings::SettingsView>,
    projects: Entity<views::projects::ProjectsView>,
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
        apply_theme(hub.read(cx).settings.theme, window, cx);
        let executions = cx.new(|cx| views::executions::Executions::new(hub.clone(), window, cx));
        let settings = cx.new(|cx| views::settings::SettingsView::new(hub.clone(), window, cx));
        let projects = cx.new(|cx| views::projects::ProjectsView::new(hub.clone(), window, cx));
        let subscriptions = vec![
            cx.observe_in(&hub, window, Self::on_hub),
            cx.observe_window_activation(window, |this, window, cx| {
                let active = window.is_window_active();
                this.hub.update(cx, |hub, cx| hub.set_window_active(active, cx));
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.hub.read(cx).settings.theme == ThemeChoice::System {
                    Theme::sync_system_appearance(Some(window), cx);
                }
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        Shell { hub, collapsed: false, focus, executions, settings, projects, notified: 0, started, first_frame: None, _subscriptions: subscriptions }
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
                ActivityState::Answered(a) => Notification::warning(format!("{}: refused ({}) {}", activity.title, a.code, a.message)),
                ActivityState::Failed(e) => Notification::error(format!("{}: {e}", activity.title)),
                ActivityState::Sending => continue,
            };
            window.push_notification(note, cx);
        }
        if wants_follow {
            hub.update(cx, |hub, cx| {
                if let Some(focus) = hub.focus.as_mut() {
                    focus.start_follow(&mut hub.reader, cx);
                }
            });
        }
        cx.notify();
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
            hub.selected_project = Some(path.clone());
            hub.set_module(Module::Projects, cx);
            hub.repos.refresh(&path, &mut hub.reader, cx);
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

    fn toggle_theme(&mut self, _: &ToggleTheme, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.theme().mode.is_dark() { ThemeChoice::Light } else { ThemeChoice::Dark };
        self.hub.update(cx, |hub, _| hub.settings.theme = next);
        let dir = self.hub.read(cx).dir.clone();
        let _ = self.hub.read(cx).settings.save(&dir);
        apply_theme(next, window, cx);
    }

    fn close_detail(&mut self, _: &CloseDetail, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.close_focus();
            cx.notify();
        });
    }

    fn toggle_palette(&mut self, _: &TogglePalette, window: &mut Window, cx: &mut Context<Self>) {
        crate::palette::open(&self.hub, window, cx);
    }

    fn sidebar(&self, hub: &Hub, cx: &App) -> impl IntoElement {
        let lab = hub.caps.value().is_some_and(|c| c.lab());
        let groups = ["Operate", "Understand", "Improve"].map(|group| {
            let items = Module::ALL.iter().filter(|m| m.group() == group).map(|m| {
                let module = *m;
                let item = SidebarMenuItem::new(module.title())
                    .icon(module.icon())
                    .active(hub.module == module)
                    .on_click(move |_, window, cx| window.dispatch_action(Box::new(Navigate(module)), cx));
                if module.needs_lab() && !lab {
                    item.suffix(|_, cx| div().text_xs().text_color(cx.theme().muted_foreground).child("0.4"))
                } else {
                    item
                }
            });
            SidebarGroup::new(group).child(SidebarMenu::new().children(items))
        });
        let version = hub.caps.value().map_or_else(|| "FORJEN not connected".to_owned(), |c| format!("FORJEN {}", c.version));
        Sidebar::new("forjen-sidebar")
            .collapsed(self.collapsed)
            .w(px(232.))
            .header(
                SidebarHeader::new().child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .size_7()
                                .flex_shrink_0()
                                .rounded(cx.theme().radius)
                                .bg(cx.theme().primary)
                                .text_color(cx.theme().primary_foreground)
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_semibold()
                                .child("F"),
                        )
                        .when(!self.collapsed, |this| {
                            this.child(
                                v_flex()
                                    .child(div().font_semibold().child("FORJEN"))
                                    .child(div().text_xs().text_color(cx.theme().muted_foreground).child(version)),
                            )
                        }),
                ),
            )
            .children(groups)
            .child(
                SidebarGroup::new("System").child(
                    SidebarMenu::new().child(
                        SidebarMenuItem::new("Settings")
                            .icon(IconName::Settings)
                            .active(hub.module == Module::Settings)
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Settings)), cx)),
                    ),
                ),
            )
    }

    fn top_bar(&self, hub: &Hub, cx: &App) -> impl IntoElement {
        let live = hub.settings.cadence != forjen_desktop_core::settings::Cadence::Manual;
        let shortcut = crate::actions::PALETTE_KEY;
        h_flex()
            .h(px(48.))
            .px_4()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().text_sm().font_semibold().child(hub.module.title()))
            .child(div().flex_1())
            .child(
                Button::new("search")
                    .ghost()
                    .small()
                    .icon(IconName::Search)
                    .label("Search")
                    .child(Kbd::new(Keystroke::parse(shortcut).expect("valid key")))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(TogglePalette), cx)),
            )
            .child(ui::status(if live { "Live" } else { "Manual" }, if live { Tone::Good } else { Tone::Muted }, cx))
            .child(
                Button::new("refresh")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .tooltip("Read again (⌘R)")
                    .accessibility_label("Read again")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Refresh), cx)),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if cx.theme().mode.is_dark() { IconName::Sun } else { IconName::Moon })
                    .tooltip("Light or dark (⌘⇧L)")
                    .accessibility_label("Switch between light and dark")
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ToggleTheme), cx)),
            )
    }

    fn status_bar(&self, hub: &Hub, cx: &App) -> impl IntoElement {
        let machines = hub.machines().into_iter().map(|m| {
            let source = hub.snapshots.get(&m);
            let tone = match source {
                Some(Source::Ready(_)) => Tone::Good,
                Some(Source::Stale { .. }) => Tone::Warn,
                Some(Source::Failed(_)) => Tone::Bad,
                _ => Tone::Muted,
            };
            ui::status(m.name().to_owned(), tone, cx)
        });
        let binary = hub.reader.binary.as_ref().map_or_else(|| "forjen: not found".to_owned(), |b| b.display().to_string());
        let startup = self.first_frame.map(|ms| format!("first frame {ms:.0} ms")).unwrap_or_default();
        h_flex()
            .h(px(28.))
            .px_4()
            .gap_4()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().status_bar)
            .text_xs()
            .children(machines)
            .when_some(hub.settings_problem.clone(), |this, p| {
                this.child(
                    div()
                        .id("settings-problem")
                        .cursor_pointer()
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(Navigate(Module::Settings)), cx))
                        .child(ui::pill(format!("settings not read, defaults in use: {p}"), Tone::Bad, cx)),
                )
            })
            .child(div().flex_1())
            .child(div().text_color(cx.theme().muted_foreground).child(startup))
            .child(div().text_color(cx.theme().muted_foreground).child(binary))
    }

    fn content(&self, hub: &Hub, cx: &App) -> AnyElement {
        match hub.module {
            Module::Overview => views::overview::render(hub, cx).into_any_element(),
            Module::Executions => self.executions.clone().into_any_element(),
            Module::Machines => views::machines::render(&self.hub, hub, cx).into_any_element(),
            Module::Projects => self.projects.clone().into_any_element(),
            Module::Quality => views::quality::render(&self.hub, hub, cx).into_any_element(),
            Module::Agents => views::agents::render(hub, cx).into_any_element(),
            Module::Skills => views::skills::render(&self.hub, hub, cx).into_any_element(),
            Module::Governance => views::lab::governance(&self.hub, hub, cx).into_any_element(),
            Module::Performance => views::lab::performance(&self.hub, hub, cx).into_any_element(),
            Module::Evolution => views::lab::evolution(&self.hub, hub, cx).into_any_element(),
            Module::Settings => self.settings.clone().into_any_element(),
        }
    }
}

pub fn apply_theme(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
    match choice {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.first_frame.is_none() {
            let ms = self.started.elapsed().as_secs_f64() * 1000.0;
            self.first_frame = Some(ms);
            if std::env::var_os("FORJEN_DESKTOP_REPORT_STARTUP").is_some() {
                eprintln!("forjen-desktop: first frame after {ms:.1} ms");
            }
        }
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        let sidebar = self.sidebar(hub, cx);
        let top = self.top_bar(hub, cx);
        let content = self.content(hub, cx);
        let status = self.status_bar(hub, cx);
        h_flex()
            .id("forjen-shell")
            .key_context(SHELL_CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::navigate))
            .on_action(cx.listener(Self::open_run))
            .on_action(cx.listener(Self::open_project))
            .on_action(cx.listener(Self::open_pack))
            .on_action(cx.listener(Self::refresh))
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::toggle_theme))
            .on_action(cx.listener(Self::toggle_palette))
            .on_action(cx.listener(Self::close_detail))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(sidebar)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(top)
                    .child(div().id("content").flex_1().min_h_0().overflow_y_scroll().child(content))
                    .child(status),
            )
    }
}

//! Settings: the desktop's own preferences (kept in its data directory, never in FORJEN's), the
//! connection to FORJEN, diagnostics, and operations that were sent and never answered.

use std::path::PathBuf;

use forjen_desktop_core::fmt;
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::settings::{Cadence, ThemeChoice};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _, WindowExt as _, button::Button, button::ButtonVariants as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::hub::Hub;
use crate::ui::{self, Tone};

pub struct SettingsView {
    hub: Entity<Hub>,
    binary: Entity<InputState>,
    remotes: Entity<InputState>,
    manifest: Entity<InputState>,
    governance: Entity<InputState>,
    days: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

fn path_text(p: &Option<PathBuf>) -> String {
    p.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
}

/// An absolute path, or nothing; anything else is refused rather than guessed.
fn parse_path(text: &str) -> Result<Option<PathBuf>, String> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let p = PathBuf::from(t);
    if p.is_absolute() { Ok(Some(p)) } else { Err(format!("{t}: an absolute path is needed")) }
}

impl SettingsView {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = hub.read(cx).settings.clone();
        let input = |value: String, placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = placeholder.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder).default_value(value))
        };
        let binary = input(path_text(&s.binary), "found automatically (FORJEN_DESKTOP_BIN, ~/.local/bin, PATH)", window, cx);
        let remotes = input(s.remotes.join(", "), "legion, ci-vm", window, cx);
        let manifest = input(path_text(&s.fleet_manifest), "/path/to/fleet.toml", window, cx);
        let governance = input(path_text(&s.governance_repo), "/path/to/the/repository/whose/policy/to/show", window, cx);
        let days = input(s.lab_days.to_string(), "30", window, cx);
        let subscriptions = vec![cx.observe(&hub, |_, _, cx| cx.notify())];
        SettingsView { hub, binary, remotes, manifest, governance, days, _subscriptions: subscriptions }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = |e: &Entity<InputState>, cx: &App| e.read(cx).value().to_string();
        let remotes: Vec<String> = value(&self.remotes, cx).split([',', ' ']).map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned).collect();
        let bad: Vec<&String> = remotes.iter().filter(|r| Machine::remote(r).is_none()).collect();
        let parsed = (
            parse_path(&value(&self.binary, cx)),
            parse_path(&value(&self.manifest, cx)),
            parse_path(&value(&self.governance, cx)),
            value(&self.days, cx).trim().parse::<u32>(),
        );
        let problem = match (&parsed, bad.is_empty()) {
            (_, false) => Some(format!("not a remote name: {}", bad.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))),
            ((Err(e), _, _, _) | (_, Err(e), _, _) | (_, _, Err(e), _), _) => Some(e.clone()),
            ((_, _, _, Err(_)), _) => Some("the lab's period is a number of days".to_owned()),
            ((_, _, _, Ok(d)), _) if !(1..=365).contains(d) => Some("the lab's period is 1 to 365 days".to_owned()),
            _ => None,
        };
        if let Some(problem) = problem {
            window.push_notification(gpui_kit::component::notification::Notification::error(problem), cx);
            return;
        }
        let (Ok(binary), Ok(manifest), Ok(governance), Ok(days)) = parsed else { return };
        self.hub.update(cx, |hub, cx| {
            hub.settings.binary = binary;
            hub.settings.remotes = remotes;
            hub.settings.fleet_manifest = manifest;
            hub.settings.governance_repo = governance;
            hub.settings.lab_days = days;
            hub.save_settings(cx);
        });
        window.push_notification(gpui_kit::component::notification::Notification::success("Settings saved"), cx);
    }

    fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, _| hub.settings.theme = choice);
        let hub = self.hub.read(cx);
        let _ = hub.settings.save(&hub.dir);
        crate::shell::apply_theme(choice, window, cx);
    }

    fn set_cadence(&mut self, cadence: Cadence, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.settings.cadence = cadence;
            hub.settings_problem = hub.settings.save(&hub.dir).err();
            hub.schedule(cx);
            cx.notify();
        });
    }
}

fn field(label: &str, hint: &str, input: &Entity<InputState>, cx: &App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(div().text_sm().font_semibold().child(label.to_owned()))
        .child(Input::new(input).small())
        .child(ui::muted(hint.to_owned(), cx).text_xs())
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        let theme = hub.settings.theme;
        let cadence = hub.settings.cadence;
        let themes = [(ThemeChoice::System, "System"), (ThemeChoice::Light, "Light"), (ThemeChoice::Dark, "Dark")].map(|(c, label)| {
            Button::new(SharedString::from(format!("theme-{label}")))
                .small()
                .when(theme == c, |b| b.primary())
                .when(theme != c, |b| b.outline())
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| this.set_theme(c, window, cx)))
        });
        let cadences = [
            (Cadence::Live, "Live", "every 3 s here, 20 s for remotes, while shown"),
            (Cadence::Relaxed, "Relaxed", "five times slower"),
            (Cadence::Manual, "Manual", "only when asked (⌘R)"),
        ]
        .map(|(c, label, _)| {
            Button::new(SharedString::from(format!("cadence-{label}")))
                .small()
                .when(cadence == c, |b| b.primary())
                .when(cadence != c, |b| b.outline())
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| this.set_cadence(c, cx)))
        });
        v_flex()
            .gap_5()
            .p_6()
            .max_w(px(980.))
            .child(ui::header("Settings", format!("Kept in {}. FORJEN's own configuration is not changed from here.", hub.dir.display()), cx))
            .when_some(hub.settings_problem.clone(), |this, p| this.child(ui::pill(p, Tone::Bad, cx)))
            .child(
                ui::card(cx)
                    .child(ui::card_title("Appearance and refresh", cx))
                    .child(h_flex().gap_2().child(ui::muted("Theme", cx).w(px(90.))).children(themes))
                    .child(h_flex().gap_2().child(ui::muted("Refresh", cx).w(px(90.))).children(cadences))
                    .child(ui::muted(
                        "Nothing is read for a screen that is not shown, and far less often while the window is in the background.",
                        cx,
                    )),
            )
            .child(
                ui::card(cx)
                    .child(ui::card_title("Connection", cx))
                    .child(field(
                        "forjen binary",
                        "Leave empty to find it. The desktop only runs this program; it never opens FORJEN's database.",
                        &self.binary,
                        cx,
                    ))
                    .child(field(
                        "Remote machines",
                        "Names declared under [engine.remotes.NAME] in FORJEN's configuration, comma separated. Each is read with --remote NAME.",
                        &self.remotes,
                        cx,
                    ))
                    .child(field("Fleet manifest", "For Governance: `forjen fleet status --manifest FILE` (FORJEN 0.4.0).", &self.manifest, cx))
                    .child(field(
                        "Governance repository",
                        "Whose approvals and rule changes Governance shows; empty means the project chosen.",
                        &self.governance,
                        cx,
                    ))
                    .child(field("Lab period (days)", "How far back the lab reads (Agents, Skills, Performance).", &self.days, cx))
                    .child(
                        h_flex().child(
                            Button::new("save-settings")
                                .small()
                                .primary()
                                .label("Save and reconnect")
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        ),
                    ),
            )
            .child(diagnostics(&hub_entity, hub, cx))
            .child(session_operations(hub, cx))
            .child(unanswered(&hub_entity, hub, cx))
    }
}

/// The binary, what it offers, where operations are recorded, and `forjen doctor`.
fn diagnostics(hub_entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let h_doc = hub_entity.clone();
    let doctor = &hub.doctor;
    ui::card(cx)
        .child(
            h_flex().justify_between().child(ui::card_title("Diagnostics", cx)).child(
                Button::new("doctor")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
                    .label("forjen doctor")
                    .on_click(move |_, _, cx| h_doc.update(cx, |hub, cx| hub.refresh_doctor(cx))),
            ),
        )
        .child(ui::kv("Binary", hub.reader.binary.as_ref().map_or("not found".to_owned(), |b| b.display().to_string()), cx))
        .child(ui::source(&hub.caps, cx, |c| {
            v_flex()
                .gap_1()
                .child(ui::kv("Version", c.version.clone(), cx))
                .child(ui::kv("Improvement lab (0.4.0)", if c.lab() { "available" } else { "not offered" }, cx))
                .child(ui::kv(
                    "Pages by cursor (0.4.1)",
                    if c.cursors() { "offered" } else { "not offered: older runs are read by asking for more" },
                    cx,
                ))
                .child(ui::kv(
                    "Log positions (0.4.1)",
                    if c.log_offsets() { "offered" } else { "not offered: live logs are followed from their beginning" },
                    cx,
                ))
                .child(ui::kv("Schemas", c.schemas.len().to_string(), cx))
                .into_any_element()
        }))
        .child(ui::kv("Operations log", hub.ops.audit.path().display().to_string(), cx))
        .child(ui::source(doctor, cx, |d| {
            let ok = d.problems == 0;
            let summary = if ok { "doctor: healthy".to_owned() } else { format!("doctor: {} to look at", d.problems) };
            // What needs attention first, then what is fine.
            let mut checks: Vec<_> = d.checks.iter().collect();
            checks.sort_by_key(|c| c.ok);
            v_flex()
                .gap_1()
                .child(ui::pill(summary, if ok { Tone::Good } else { Tone::Bad }, cx))
                .children(checks.into_iter().map(|c| ui::status(c.text.clone(), if c.ok { Tone::Good } else { Tone::Bad }, cx)))
                .into_any_element()
        }))
}

/// What the person confirmed in this session, and how each went.
fn session_operations(hub: &Hub, cx: &App) -> Div {
    ui::card(cx)
        .child(ui::card_title("This session's operations", cx))
        .when(hub.ops.activity.is_empty(), |this| this.child(ui::muted("None yet.", cx)))
        .children(hub.ops.activity.iter().rev().take(20).map(|a| {
            let (word, tone) = match &a.state {
                crate::hub::ActivityState::Sending => ("sending".to_owned(), Tone::Info),
                crate::hub::ActivityState::Answered(x) => (x.state.clone(), if x.done() { Tone::Good } else { Tone::Warn }),
                crate::hub::ActivityState::Failed(_) => ("no answer".to_owned(), Tone::Bad),
            };
            v_flex()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .child(ui::pill(word, tone, cx))
                        .child(div().text_sm().flex_1().child(a.title.clone()))
                        .child(ui::muted(fmt::ago(a.at, now()), cx)),
                )
                .when(!a.command.is_empty(), |this| this.child(ui::mono(a.command.clone(), cx).text_color(cx.theme().muted_foreground)))
        }))
}

/// Operations confirmed and sent that FORJEN never answered. A queue operation can be sent again under
/// the same id, after a new confirmation, while the intent is recent; one found in the queue's own record
/// was answered from it. A change in a repository or the lab that was interrupted is said, never resent.
fn unanswered(hub_entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Div {
    let unanswered = hub.ops.unanswered();
    let recovered = &hub.ops.recovered;
    let now = now();
    ui::card(cx)
        .child(ui::card_title("Operations without an answer", cx))
        .child(ui::muted(
            "Confirmed and sent, but the desktop never heard back (it closed, the machine did not answer). The queue's own record is read first; sending again uses the same id, so FORJEN applies it at most once.",
            cx,
        ))
        .when(unanswered.is_empty(), |this| this.child(ui::muted("None.", cx)))
        .children(unanswered.iter().rev().take(20).map(|e| {
            let plan = forjen_desktop_core::ops::plan_resend(e, now);
            let hub = hub_entity.clone();
            h_flex()
                .gap_2()
                .child(ui::pill(e.risk.clone(), if e.risk == "high" { Tone::Bad } else { Tone::Muted }, cx))
                .child(div().text_sm().flex_1().child(format!("{} · {} · {}", e.title, e.machine, fmt::short_id(&e.id))))
                .child(ui::muted(fmt::ago(e.at, now), cx))
                .map(|this| match plan {
                    // Shown and confirmed again like any operation; recorded before it is sent.
                    Some(plan) => this.child(
                        Button::new(SharedString::from(format!("resend-{}", e.id)))
                            .xsmall()
                            .outline()
                            .label("Send again…")
                            .on_click(move |_, window, cx| crate::confirm::ask(&hub, plan.clone(), window, cx)),
                    ),
                    None => this.child(ui::muted("over an hour old: plan it again from what the queue shows now", cx)),
                })
        }))
        .when(!recovered.reconciled.is_empty(), |this| {
            this.child(ui::section("Answered from the queue's record", cx))
                .children(recovered.reconciled.iter().rev().take(10).map(|e| ui::muted(format!("{} · {}", e.title, e.machine), cx)))
        })
        .when(!recovered.interrupted.is_empty(), |this| {
            this.child(ui::section("Interrupted when the desktop stopped (not sent again)", cx))
                .children(recovered.interrupted.iter().rev().take(10).map(|e| ui::muted(format!("{} · {} · {}", e.title, e.machine, fmt::ago(e.at, now)), cx)))
        })
        .when(recovered.compacted > 0, |this| this.child(ui::muted(format!("{} old entries compacted from the record at start.", recovered.compacted), cx)))
}

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

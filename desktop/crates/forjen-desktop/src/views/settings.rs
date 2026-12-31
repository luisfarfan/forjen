//! Settings: the desktop's own preferences (kept in its data directory, never in FORJEN's), the
//! connection to FORJEN, diagnostics, and operations that were sent and never answered.

use std::path::PathBuf;

use forjen_desktop_core::fmt;
use forjen_desktop_core::request::Machine;
use forjen_desktop_core::settings::{Cadence, Density, Effects, Look, Settings, ThemeChoice};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Button, Card, Field, IconName};

use crate::hub::Hub;
use crate::ui::{self, Tone};

pub struct SettingsView {
    hub: Entity<Hub>,
    binary: Entity<InputState>,
    remotes: Entity<InputState>,
    manifest: Entity<InputState>,
    governance: Entity<InputState>,
    days: Entity<InputState>,
    orgs: Entity<InputState>,
    /// The organizations the field was last filled from: one found meanwhile refills it, so saving never
    /// drops it.
    orgs_shown: Vec<forjen_desktop_core::settings::OrgEntry>,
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
        let orgs =
            input(forjen_desktop_core::settings::orgs_text(&s.organizations), "acme=/path/to/acme-harness, beta=/path/to/beta-harness", window, cx);
        let subscriptions = vec![cx.observe_in(&hub, window, |this: &mut Self, hub, window, cx| {
            let now = hub.read(cx).settings.organizations.clone();
            // Refilled only while the field still says what was shown: what the person is typing is kept.
            let untouched = this.orgs.read(cx).value() == forjen_desktop_core::settings::orgs_text(&this.orgs_shown);
            if now != this.orgs_shown && untouched {
                let text = forjen_desktop_core::settings::orgs_text(&now);
                this.orgs.update(cx, |s, cx| s.set_value(text, window, cx));
                this.orgs_shown = now;
            }
            cx.notify();
        })];
        let orgs_shown = s.organizations.clone();
        SettingsView { hub, binary, remotes, manifest, governance, days, orgs, orgs_shown, _subscriptions: subscriptions }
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
        let orgs = forjen_desktop_core::settings::parse_orgs(&value(&self.orgs, cx), &self.hub.read(cx).settings.organizations);
        let problem = problem.or_else(|| orgs.as_ref().err().cloned());
        if let Some(problem) = problem {
            window.push_notification(gpui_kit::component::notification::Notification::error(problem), cx);
            return;
        }
        let Ok(orgs) = orgs else { return };
        let (Ok(binary), Ok(manifest), Ok(governance), Ok(days)) = parsed else { return };
        self.hub.update(cx, |hub, cx| {
            hub.settings.binary = binary;
            hub.settings.remotes = remotes;
            hub.settings.fleet_manifest = manifest;
            hub.settings.governance_repo = governance;
            hub.settings.lab_days = days;
            hub.settings.organizations = orgs;
            hub.save_settings(cx);
        });
        window.push_notification(gpui_kit::component::notification::Notification::success("Settings saved"), cx);
    }
}

fn field(label: &str, hint: &str, input: &Entity<InputState>, cx: &App) -> impl IntoElement {
    Field::new(label.to_owned(), ui::field(input, cx)).description(hint.to_owned())
}

/// One of the desktop's settings chosen among a few values.
struct Choice<'a, T> {
    id: &'static str,
    label: &'a str,
    options: &'a [(T, &'static str)],
    current: T,
    hint: Option<&'a str>,
    set: fn(&mut Settings, T),
}

/// A labelled choice among a few: PRISM's segmented control, the selection the settings' value.
fn choice<T: Copy + PartialEq + 'static>(c: Choice<'_, T>, hub: &Entity<Hub>, cx: &App) -> impl IntoElement {
    let Choice { id, label, options, current, hint, set } = c;
    let hub = hub.clone();
    let control = ui::choose(id, options, current, move |v, _, cx| crate::appearance::change(&hub, cx, |s| set(s, v)));
    ui::h_row(cx).items_start().child(ui::muted(label.to_owned(), cx).w(px(72.)).flex_shrink_0().pt(px(4.))).child(
        v_flex()
            .items_start()
            .gap(px(cx.prism().tokens().spacing.xxs))
            .child(control)
            .when_some(hint, |this, h| this.child(ui::caption(h.to_owned(), cx))),
    )
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let materials = materials(window, cx);
        let hub_entity = self.hub.clone();
        let hub = hub_entity.read(cx);
        let st = hub.settings.clone();
        let (appearance, refresh) = (appearance(&hub_entity, &st, cx), refresh(&hub_entity, &st, cx));
        ui::screen(cx)
            .max_w(px(980.))
            .child(ui::lead(format!("Kept in {}. FORJEN's own configuration is not changed from here.", hub.dir.display()), cx))
            .when_some(hub.settings_problem.clone(), |this, p| this.child(ui::pill(p, Tone::Bad, cx)))
            .child(appearance)
            .child(materials)
            .child(refresh)
            .child(
                ui::card("settings-2", cx)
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
                    .child(field("Fleet manifest", "For Packs & fleet: `forjen fleet status --manifest FILE`. Empty: the fleet.toml of the chosen organization's harness, read as the organization.", &self.manifest, cx))
                    .child(field(
                        "Governance repository",
                        "Whose approvals and rule changes Packs & fleet shows. Empty: the project chosen, else the chosen organization's harness.",
                        &self.governance,
                        cx,
                    ))
                    .child(field("Lab period (days)", "How far back the lab reads (Agents, Skills, Performance).", &self.days, cx))
                    .child(field(
                        "Organizations",
                        "name=/path/to/its/harness/root, comma separated. Found by itself the first time, from the harnesses in this machine's run history; correct or add one here. Each is read with FORJEN_ORG=name.",
                        &self.orgs,
                        cx,
                    ))
                    .child(
                        h_flex().child(
                            Button::new("save-settings", "Save and reconnect")
                                .small()
                                .primary()
                                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                        ),
                    ),
            )
            .child(words(cx))
            .child(diagnostics(&hub_entity, hub, cx))
            .child(session_operations(hub, cx))
            .child(unanswered(&hub_entity, hub, cx))
    }
}

/// The words every screen uses, once, in plain language.
fn words(cx: &App) -> Card {
    const WORDS: [(&str, &str); 7] = [
        ("Pass", "FORJEN ran the repository's full verification on exactly this code and it passed. Recorded, with the commit."),
        ("FAIL", "It ran and something got worse or a check failed. The finding names what to fix."),
        ("Blocked", "FORJEN could not judge it (a tool missing, a folder it cannot read). The reason is shown; it is not a pass."),
        ("Not on record", "No full verification of this exact code was recorded on this machine yet. Not a failure: `forjen verify` records one."),
        ("—  (unknown)", "FORJEN has no data for it. Never shown as 0."),
        ("≥  (at least)", "Only the newest runs are loaded, so the count can be higher. Runs › Load older reads further back."),
        ("Observed", "A run FORJEN saw but did not supervise (for example, one CI started): counted apart, its time is not measured."),
    ];
    ui::card("settings-words", cx).child(ui::card_title("How to read the screens", cx)).children(WORDS.iter().map(|(word, meaning)| {
        h_flex()
            .gap_3()
            .items_start()
            .child(div().w(px(130.)).flex_shrink_0().child(ui::strong(*word, cx)))
            .child(ui::muted(*meaning, cx).flex_1().min_w_0())
    }))
}

/// Look, light or dark, PRISM's effects policy and density: applied as they are chosen.
fn appearance(hub_entity: &Entity<Hub>, st: &Settings, cx: &App) -> Card {
    ui::card("settings-appearance", cx)
        .child(ui::card_title("Appearance", cx))
        .child(choice(
            Choice {
                id: "look",
                label: "Look",
                options: &Look::ALL.map(|l| (l, crate::appearance::look_name(l))),
                current: st.look,
                hint: Some("PRISM UI's visual languages. Liquid Glass draws native glass on navigation from macOS 26."),
                set: |s, v| s.look = v,
            },
            hub_entity,
            cx,
        ))
        .child(choice(
            Choice {
                id: "mode",
                label: "Mode",
                options: &[(ThemeChoice::System, "System"), (ThemeChoice::Light, "Light"), (ThemeChoice::Dark, "Dark")],
                current: st.theme,
                hint: None,
                set: |s, v| s.theme = v,
            },
            hub_entity,
            cx,
        ))
        .child(choice(
            Choice {
                id: "effects",
                label: "Effects",
                options: &Effects::ALL.map(|e| (e, crate::appearance::effects_name(e))),
                current: st.effects,
                hint: Some(crate::appearance::effects_hint(st.effects)),
                set: |s, v| s.effects = v,
            },
            hub_entity,
            cx,
        ))
        .child(choice(
            Choice {
                id: "density",
                label: "Density",
                options: &Density::ALL.map(|d| (d, crate::appearance::density_name(d))),
                current: st.density,
                hint: None,
                set: |s, v| s.density = v,
            },
            hub_entity,
            cx,
        ))
}

/// What PRISM draws on this machine, as it decided it and as it reached the screen: the evidence that
/// Liquid Glass is native here (or why it is not), read from PRISM itself, never assumed.
fn materials(window: &Window, cx: &App) -> Card {
    use prism_ui::components::diagnostics::{self, Rendered};
    use prism_ui::materials::{Material, Placement, SurfaceRole};
    let prism = cx.prism();
    let caps = prism.capabilities();
    let yes = |b: bool| if b { "yes" } else { "no" };
    let os = caps.os_version.map_or_else(|| "unknown".to_owned(), |v| v.to_string());
    let a11y = &caps.accessibility;
    // The chrome the desktop asks glass for, resolved exactly as its surfaces are.
    let chrome = [
        ("Sidebar", SurfaceRole::Sidebar, Placement::Anchored),
        ("Toolbar capsule", SurfaceRole::Toolbar, Placement::Anchored),
        ("Glass over scrolling content", SurfaceRole::Toolbar, Placement::Floating),
        ("Popovers and menus", SurfaceRole::Popover, Placement::OverlayWindow),
    ];
    let id = window.window_handle().window_id();
    let on_screen: Vec<_> = diagnostics::surfaces().into_iter().filter(|s| s.window == id).collect();
    let native = on_screen.iter().filter(|s| matches!(s.rendered, Rendered::Native { .. })).count();
    let failed: Vec<_> = on_screen
        .iter()
        .filter_map(|s| match &s.rendered {
            Rendered::FellBack { error } => Some(format!("{}: {error}", s.id)),
            _ => None,
        })
        .collect();
    ui::card("settings-materials", cx)
        .child(ui::card_title("What PRISM draws on this Mac", cx))
        .child(ui::caption("Read from PRISM UI at run time: what this machine offers, what each surface resolves to and why.", cx))
        .child(ui::kv("GPUI backend", caps.backend.name(), cx))
        .child(ui::kv("macOS", os, cx))
        .child(ui::kv("Native Liquid Glass (NSGlassEffectView)", yes(caps.liquid_glass), cx))
        .child(ui::kv("Glass over the app's own content (window composition)", yes(caps.window_composition), cx))
        .child(ui::kv(
            "Reduce transparency · Increase contrast · Reduce motion",
            format!("{} · {} · {}", yes(a11y.reduce_transparency), yes(a11y.increase_contrast), yes(a11y.reduce_motion)),
            cx,
        ))
        .children(chrome.into_iter().map(|(label, role, placement)| {
            let r = prism.resolve_material(Material::Glass, role, placement, None);
            let tone = if r.realization.backdrop().is_some() { Tone::Good } else { Tone::Muted };
            v_flex()
                .gap(px(cx.prism().tokens().spacing.xxs))
                .child(h_flex().justify_between().gap_2().child(ui::muted(label, cx)).child(ui::status(r.realization.label(), tone, cx)))
                .child(ui::caption(r.reason.explain(), cx))
        }))
        .child(ui::kv("Native materials on screen now", format!("{native} in this window"), cx))
        .children(failed.into_iter().map(|f| ui::status(format!("native failed, painted instead: {f}"), Tone::Bad, cx)))
}

/// How often the desktop reads FORJEN again.
fn refresh(hub_entity: &Entity<Hub>, st: &Settings, cx: &App) -> Card {
    ui::card("settings-refresh", cx).child(ui::card_title("Refresh", cx)).child(choice(
        Choice {
            id: "cadence",
            label: "Read again",
            options: &[(Cadence::Live, "Live"), (Cadence::Relaxed, "Relaxed"), (Cadence::Manual, "Manual")],
            current: st.cadence,
            hint: Some(match st.cadence {
                Cadence::Live => "Every 3 s here and 20 s for remotes, only for the screen shown and far less often in the background.",
                Cadence::Relaxed => "Five times slower than Live: for a laptop on battery or a slow remote.",
                Cadence::Manual => "Only when asked (⌘R).",
            }),
            set: |s, v| s.cadence = v,
        },
        hub_entity,
        cx,
    ))
}

/// The binary, what it offers, where operations are recorded, and `forjen doctor`.
fn diagnostics(hub_entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Card {
    let h_doc = hub_entity.clone();
    let doctor = &hub.doctor;
    ui::card("settings-3", cx)
        .child(
            h_flex().justify_between().child(ui::card_title("Diagnostics", cx)).child(
                Button::new("doctor", "forjen doctor")
                    .small()
                    .ghost()
                    .icon(IconName::RefreshCw)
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
fn session_operations(hub: &Hub, cx: &App) -> Card {
    ui::card("settings-4", cx)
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
                        .child(ui::body(a.title.clone(), cx).flex_1())
                        .child(ui::muted(fmt::ago(a.at, now()), cx)),
                )
                .when(!a.command.is_empty(), |this| this.child(ui::mono_muted(a.command.clone(), cx)))
        }))
}

/// Operations confirmed and sent that FORJEN never answered. A queue operation can be sent again under
/// the same id, after a new confirmation, while the intent is recent; one found in the queue's own record
/// was answered from it. A change in a repository or the lab that was interrupted is said, never resent.
fn unanswered(hub_entity: &Entity<Hub>, hub: &Hub, cx: &App) -> Card {
    let unanswered = hub.ops.unanswered();
    let recovered = &hub.ops.recovered;
    let now = now();
    ui::card("settings-5", cx)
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
                .child(ui::body(format!("{} · {} · {}", e.title, e.machine, fmt::short_id(&e.id)), cx).flex_1())
                .child(ui::muted(fmt::ago(e.at, now), cx))
                .map(|this| match plan {
                    // Shown and confirmed again like any operation; recorded before it is sent.
                    Some(plan) => this.child(
                        Button::new(SharedString::from(format!("resend-{}", e.id)), "Send again…")
                            .small()
                            .outline()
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

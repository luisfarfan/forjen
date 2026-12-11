//! The screens' vocabulary, drawn with PRISM UI: what a figure means (a tone), how a source is said
//! (fresh, stale, failed), and the few compositions the screens repeat. Nothing here chooses a colour, a
//! size or a radius: they are PRISM's tokens, so the visual language, light or dark, density and the
//! accessibility preferences reach every screen. A control PRISM lacks is added to PRISM, not drawn
//! here (docs/prism-upstream.md).

use std::time::{Duration, SystemTime};

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::run::{Outcome, Provenance, Run};
use forjen_desktop_core::overview::Level;
use forjen_desktop_core::source::{Freshness, Problem, Source};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{ActivePrism as _, Badge, Banner, Card, EmptyState, Icon, IconName, Status, Text, TextRole, ToHsla as _, Tone as Ink};

/// A tone the screens colour by: what a figure means, not a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Info,
    Muted,
}

impl Tone {
    /// PRISM's semantic status for this meaning.
    pub fn status(self) -> Status {
        match self {
            Tone::Good => Status::Success,
            Tone::Warn => Status::Warning,
            Tone::Bad => Status::Danger,
            Tone::Info => Status::Info,
            Tone::Muted => Status::Neutral,
        }
    }

    /// The tone of text that carries this meaning.
    pub fn ink(self) -> Ink {
        match self {
            Tone::Good => Ink::Success,
            Tone::Warn => Ink::Warning,
            Tone::Bad => Ink::Danger,
            Tone::Info => Ink::Accent,
            Tone::Muted => Ink::Secondary,
        }
    }
}

pub fn tone_color(tone: Tone, cx: &App) -> Hsla {
    tone.status().colors(cx).base.hsla()
}

pub fn level_tone(level: Level) -> Tone {
    match level {
        Level::Ok => Tone::Good,
        Level::Unknown => Tone::Muted,
        Level::Attention => Tone::Warn,
        Level::Critical => Tone::Bad,
    }
}

pub fn level_text(level: Level) -> &'static str {
    match level {
        Level::Ok => "Healthy",
        Level::Unknown => "Unknown",
        Level::Attention => "Needs attention",
        Level::Critical => "Critical",
    }
}

pub fn outcome_tone(outcome: Outcome) -> Tone {
    match outcome {
        Outcome::Passed | Outcome::Reused => Tone::Good,
        Outcome::Failed => Tone::Bad,
        Outcome::Stopped | Outcome::Unknown => Tone::Warn,
        Outcome::Active | Outcome::Waiting => Tone::Info,
        Outcome::NotRun => Tone::Muted,
    }
}

/// A small label with a meaning.
pub fn pill(text: impl Into<SharedString>, tone: Tone, _: &App) -> Badge {
    Badge::new(text).status(tone.status())
}

/// A dot and a word.
pub fn status(text: impl Into<SharedString>, tone: Tone, _: &App) -> Badge {
    Badge::new(text).status(tone.status()).dot()
}

pub fn run_state(run: &Run, cx: &App) -> Badge {
    let mut text = run.state_text().to_owned();
    // "cancelled · cancellation" says one thing twice; "code" means the check itself failed.
    let class = run.class_text().filter(|_| run.outcome() != Outcome::Passed).filter(|c| *c != "cancellation");
    if let Some(class) = class {
        text = format!("{text} · {}", if class == "code" { "by the check" } else { class });
    }
    pill(text, outcome_tone(run.outcome()), cx)
}

/// Supervised or observed: an observed run was not measured by FORJEN.
pub fn provenance(run: &Run, cx: &App) -> Badge {
    match run.provenance {
        Provenance::Supervised => pill("supervised", Tone::Muted, cx),
        Provenance::Observed => pill("observed", Tone::Info, cx),
        Provenance::Unknown => pill("unknown origin", Tone::Warn, cx),
    }
}

/// A content card. Its material is PRISM's for cards: never native glass under the Balanced policy,
/// because cards repeat.
pub fn card(id: impl Into<ElementId>, _: &App) -> Card {
    Card::new(id)
}

pub fn card_title(title: impl Into<SharedString>, _: &App) -> Text {
    Text::headline(title)
}

/// Text in PRISM's secondary ink, a div so a screen can still size or align it.
pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.callout;
    div().text_size(px(ty.size)).line_height(px(ty.line_height)).text_color(prism.colors().text_secondary.hsla()).child(text.into())
}

/// Small print: secondary ink at caption size.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.caption;
    div().text_size(px(ty.size)).line_height(px(ty.line_height)).text_color(prism.colors().text_secondary.hsla()).child(text.into())
}

/// An empty emphasised line to put children in (see [`strong`]).
pub fn strong_child(cx: &App) -> Div {
    let ty = cx.prism().tokens().typography.callout;
    div().text_size(px(ty.size)).line_height(px(ty.line_height)).font_weight(FontWeight::SEMIBOLD)
}

/// An empty line at body size to put children in.
pub fn body_child(cx: &App) -> Div {
    let ty = cx.prism().tokens().typography.callout;
    div().text_size(px(ty.size)).line_height(px(ty.line_height))
}

/// An empty line at the size of a heading inside a screen (a machine, a run, a project).
pub fn title_child(cx: &App) -> Div {
    let ty = cx.prism().tokens().typography.title3;
    div().text_size(px(ty.size)).line_height(px(ty.line_height)).font_weight(FontWeight::SEMIBOLD)
}

pub fn mono(text: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.mono;
    div().font_family(prism.mono_font()).text_size(px(ty.size)).line_height(px(ty.line_height)).child(text.into())
}

/// A figure with its label and a line of context; the figure takes the colour of what it means.
pub fn stat(label: &str, value: impl Into<SharedString>, hint: impl Into<SharedString>, tone: Tone, cx: &App) -> Card {
    stat_in("", label, value, hint, tone, cx)
}

/// A [`stat`] of one of several things on a screen (a machine): `scope` keeps its surface its own.
pub fn stat_in(scope: &str, label: &str, value: impl Into<SharedString>, hint: impl Into<SharedString>, tone: Tone, cx: &App) -> Card {
    let spacing = cx.prism().tokens().spacing;
    Card::new(SharedString::from(format!("stat-{scope}-{label}")))
        .padding(spacing.md)
        .gap(px(spacing.xxs))
        .min_w(px(150.))
        .flex_1()
        // Every figure of a row the same height, whatever its line of context.
        .self_stretch()
        .child(Text::new(label.to_owned()).role(TextRole::Footnote).tone(Ink::Secondary))
        .child(Text::new(value).role(TextRole::Title2).tone(if tone == Tone::Muted { Ink::Primary } else { tone.ink() }))
        .child(Text::caption(hint))
}

/// A bar for a share from 0 to 1, coloured by how full it is; unknown draws an empty track (the
/// caller says it is unknown). Drawn from PRISM's tokens rather than its `ProgressBar`, which animates
/// every change: live figures move a little on every snapshot, and each animation redraws the window
/// for its whole duration, under native glass too (docs/prism-upstream.md). Its value is in its label.
pub fn meter(id: impl Into<ElementId>, share: Option<f64>, label: Option<SharedString>, cx: &App) -> Stateful<Div> {
    let prism = cx.prism();
    let (c, t) = (prism.colors(), prism.tokens());
    let height = px(t.spacing.xxs + t.geometry.stroke);
    let track = div().relative().w_full().h(height).rounded(height / 2.).bg(c.control_pressed.hsla()).overflow_hidden();
    let track = match share.map(|s| s.clamp(0.0, 1.0)) {
        Some(s) => {
            let tone = if s > 0.9 {
                Tone::Bad
            } else if s > 0.75 {
                Tone::Warn
            } else {
                Tone::Good
            };
            track.child(div().absolute().left_0().top_0().bottom_0().w(relative(s as f32)).rounded(height / 2.).bg(tone_color(tone, cx)))
        }
        None => track,
    };
    div().id(id).flex().flex_col().gap(px(prism.tokens().spacing.xxs)).when_some(label, |this, l| this.child(muted(l, cx))).child(track)
}

/// A label and a value, side by side.
pub fn kv(label: impl Into<SharedString>, value: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.callout;
    h_row(cx)
        .justify_between()
        .text_size(px(ty.size))
        .line_height(px(ty.line_height))
        .child(div().flex_shrink_0().text_color(prism.colors().text_secondary.hsla()).child(label.into()))
        .child(div().min_w_0().text_right().truncate().child(value.into()))
}

fn age(at: SystemTime) -> String {
    let now = SystemTime::now();
    let secs = now.duration_since(at).unwrap_or_default().as_secs_f64();
    let epoch = now.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    fmt::ago(epoch - secs, epoch)
}

/// How old a source's value is, in a word.
pub fn freshness<T>(source: &Source<T>, max_age: Duration, cx: &App) -> Badge {
    let (text, tone) = match (source.freshness(SystemTime::now(), max_age), source.at()) {
        (Freshness::Fresh, Some(at)) => (format!("Updated {}", age(at)), Tone::Good),
        (Freshness::Old, Some(at)) => (format!("Updated {}", age(at)), Tone::Warn),
        (Freshness::Stale, Some(at)) => (format!("Stale: last good {}", age(at)), Tone::Warn),
        _ if source.is_loading() => ("Reading…".to_owned(), Tone::Info),
        _ => ("No data".to_owned(), Tone::Muted),
    };
    status(text, tone, cx)
}

/// A machine's state in a word, from its last snapshot: the same judgement as `freshness`, short enough
/// for the status bar. A machine that never answered is said as such, never as healthy.
pub fn machine_state<T>(name: &str, source: &Source<T>, max_age: Duration, cx: &App) -> Badge {
    let tone = match (source, source.freshness(SystemTime::now(), max_age)) {
        (Source::Failed(_), _) => Tone::Bad,
        (_, Freshness::Fresh) => Tone::Good,
        (_, Freshness::Old | Freshness::Stale) => Tone::Warn,
        _ => Tone::Muted,
    };
    status(name.to_owned(), tone, cx)
}

/// An empty state: what is missing and what to do about it.
pub fn empty(icon: IconName, title: impl Into<SharedString>, body: impl Into<SharedString>, _: &App) -> EmptyState {
    EmptyState::new(icon, title).message(body)
}

/// Why a source has nothing to show.
pub fn problem(problem: &Problem, _: &App) -> Banner {
    let (title, tone) = match problem {
        Problem::Unsupported { .. } => ("Not available with the installed FORJEN", Tone::Info),
        Problem::Unreachable(_) => ("FORJEN did not answer", Tone::Bad),
        Problem::Unreadable(_) => ("The answer could not be read", Tone::Bad),
        Problem::Refused { .. } => ("FORJEN refused", Tone::Warn),
    };
    Banner::new(tone.status(), title).message(problem.message())
}

/// A line while a source is read for the first time.
pub fn reading(cx: &App) -> Div {
    h_row(cx).child(prism_ui::prelude::Spinner::new()).child(muted("Reading…", cx))
}

/// Renders a source: its problem, a loading line, or the value through `body`.
pub fn source<T>(source: &Source<T>, cx: &App, body: impl FnOnce(&T) -> AnyElement) -> AnyElement {
    match source {
        Source::Ready(r) => body(&r.value),
        Source::Stale { last, problem: p } => stack(cx).child(problem(p, cx)).child(body(&last.value)).into_any_element(),
        Source::Failed(p) => problem(p, cx).into_any_element(),
        Source::Loading => reading(cx).into_any_element(),
        Source::Idle => muted("Not read yet.", cx).into_any_element(),
    }
}

/// The heading of a screen.
pub fn header(title: &str, subtitle: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(cx.prism().tokens().spacing.xxs))
        .child(Text::title(title.to_owned()))
        .child(Text::secondary(subtitle).role(TextRole::Callout))
}

/// A section title inside a screen.
pub fn section(title: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.caption;
    div()
        .pt(px(prism.tokens().spacing.xs))
        .text_size(px(ty.size))
        .line_height(px(ty.line_height))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(prism.colors().text_tertiary.hsla())
        .child(title.into().to_uppercase())
}

/// A line that says what is not known, never hidden.
pub fn unknowns(list: &[String], cx: &App) -> Option<Div> {
    (!list.is_empty()).then(|| {
        let tertiary = cx.prism().colors().text_tertiary;
        div().flex().flex_col().gap(px(cx.prism().tokens().spacing.xxs)).child(section("Not known", cx)).children(list.iter().map(|u| {
            h_row(cx).items_start().child(Icon::new(IconName::Info).size(14.).color(tertiary)).child(muted(u.clone(), cx).flex_1().min_w_0())
        }))
    })
}

/// A capability the engine does not offer yet, said plainly.
pub fn pending(title: &str, body: &str, _: &App) -> Banner {
    Banner::new(Status::Neutral, title.to_owned()).message(body.to_owned())
}

/// A command a person runs at a terminal (an approval that must be theirs).
pub fn terminal_command(command: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let (c, t) = (prism.colors(), prism.tokens());
    h_row(cx)
        .px(px(t.spacing.sm))
        .py(px(t.spacing.xs))
        .rounded(px(t.geometry.radius_sm))
        .bg(c.code_background.hsla())
        .child(Icon::new(IconName::SquareTerminal).size(14.).color(c.text_tertiary))
        .child(mono(command, cx))
}

/// Mono text in secondary ink: ids, paths, commands quoted in passing.
pub fn mono_muted(text: impl Into<SharedString>, cx: &App) -> Div {
    mono(text, cx).text_color(cx.prism().colors().text_secondary.hsla())
}

/// PRISM's radius for a row or a small block.
pub fn radius(cx: &App) -> Pixels {
    px(cx.prism().tokens().geometry.radius_sm)
}

/// The background of code, logs and quoted output.
pub fn code_fill(cx: &App) -> Hsla {
    cx.prism().colors().code_background.hsla()
}

/// A control with a tooltip. PRISM's buttons have none yet (docs/prism-upstream.md); GPUI Kit's tooltip,
/// themed by PRISM, is attached around them.
pub fn tip(id: &'static str, text: &'static str, child: impl IntoElement) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("tip-{id}")))
        .tooltip(move |window, cx| prism_ui::components::kit::Tooltip::new(text).build(window, cx))
        .child(child)
}

/// A column of blocks at PRISM's standard gap.
pub fn stack(cx: &App) -> Div {
    div().flex().flex_col().gap(px(cx.prism().tokens().spacing.md))
}

/// A row of inline items at PRISM's small gap, centred.
pub fn h_row(cx: &App) -> Div {
    div().flex().flex_row().items_center().gap(px(cx.prism().tokens().spacing.xs))
}

/// The body of a screen: its padding and the space between its blocks, from PRISM's density.
pub fn screen(cx: &App) -> Div {
    let s = cx.prism().tokens().spacing;
    div().flex().flex_col().gap(px(s.xl)).p(px(s.xxl))
}

/// What a hover over a row lights it with.
pub fn hover_fill(cx: &App) -> Hsla {
    cx.prism().colors().hover_layer.hsla()
}

/// The background of a row that is selected.
pub fn selected_fill(cx: &App) -> Hsla {
    cx.prism().colors().selection.hsla()
}

/// Lines that separate.
pub fn separator_color(cx: &App) -> Hsla {
    cx.prism().colors().separator.hsla()
}

/// A column of a [`table`]: its heading, and a fixed width in points or `None` for the one that takes
/// the rest. Numbers are right-aligned.
#[derive(Clone, Copy)]
pub struct Column {
    pub title: &'static str,
    pub width: Option<f32>,
    pub numeric: bool,
}

impl Column {
    pub const fn text(title: &'static str) -> Self {
        Column { title, width: None, numeric: false }
    }
    pub const fn fixed(title: &'static str, width: f32) -> Self {
        Column { title, width: Some(width), numeric: false }
    }
    pub const fn number(title: &'static str, width: f32) -> Self {
        Column { title, width: Some(width), numeric: true }
    }
}

fn cell(c: Column, child: AnyElement) -> Div {
    let d = div().min_w_0().overflow_hidden();
    let d = match c.width {
        Some(w) => d.w(px(w)).flex_shrink_0(),
        None => d.flex_1(),
    };
    if c.numeric { d.flex().justify_end().child(child) } else { d.child(child) }
}

/// A dense table on a card: a heading row and rows separated by hairlines, every colour, size and gap
/// from PRISM's tokens. For lists a person compares across, where cards or badges would only repeat.
pub fn table(id: impl Into<ElementId>, columns: &[Column], rows: Vec<Vec<AnyElement>>, cx: &App) -> Card {
    let prism = cx.prism();
    let t = prism.tokens();
    let (sep, ty) = (separator_color(cx), t.typography.footnote);
    let head = div()
        .flex()
        .gap(px(t.spacing.md))
        .px(px(t.spacing.lg))
        .py(px(t.spacing.xs))
        .text_size(px(ty.size))
        .text_color(prism.colors().text_secondary.hsla())
        .children(columns.iter().map(|c| cell(*c, c.title.into_any_element())));
    let body = rows.into_iter().map(|cells| {
        div()
            .flex()
            .gap(px(t.spacing.md))
            .px(px(t.spacing.lg))
            .py(px(t.spacing.xs))
            .items_center()
            .border_t_1()
            .border_color(sep)
            .children(columns.iter().copied().zip(cells).map(|(c, e)| cell(c, e)))
    });
    card(id, cx).gap_0().p_0().child(head).children(body)
}

//! The screens' vocabulary, drawn with PRISM UI: what a figure means (a tone), how a source is said
//! (fresh, stale, failed), and the few compositions the screens repeat. Nothing here chooses a colour, a
//! size or a radius: they are PRISM's tokens, so the visual language, light or dark, density and the
//! accessibility preferences reach every screen. A control PRISM lacks is added to PRISM, not drawn
//! here (docs/prism-upstream.md).

use forjen_desktop_core::i18n::tr;
use forjen_desktop_core::trf;
use std::time::{Duration, SystemTime};

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::run::{Outcome, Run};
use forjen_desktop_core::overview::Level;
use forjen_desktop_core::source::{Freshness, Problem, Source};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use prism_ui::prelude::{
    ActivePrism as _, Badge, Banner, Button, Card, ControlSize, EmptyState, Icon, IconName, ProgressBar, SegmentedControl, Status, Table,
    TableColumn, Text, TextRole, ToHsla as _, Tone as Ink, audited_text, code_spans, control_sized,
};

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

pub fn outcome_tone(outcome: Outcome) -> Tone {
    match outcome {
        Outcome::Passed | Outcome::Reused => Tone::Good,
        Outcome::Failed => Tone::Bad,
        Outcome::Stopped | Outcome::Unknown => Tone::Warn,
        Outcome::Active => Tone::Info,
        // In a queue nothing happens yet: told from what runs without reading it.
        Outcome::Waiting | Outcome::NotRun => Tone::Muted,
    }
}

/// A small label with a meaning.
pub fn pill(text: impl Into<SharedString>, tone: Tone, _: &App) -> Badge {
    Badge::new(text).status(tone.status())
}

/// A dot and a word.
pub fn status(text: impl Into<SharedString>, tone: Tone, _: &App) -> Badge {
    Badge::new(text).status(tone.status()).plain()
}

pub fn run_state(run: &Run, cx: &App) -> Badge {
    let mut text = run.state_words().to_owned();
    // "cancelled · cancellation" says one thing twice; "code" means the check itself failed.
    let class = run.class_words().filter(|_| run.outcome() != Outcome::Passed && run.class_text() != Some("cancellation"));
    if let Some(class) = class {
        text = format!("{text} · {class}");
    }
    pill(text, outcome_tone(run.outcome()), cx)
}

/// A run's state in a table, where most passed: a mark and a word, coloured only when it did not.
pub fn run_cell(run: &Run, cx: &App) -> Div {
    let outcome = run.outcome();
    let (icon, tone) = match outcome {
        Outcome::Passed | Outcome::Reused => (IconName::CircleCheck, Tone::Good),
        Outcome::Failed => (IconName::CircleX, Tone::Bad),
        Outcome::Stopped | Outcome::Unknown => (IconName::CircleMinus, Tone::Warn),
        Outcome::Active => (IconName::LoaderCircle, Tone::Info),
        Outcome::Waiting => (IconName::Clock, Tone::Info),
        Outcome::NotRun => (IconName::CircleMinus, Tone::Muted),
    };
    let quiet = matches!(outcome, Outcome::Passed | Outcome::Reused | Outcome::NotRun);
    h_row(cx)
        .child(Icon::new(icon).size(14.).tone(tone.ink()))
        .child(Text::new(run.state_words().to_owned()).role(TextRole::Callout).tone(if quiet { Ink::Secondary } else { tone.ink() }))
}

/// The id of what marks the edges of a card. It draws nothing and takes no clicks.
const CARD_EDGE: &str = "card-edge";

/// A content card. Its material is PRISM's for cards: never native glass under the Balanced policy,
/// because cards repeat.
pub fn card(id: impl Into<ElementId>, _: &App) -> Card {
    // A card does not clip: where it ends is marked for the visual suite, which fails on a control past it.
    Card::new(id).child(div().id(CARD_EDGE).test_support().absolute().inset_0())
}

pub fn card_title(title: impl Into<SharedString>, _: &App) -> Text {
    Text::headline(title)
}

/// Words of FORJEN's, which quote commands between backticks: shown as code.
fn prose(el: Div, text: impl Into<SharedString>, cx: &App) -> Div {
    let text = text.into();
    if text.contains('`') { el.child(code_spans(&text, cx)) } else { audited_text(el, text) }
}

/// Text in PRISM's secondary ink, a div so a screen can still size or align it.
pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.callout;
    prose(div().text_size(px(ty.size)).line_height(px(ty.line_height)).text_color(prism.colors().text_secondary.hsla()), text, cx)
}

/// Small print: secondary ink at caption size.
pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.caption;
    prose(div().text_size(px(ty.size)).line_height(px(ty.line_height)).text_color(prism.colors().text_secondary.hsla()), text, cx)
}

/// Body text, a div so a screen can still size or align it.
pub fn body(text: impl Into<SharedString>, cx: &App) -> Div {
    prose(body_child(cx), text, cx)
}

/// Emphasised text at body size.
pub fn strong(text: impl Into<SharedString>, cx: &App) -> Div {
    audited_text(strong_child(cx), text)
}

/// A title someone else wrote (a summary, a name), in a row: as many lines as it needs, so that it never
/// pushes out what the row says beside it.
pub fn title(text: impl Into<SharedString>, cx: &App) -> Div {
    strong(text, cx).min_w_0()
}

/// An empty emphasised line to put children in.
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
    audited_text(div().font_family(prism.mono_font()).text_size(px(ty.size)).line_height(px(ty.line_height)), text)
}

/// A figure with its label and a line of context, in a row of [`figures`]. The figure takes a colour
/// only when it asks for something: a good count is as it should be, so it is not news.
pub fn stat(label: &str, value: impl Into<SharedString>, hint: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let spacing = cx.prism().tokens().spacing;
    let ink = match tone {
        Tone::Warn | Tone::Bad => tone.ink(),
        _ => Ink::Primary,
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(124.))
        .gap(px(spacing.xxs))
        .child(Text::new(label.to_owned()).role(TextRole::Footnote).tone(Ink::Secondary))
        .child(Text::new(value).role(TextRole::Title2).tone(ink))
        .child(Text::caption(hint).tone(Ink::Tertiary))
}

/// A text field as tall as the small controls beside it.
pub fn field(state: &Entity<InputState>, cx: &App) -> Input {
    control_sized(Input::new(state).small(), ControlSize::Small, cx)
}

/// One of a few, all in view: PRISM's segmented control over the values themselves.
pub fn choose<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &str)],
    current: T,
    set: impl Fn(T, &mut Window, &mut App) + 'static,
) -> SegmentedControl {
    let values: Vec<T> = options.iter().map(|(v, _)| *v).collect();
    SegmentedControl::new(id)
        .size(ControlSize::Small)
        .options(options.iter().map(|(_, label)| (*label).to_owned()))
        .selected(values.iter().position(|v| *v == current).unwrap_or(0))
        .on_select(move |i, window, cx| {
            if let Some(value) = values.get(i) {
                set(*value, window, cx);
            }
        })
}

/// The figures that open a screen: one calm row on the page itself, not a box for each.
pub fn figures(cx: &App) -> Div {
    let spacing = cx.prism().tokens().spacing;
    div().flex().flex_wrap().items_start().gap_x(px(spacing.xl)).gap_y(px(spacing.lg)).py(px(spacing.xs))
}

/// A bar for a share from 0 to 1, coloured by how full it is; unknown draws an empty track (the
/// caller says it is unknown). It does not animate: live figures move a little on every snapshot, and
/// each animation would redraw the window for its whole duration.
pub fn meter(id: impl Into<ElementId>, share: Option<f64>, label: Option<SharedString>, _: &App) -> ProgressBar {
    let full = share.unwrap_or(0.0).clamp(0.0, 1.0);
    let tone = match full {
        f if f > 0.9 => Tone::Bad,
        f if f > 0.75 => Tone::Warn,
        _ => Tone::Good,
    };
    ProgressBar::new(id, full as f32).status(tone.status()).animate(false).when_some(label, ProgressBar::label)
}

/// Counts as parts of one bar, in the order given; a part of zero is not drawn. The words beside it say
/// what each is: the bar only shows how they compare.
pub fn segments(parts: &[(usize, Hsla)], cx: &App) -> Div {
    let total = parts.iter().map(|(n, _)| n).sum::<usize>().max(1) as f32;
    let radius = radius(cx);
    div().flex().w_full().h(px(8.)).gap(px(2.)).children(
        parts
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(move |(n, color)| div().h_full().w(relative(*n as f32 / total)).min_w(px(4.)).rounded(radius).bg(*color)),
    )
}

/// A label and its value, read as a pair: the values of a list share one edge next to the labels, however
/// wide the screen is.
pub fn kv(label: impl Into<SharedString>, value: impl Into<SharedString>, cx: &App) -> Div {
    let prism = cx.prism();
    let ty = prism.tokens().typography.callout;
    div()
        .flex()
        .items_start()
        .gap(px(prism.tokens().spacing.md))
        .text_size(px(ty.size))
        .line_height(px(ty.line_height))
        .child(
            div()
                .w(relative(0.36))
                .max_w(px(200.))
                .flex_shrink_0()
                .child(audited_text(div().text_color(prism.colors().text_secondary.hsla()), label)),
        )
        .child(audited_text(div().flex_1().min_w_0(), value))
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
        // As it should be: said quietly.
        (Freshness::Fresh, Some(at)) => (trf!("Updated {when}", when = age(at)), Tone::Muted),
        (Freshness::Old, Some(at)) => (trf!("Updated {when}", when = age(at)), Tone::Warn),
        (Freshness::Stale, Some(at)) => (trf!("Stale: last good {when}", when = age(at)), Tone::Warn),
        _ if source.is_loading() => (tr("Reading…").to_owned(), Tone::Info),
        _ => (tr("No data").to_owned(), Tone::Muted),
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
        Problem::Unsupported { .. } => (tr("Not available with the installed FORJEN"), Tone::Info),
        Problem::Unreachable(_) => (tr("FORJEN did not answer"), Tone::Bad),
        Problem::Unreadable(_) => (tr("The answer could not be read"), Tone::Bad),
        Problem::Refused { .. } => (tr("FORJEN refused"), Tone::Warn),
    };
    Banner::new(tone.status(), title).message(problem.message())
}

/// A line while a source is read for the first time.
pub fn reading(cx: &App) -> Div {
    h_row(cx).child(prism_ui::prelude::Spinner::new()).child(muted(tr("Reading…"), cx))
}

/// Renders a source: its problem, a loading line, or the value through `body`.
pub fn source<T>(source: &Source<T>, cx: &App, body: impl FnOnce(&T) -> AnyElement) -> AnyElement {
    match source {
        Source::Ready(r) => body(&r.value),
        Source::Stale { last, problem: p } => stack(cx).child(problem(p, cx)).child(body(&last.value)).into_any_element(),
        Source::Failed(p) => problem(p, cx).into_any_element(),
        Source::Loading => reading(cx).into_any_element(),
        Source::Idle => muted(tr("Not read yet."), cx).into_any_element(),
    }
}

/// What a screen answers, in a line or two under the window's title, which already names the screen.
pub fn lead(text: impl Into<SharedString>, _: &App) -> Div {
    div().min_w_0().max_w(px(720.)).child(Text::secondary(text).role(TextRole::Callout).code_spans())
}

/// A section title inside a screen: nearer to what it names than to what came before it.
pub fn section(title: impl Into<SharedString>, cx: &App) -> Div {
    div().pt(px(cx.prism().tokens().spacing.md)).child(Text::headline(title))
}

/// A line that says what is not known, never hidden.
pub fn unknowns(list: &[String], cx: &App) -> Option<Div> {
    (!list.is_empty()).then(|| {
        let tertiary = cx.prism().colors().text_tertiary;
        div().flex().flex_col().gap(px(cx.prism().tokens().spacing.xxs)).child(section(tr("Not known"), cx)).children(list.iter().map(|u| {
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

/// A command to run at a terminal, whole however narrow its place is, and a button that copies it.
pub fn command(id: impl Into<ElementId>, text: String, cx: &App) -> Div {
    let t = cx.prism().tokens();
    let copied = text.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(t.spacing.xs))
        .child(
            div().flex().flex_col().p(px(t.spacing.sm)).rounded(radius(cx)).bg(code_fill(cx)).children(text.lines().map(|l| mono(l.to_owned(), cx))),
        )
        .child(
            div().flex().child(
                Button::new(id, tr("Copy"))
                    .small()
                    .outline()
                    .icon(IconName::Copy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))),
            ),
        )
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

/// A column of blocks at PRISM's standard gap.
pub fn stack(cx: &App) -> Div {
    div().flex().flex_col().gap(px(cx.prism().tokens().spacing.md))
}

/// A row of inline items at PRISM's small gap, centred.
pub fn h_row(cx: &App) -> Div {
    div().flex().flex_row().items_center().gap(px(cx.prism().tokens().spacing.xs))
}

/// The body of a screen: its padding and the space between its blocks, from PRISM's density. It stops
/// growing where a line would be too long to read.
pub fn screen(cx: &App) -> Div {
    let s = cx.prism().tokens().spacing;
    div().flex().flex_col().w_full().max_w(px(1180.)).mx_auto().gap(px(s.md)).px(px(s.xxl)).pt(px(s.md)).pb(px(s.xxl))
}

/// What a hover over a row lights it with.
pub fn hover_fill(cx: &App) -> Hsla {
    cx.prism().colors().hover_layer.hsla()
}

/// The background of a row that is selected.
pub fn selected_fill(cx: &App) -> Hsla {
    cx.prism().colors().selected.hsla()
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
    pub optional: bool,
}

impl Column {
    pub const fn text(title: &'static str) -> Self {
        Column { title, width: None, numeric: false, optional: false }
    }
    pub const fn fixed(title: &'static str, width: f32) -> Self {
        Column { title, width: Some(width), numeric: false, optional: false }
    }
    /// Leaves a table too narrow for every column; the last one goes first.
    pub const fn optional(mut self) -> Self {
        self.optional = true;
        self
    }
    pub const fn number(title: &'static str, width: f32) -> Self {
        Column { title, width: Some(width), numeric: true, optional: false }
    }
}

/// A dense table: a heading row and rows separated by hairlines. For lists a person compares across,
/// where cards or badges would only repeat.
pub fn table(id: impl Into<SharedString>, columns: &[Column], rows: Vec<Vec<AnyElement>>, cx: &App) -> Card {
    let id: SharedString = id.into();
    let columns = columns.iter().map(|c| {
        let column = TableColumn::new(tr(c.title));
        let column = match c.width {
            Some(width) => column.width(width),
            None => column.grow(1.),
        };
        let column = if c.optional { column.optional() } else { column };
        if c.numeric { column.trailing() } else { column }
    });
    let table = columns.fold(Table::new(SharedString::from(format!("{id}-table")), id.clone()), Table::column);
    card(id, cx).padding(cx.prism().tokens().spacing.xs).child(table.rows(rows))
}

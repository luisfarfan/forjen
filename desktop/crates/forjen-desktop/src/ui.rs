//! The desktop's own building blocks on top of GPUI Kit: cards, figures, states of a source. Colours come
//! from the theme only, so light and dark stay consistent.

use std::time::{Duration, SystemTime};

use forjen_desktop_core::fmt;
use forjen_desktop_core::model::run::{Outcome, Provenance, Run};
use forjen_desktop_core::overview::Level;
use forjen_desktop_core::source::{Freshness, Problem, Source};
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

/// A tone the screens colour by: what a figure means, not a colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Good,
    Warn,
    Bad,
    Info,
    Muted,
}

pub fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Good => theme.green,
        Tone::Warn => theme.yellow,
        Tone::Bad => theme.red,
        Tone::Info => theme.blue,
        Tone::Muted => theme.muted_foreground,
    }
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

/// A small rounded label.
pub fn pill(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let color = tone_color(tone, cx);
    div().px_2().py(px(1.)).rounded_full().text_xs().text_color(color).bg(color.opacity(0.12)).child(text.into())
}

/// A dot and a word.
pub fn status(text: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let color = tone_color(tone, cx);
    h_flex().gap_1p5().items_center().child(div().size_2().rounded_full().bg(color)).child(div().text_sm().child(text.into()))
}

pub fn run_state(run: &Run, cx: &App) -> Div {
    let mut text = run.state_text().to_owned();
    if let Some(class) = run.class_text().filter(|_| run.outcome() != Outcome::Passed) {
        text = format!("{text} · {class}");
    }
    pill(text, outcome_tone(run.outcome()), cx)
}

/// Supervised or observed: an observed run was not measured by FORJEN.
pub fn provenance(run: &Run, cx: &App) -> Div {
    match run.provenance {
        Provenance::Supervised => pill("supervised", Tone::Muted, cx),
        Provenance::Observed => pill("observed", Tone::Info, cx),
        Provenance::Unknown => pill("unknown origin", Tone::Warn, cx),
    }
}

pub fn card(cx: &App) -> Div {
    v_flex().gap_3().p_4().rounded(cx.theme().radius_lg).border_1().border_color(cx.theme().border).bg(cx.theme().background)
}

pub fn card_title(title: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().font_semibold().text_color(cx.theme().foreground).child(title.into())
}

pub fn muted(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into())
}

pub fn mono(text: impl Into<SharedString>, cx: &App) -> Div {
    div().font_family(cx.theme().mono_font_family.clone()).text_xs().child(text.into())
}

/// A figure with its label and a line of context.
pub fn stat(label: &str, value: impl Into<SharedString>, hint: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    card(cx)
        .gap_1()
        .min_w(px(150.))
        .flex_1()
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(label.to_owned()))
        .child(
            div()
                .text_2xl()
                .font_semibold()
                .text_color(if tone == Tone::Muted { cx.theme().foreground } else { tone_color(tone, cx) })
                .child(value.into()),
        )
        .child(div().text_xs().text_color(cx.theme().muted_foreground).child(hint.into()))
}

/// A horizontal bar for a share from 0 to 1; unknown draws an empty track and says so.
pub fn meter(share: Option<f64>, cx: &App) -> Div {
    let track = div().h(px(6.)).w_full().rounded_full().bg(cx.theme().muted);
    match share {
        Some(s) => {
            let s = s.clamp(0.0, 1.0);
            let tone = if s > 0.9 {
                Tone::Bad
            } else if s > 0.75 {
                Tone::Warn
            } else {
                Tone::Good
            };
            track.child(div().h_full().rounded_full().bg(tone_color(tone, cx)).w(relative(s as f32)))
        }
        None => track,
    }
}

/// A label and a value, side by side.
pub fn kv(label: impl Into<SharedString>, value: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .gap_3()
        .justify_between()
        .child(div().flex_shrink_0().text_sm().text_color(cx.theme().muted_foreground).child(label.into()))
        .child(div().min_w_0().text_sm().text_right().truncate().child(value.into()))
}

fn age(at: SystemTime) -> String {
    let now = SystemTime::now();
    let secs = now.duration_since(at).unwrap_or_default().as_secs_f64();
    let epoch = now.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
    fmt::ago(epoch - secs, epoch)
}

/// How old a source's value is, in a word.
pub fn freshness<T>(source: &Source<T>, max_age: Duration, cx: &App) -> Div {
    let (text, tone) = match (source.freshness(SystemTime::now(), max_age), source.at()) {
        (Freshness::Fresh, Some(at)) => (format!("Updated {}", age(at)), Tone::Good),
        (Freshness::Old, Some(at)) => (format!("Updated {}", age(at)), Tone::Warn),
        (Freshness::Stale, Some(at)) => (format!("Stale: last good {}", age(at)), Tone::Warn),
        _ if source.is_loading() => ("Reading…".to_owned(), Tone::Info),
        _ => ("No data".to_owned(), Tone::Muted),
    };
    status(text, tone, cx)
}

/// An empty state: what is missing and what to do about it.
pub fn empty(icon: IconName, title: impl Into<SharedString>, body: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .items_center()
        .justify_center()
        .gap_2()
        .py_10()
        .px_6()
        .child(Icon::new(icon).large().text_color(cx.theme().muted_foreground))
        .child(div().text_base().font_semibold().child(title.into()))
        .child(div().text_sm().text_center().max_w(px(520.)).text_color(cx.theme().muted_foreground).child(body.into()))
}

/// Why a source has nothing to show.
pub fn problem(problem: &Problem, cx: &App) -> Div {
    let (icon, title, tone) = match problem {
        Problem::Unsupported { .. } => (IconName::Info, "Not available with the installed FORJEN", Tone::Info),
        Problem::Unreachable(_) => (IconName::CircleX, "FORJEN did not answer", Tone::Bad),
        Problem::Unreadable(_) => (IconName::TriangleAlert, "The answer could not be read", Tone::Bad),
        Problem::Refused { .. } => (IconName::CircleAlert, "FORJEN refused", Tone::Warn),
    };
    let color = tone_color(tone, cx);
    h_flex()
        .gap_3()
        .items_start()
        .p_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(color.opacity(0.4))
        .bg(color.opacity(0.06))
        .child(Icon::new(icon).text_color(color))
        .child(v_flex().gap_1().flex_1().child(div().text_sm().font_semibold().child(title)).child(muted(problem.message(), cx)))
}

/// Renders a source: its problem, a loading line, or the value through `body`.
pub fn source<T>(source: &Source<T>, cx: &App, body: impl FnOnce(&T) -> AnyElement) -> AnyElement {
    match source {
        Source::Ready(r) => body(&r.value),
        Source::Stale { last, problem: p } => v_flex().gap_3().child(problem(p, cx)).child(body(&last.value)).into_any_element(),
        Source::Failed(p) => problem(p, cx).into_any_element(),
        Source::Loading => muted("Reading…", cx).into_any_element(),
        Source::Idle => muted("Not read yet.", cx).into_any_element(),
    }
}

/// The heading of a screen.
pub fn header(title: &str, subtitle: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .child(div().text_xl().font_semibold().child(title.to_owned()))
        .child(div().text_sm().text_color(cx.theme().muted_foreground).child(subtitle.into()))
}

/// A section title inside a screen.
pub fn section(title: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().font_semibold().text_color(cx.theme().muted_foreground).pt_2().child(title.into().to_uppercase())
}

/// A line that says what is not known, never hidden.
pub fn unknowns(list: &[String], cx: &App) -> Option<Div> {
    (!list.is_empty()).then(|| {
        v_flex().gap_1().child(section("Not known", cx)).children(
            list.iter().map(|u| {
                h_flex().gap_2().child(Icon::new(IconName::Info).small().text_color(cx.theme().muted_foreground)).child(muted(u.clone(), cx))
            }),
        )
    })
}

/// A capability the engine does not offer yet, said plainly.
pub fn pending(title: &str, body: &str, cx: &App) -> Div {
    h_flex()
        .gap_3()
        .p_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_dashed()
        .border_color(cx.theme().border)
        .child(Icon::new(IconName::Frame).text_color(cx.theme().muted_foreground))
        .child(v_flex().flex_1().min_w_0().gap_0p5().child(div().text_sm().font_semibold().child(title.to_owned())).child(muted(body.to_owned(), cx)))
}

/// A command a person runs at a terminal (an approval that must be theirs).
pub fn terminal_command(command: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .child(Icon::new(IconName::SquareTerminal).small().text_color(cx.theme().muted_foreground))
        .child(mono(command, cx))
}

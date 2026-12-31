//! The desktop's two languages. English is the source: the text in the code is the key, and `es/` says
//! each one in Spanish (words: `desktop/docs/glossary.md`). A text without a translation shows its
//! English, and the test below fails until it has one. What FORJEN prints (reasons, rule and check names,
//! log lines), commands, paths, branches and JSON keys are never passed through here.
//!
//! - [`tr`] for fixed words, [`trf!`](crate::trf) for a sentence with values (`{name}`, placed where each
//!   language wants it), [`trn`] for a count (`{n}`).
//! - [`later`] marks a text kept in a constant and translated where it is shown.

mod es;
#[cfg(test)]
mod tests;

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::fmt;
use crate::settings::Language;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    English,
    Spanish,
}

impl Lang {
    /// The locale a widget library is told.
    pub fn code(self) -> &'static str {
        match self {
            Lang::English => "en",
            Lang::Spanish => "es",
        }
    }
}

/// The window's language: one per process, set only by the appearance.
static SPANISH: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own language, so that tests run side by side.
    static OWN: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language texts are said in now.
pub fn lang() -> Lang {
    OWN.get().unwrap_or(if SPANISH.load(Ordering::Relaxed) { Lang::Spanish } else { Lang::English })
}

pub fn set(lang: Lang) {
    if OWN.get().is_some() {
        OWN.set(Some(lang));
    } else {
        SPANISH.store(lang == Lang::Spanish, Ordering::Relaxed);
    }
}

/// From here on this thread has a language of its own, English until [`set`], and takes the system's
/// to be English: what a test sees does not depend on the machine that runs it.
pub fn isolate() {
    OWN.set(Some(Lang::English));
}

/// The language a choice in Settings means. "System" is the first language the person asked macOS for
/// (elsewhere, the locale of the environment), read once.
pub fn resolve(choice: Language) -> Lang {
    static SYSTEM: LazyLock<Lang> = LazyLock::new(|| of_locale(&system_locale()));
    match choice {
        Language::English => Lang::English,
        Language::Spanish => Lang::Spanish,
        Language::System if OWN.get().is_some() => Lang::English,
        Language::System => *SYSTEM,
    }
}

fn system_locale() -> String {
    // An app opened from the Finder has no LANG: the person's languages are in the global defaults.
    if cfg!(target_os = "macos")
        && let Ok(out) = std::process::Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLanguages"]).output()
        && let Some(first) = first_language(&String::from_utf8_lossy(&out.stdout))
    {
        return first;
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or_default()
}

/// The first entry of the list `defaults` prints: `(\n    "es-PE",\n    "en-US"\n)`.
fn first_language(list: &str) -> Option<String> {
    let first = list.lines().map(|l| l.trim().trim_end_matches(',').trim_matches('"')).find(|l| !l.is_empty() && *l != "(" && *l != ")")?;
    Some(first.to_owned())
}

fn of_locale(locale: &str) -> Lang {
    let primary = locale.split(['-', '_', '.']).next().unwrap_or_default();
    if primary.eq_ignore_ascii_case("es") { Lang::Spanish } else { Lang::English }
}

static SPANISH_TEXTS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| es::TABLES.iter().flat_map(|t| t.iter().copied()).collect());

/// `english` in the window's language.
pub fn tr(english: &'static str) -> &'static str {
    match lang() {
        Lang::English => english,
        Lang::Spanish => SPANISH_TEXTS.get(english).copied().unwrap_or(english),
    }
}

/// `english` in Spanish whatever the window's language: for what is found in either language.
pub fn spanish(english: &'static str) -> &'static str {
    SPANISH_TEXTS.get(english).copied().unwrap_or(english)
}

/// Marks a text that is kept and translated later with [`tr`], so the test knows of it.
pub const fn later(english: &'static str) -> &'static str {
    english
}

/// Puts each value where its `{name}` is. A value is never read for more names; an unknown name stays.
pub fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let found = rest.find('}').and_then(|close| values.iter().find(|(n, _)| *n == &rest[1..close]).map(|(_, v)| (close, v)));
        match found {
            Some((close, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[close + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// A count in words: `trn(n, "{n} run", "{n} runs")`. Both languages have these two forms.
pub fn trn(n: usize, one: &'static str, other: &'static str) -> String {
    fill(tr(if n == 1 { one } else { other }), &[("n", &fmt::count(n as u64))])
}

/// A sentence with values: `trf!("{a} of {b}", a = shown, b = held)`.
#[macro_export]
macro_rules! trf {
    ($english:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($english), &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+])
    };
}

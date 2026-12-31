//! The state of each thing the desktop shows: when it was read, whether that is still recent, and why
//! not. A value that was never read is never shown as zero.

use crate::trf;
use std::time::{Duration, SystemTime};

/// Why a source has no current value.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    /// `forjen` could not be run, or did not answer in time.
    Unreachable(String),
    /// It answered with something that is not the document (or a newer one).
    Unreadable(String),
    /// It answered "no" (an exit code other than the ones that carry the document).
    Refused { code: Option<i32>, message: String },
    /// The installed binary does not offer this (it lacks the schema). `needs` says what would.
    Unsupported { needs: String },
}

impl Problem {
    pub fn message(&self) -> String {
        match self {
            Problem::Unreachable(m) | Problem::Unreadable(m) => m.clone(),
            Problem::Refused { code, message } => match code {
                Some(code) => trf!("exit {code}: {message}", code = code, message = message),
                None => message.clone(),
            },
            Problem::Unsupported { needs } => trf!("not available with this FORJEN: {needs}", needs = needs),
        }
    }
}

/// A value and its age.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading<T> {
    pub value: T,
    pub at: SystemTime,
}

/// One source, as the screens see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Source<T> {
    /// Never asked yet.
    #[default]
    Idle,
    /// Asked; no answer yet and nothing older to show.
    Loading,
    Ready(Reading<T>),
    /// The last good value, kept while the newest attempt failed.
    Stale {
        last: Reading<T>,
        problem: Problem,
    },
    Failed(Problem),
}

/// How the screens label a value's age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    Fresh,
    /// Read successfully, but longer ago than the source's cadence allows.
    Old,
    /// The last attempt failed; the value shown is older.
    Stale,
    Unknown,
}

impl<T> Source<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Source::Ready(r) | Source::Stale { last: r, .. } => Some(&r.value),
            _ => None,
        }
    }

    pub fn at(&self) -> Option<SystemTime> {
        match self {
            Source::Ready(r) | Source::Stale { last: r, .. } => Some(r.at),
            _ => None,
        }
    }

    pub fn problem(&self) -> Option<&Problem> {
        match self {
            Source::Stale { problem, .. } | Source::Failed(problem) => Some(problem),
            _ => None,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, Source::Loading)
    }

    /// The answer to one attempt. A failure keeps the last good value as stale.
    pub fn settle(&mut self, outcome: Result<T, Problem>, at: SystemTime) {
        let previous = std::mem::take(self);
        *self = match (outcome, previous) {
            (Ok(value), _) => Source::Ready(Reading { value, at }),
            (Err(problem), Source::Ready(last) | Source::Stale { last, .. }) if !matches!(problem, Problem::Unsupported { .. }) => {
                Source::Stale { last, problem }
            }
            (Err(problem), _) => Source::Failed(problem),
        };
    }

    /// Marks an attempt as started. A value already there stays visible.
    pub fn begin(&mut self) {
        if matches!(self, Source::Idle | Source::Failed(_)) {
            *self = Source::Loading;
        }
    }

    pub fn freshness(&self, now: SystemTime, max_age: Duration) -> Freshness {
        match self {
            Source::Ready(r) if now.duration_since(r.at).unwrap_or_default() <= max_age => Freshness::Fresh,
            Source::Ready(_) => Freshness::Old,
            Source::Stale { .. } => Freshness::Stale,
            _ => Freshness::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_keeps_the_last_value_as_stale() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let mut source = Source::default();
        source.begin();
        assert!(source.is_loading());
        source.settle(Ok(5), t0);
        assert_eq!(source.value(), Some(&5));
        source.settle(Err(Problem::Unreachable("down".into())), t0 + Duration::from_secs(10));
        assert_eq!(source.value(), Some(&5));
        assert_eq!(source.at(), Some(t0));
        assert_eq!(source.freshness(t0, Duration::from_secs(1)), Freshness::Stale);
    }

    #[test]
    fn a_failure_without_a_value_shows_no_value() {
        let mut source: Source<u32> = Source::default();
        source.settle(Err(Problem::Unreachable("down".into())), SystemTime::now());
        assert_eq!(source.value(), None);
        assert_eq!(source.freshness(SystemTime::now(), Duration::from_secs(5)), Freshness::Unknown);
    }

    #[test]
    fn age_turns_fresh_into_old() {
        let t0 = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
        let mut source = Source::default();
        source.settle(Ok(1), t0);
        assert_eq!(source.freshness(t0 + Duration::from_secs(3), Duration::from_secs(5)), Freshness::Fresh);
        assert_eq!(source.freshness(t0 + Duration::from_secs(30), Duration::from_secs(5)), Freshness::Old);
    }

    #[test]
    fn unsupported_replaces_a_value_rather_than_staling_it() {
        let mut source = Source::default();
        source.settle(Ok(1), SystemTime::now());
        source.settle(Err(Problem::Unsupported { needs: "0.4.0".into() }), SystemTime::now());
        assert_eq!(source.value(), None);
    }
}

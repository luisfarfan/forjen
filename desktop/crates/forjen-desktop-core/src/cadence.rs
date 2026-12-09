//! When to read a source again. Nothing is read for a screen nobody looks at, nor while the window is
//! hidden; a remote is asked less often than this machine, because each question crosses `ssh`.

use std::time::Duration;

use crate::settings::Cadence;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `engine snapshot` of this machine: cheap, designed to be polled.
    LocalSnapshot,
    /// `engine snapshot --remote`: one ssh round trip.
    RemoteSnapshot,
    /// Reports that analyse (check, lab): read on demand only.
    Analysis,
}

/// The interval, or `None` for "do not read by yourself".
pub fn interval(cadence: Cadence, kind: Kind, visible: bool, window_active: bool) -> Option<Duration> {
    if !visible || cadence == Cadence::Manual || kind == Kind::Analysis {
        return None;
    }
    let base = match kind {
        Kind::LocalSnapshot => 3,
        Kind::RemoteSnapshot => 20,
        Kind::Analysis => unreachable!(),
    };
    let factor = match (cadence, window_active) {
        (Cadence::Live, true) => 1,
        (Cadence::Live, false) | (Cadence::Relaxed, true) => 5,
        (Cadence::Relaxed, false) => 20,
        (Cadence::Manual, _) => unreachable!(),
    };
    Some(Duration::from_secs(base * factor))
}

/// How long a reading stays "fresh" for its kind.
pub fn max_age(kind: Kind) -> Duration {
    match kind {
        Kind::LocalSnapshot => Duration::from_secs(20),
        Kind::RemoteSnapshot => Duration::from_secs(90),
        Kind::Analysis => Duration::from_secs(3600),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_read_for_nobody() {
        assert_eq!(interval(Cadence::Live, Kind::LocalSnapshot, false, true), None);
        assert_eq!(interval(Cadence::Manual, Kind::LocalSnapshot, true, true), None);
        assert_eq!(interval(Cadence::Live, Kind::Analysis, true, true), None);
    }

    #[test]
    fn a_window_in_the_background_reads_less_often() {
        let front = interval(Cadence::Live, Kind::LocalSnapshot, true, true).unwrap();
        let back = interval(Cadence::Live, Kind::LocalSnapshot, true, false).unwrap();
        assert!(back > front);
        assert!(interval(Cadence::Live, Kind::RemoteSnapshot, true, true).unwrap() > front);
    }
}

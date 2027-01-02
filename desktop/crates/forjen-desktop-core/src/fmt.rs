//! Numbers for people. An unknown value is "—", never 0.

use crate::i18n::{tr, trn};
use crate::trf;

pub const UNKNOWN: &str = "—";

pub fn seconds(value: f64) -> String {
    if !value.is_finite() || value < 0.0 {
        return UNKNOWN.into();
    }
    match value {
        v if v < 1.0 => format!("{:.0} ms", v * 1000.0),
        v if v < 60.0 => format!("{v:.1} s"),
        v if v < 3600.0 => format!("{}m {:02}s", (v / 60.0) as u64, (v % 60.0) as u64),
        v => format!("{}h {:02}m", (v / 3600.0) as u64, ((v % 3600.0) / 60.0) as u64),
    }
}

/// A length of time in a sentence, rounded: "about 9 minutes".
pub fn about(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return UNKNOWN.into();
    }
    match seconds {
        s if s < 0.5 => tr("less than a second").into(),
        s if s < 59.5 => trn(s.round() as usize, "about {n} second", "about {n} seconds"),
        s if s < 5400.0 => trn((s / 60.0).round() as usize, "about {n} minute", "about {n} minutes"),
        s => trf!("about {n} hours", n = format!("{:.1}", s / 3600.0)),
    }
}

pub fn opt_seconds(value: Option<f64>) -> String {
    value.map_or_else(|| UNKNOWN.into(), seconds)
}

pub fn megabytes(value: u64) -> String {
    if value >= 10 * 1024 {
        format!("{:.0} GB", value as f64 / 1024.0)
    } else if value >= 1024 {
        format!("{:.1} GB", value as f64 / 1024.0)
    } else {
        format!("{value} MB")
    }
}

pub fn opt_megabytes(value: Option<u64>) -> String {
    value.map_or_else(|| UNKNOWN.into(), megabytes)
}

pub fn share(value: Option<f64>) -> String {
    value.filter(|v| v.is_finite()).map_or_else(|| UNKNOWN.into(), |v| format!("{:.0}%", v * 100.0))
}

pub fn count(value: u64) -> String {
    match value {
        v if v >= 1_000_000_000 => format!("{:.1}B", v as f64 / 1e9),
        v if v >= 1_000_000 => format!("{:.1}M", v as f64 / 1e6),
        v if v >= 10_000 => format!("{:.1}k", v as f64 / 1e3),
        v => v.to_string(),
    }
}

/// `n` of something in English: "1 run", "3 runs". What a screen says uses `i18n::trn`.
pub fn counted(n: usize, one: &str) -> String {
    format!("{} {one}{}", count(n as u64), if n == 1 { "" } else { "s" })
}

/// A moment FORJEN writes in full (`2026-12-13T16:35:44Z`), to the minute: `2026-12-13 16:35 UTC`.
/// Anything else is left as it came.
pub fn moment(at: &str) -> String {
    match (at.get(..10), at.get(10..11), at.get(11..16), at.ends_with('Z')) {
        (Some(day), Some("T"), Some(time), true) => format!("{day} {time} UTC"),
        _ => at.to_owned(),
    }
}

/// How long ago `at` (epoch seconds) was, from `now`.
pub fn ago(at: f64, now: f64) -> String {
    if at <= 0.0 || !at.is_finite() {
        return UNKNOWN.into();
    }
    let d = (now - at).max(0.0);
    match d {
        d if d < 5.0 => tr("now").into(),
        d if d < 60.0 => trf!("{n}s ago", n = format!("{d:.0}")),
        d if d < 3600.0 => trf!("{n}m ago", n = format!("{:.0}", d / 60.0)),
        d if d < 86400.0 => trf!("{n}h ago", n = format!("{:.0}", d / 3600.0)),
        d => trf!("{n}d ago", n = format!("{:.0}", d / 86400.0)),
    }
}

/// A word as a POSIX shell reads it back unchanged: as is when it is plain, else in single quotes.
pub fn shell_word(word: &str) -> String {
    let plain = !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_./=:,@+%".contains(&b));
    if plain { word.to_owned() } else { format!("'{}'", word.replace('\'', "'\\''")) }
}

pub fn short_id(id: &str) -> &str {
    id.char_indices().nth(8).map_or(id, |(end, _)| &id[..end])
}

/// What tells a proposal from the others, short: the day and the ending of `DAY-KIND-SKILL-DIGEST`, whose
/// middle its card says in words. An ID of another shape is left whole.
pub fn proposal_id(id: &str) -> String {
    let day = id.get(..10).filter(|d| d.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() }));
    let ending = id.rsplit_once('-').map(|(_, end)| end).filter(|end| end.len() == 8 && end.bytes().all(|b| b.is_ascii_hexdigit()));
    match (day, ending) {
        (Some(day), Some(ending)) => format!("{day} · {ending}"),
        _ => id.to_owned(),
    }
}

/// A path as a person reads it: under `home`, from `~`.
pub fn home_path(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A path in at most `max` characters, from `~` when under `home`: the middle gives way, so its first
/// folder and its last (the repository's name) stay.
pub fn short_path(path: &std::path::Path, home: Option<&std::path::Path>, max: usize) -> String {
    let full = home_path(path, home);
    if full.chars().count() <= max {
        return full;
    }
    let parts: Vec<&str> = full.split('/').collect();
    match (parts.first(), parts.last()) {
        (Some(first), Some(last)) if parts.len() > 2 => format!("{first}/…/{last}"),
        _ => full,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_under_home_reads_from_tilde() {
        use std::path::Path;
        let home = Some(Path::new("/Users/ana"));
        assert_eq!(super::home_path(Path::new("/Users/ana/dev/api"), home), "~/dev/api");
        assert_eq!(super::home_path(Path::new("/Users/anabel/api"), home), "/Users/anabel/api", "a sibling is not under home");
        assert_eq!(super::home_path(Path::new("/srv/api"), None), "/srv/api");
        let deep = Path::new("/Users/ana/Developer/products/proxima/proxima-builder-v2");
        assert_eq!(super::short_path(deep, home, 30), "~/…/proxima-builder-v2", "the repository's name stays");
        assert_eq!(super::short_path(Path::new("/Users/ana/api"), home, 30), "~/api");
    }

    use super::*;

    #[test]
    fn a_word_shown_as_a_command_reads_back_as_itself() {
        assert_eq!(shell_word("/work/repo"), "/work/repo");
        assert_eq!(shell_word("/my repo; rm -rf ~"), "'/my repo; rm -rf ~'");
        assert_eq!(shell_word("it's"), "'it'\\''s'");
        assert_eq!(shell_word(""), "''");
        assert_eq!(short_id("ñandú-ñandú-ñandú"), "ñandú-ña");
    }

    #[test]
    fn proposals_of_one_day_are_told_apart_and_an_id_of_another_shape_is_whole() {
        let of_the_day = ["2026-12-22-modify-db-migrations-0a1b2c3d", "2026-12-22-create-deploy-5e6f7a8b"].map(proposal_id);
        assert_eq!(of_the_day, ["2026-12-22 · 0a1b2c3d", "2026-12-22 · 5e6f7a8b"]);
        let others = ["p-draft", "2026-12-22-modify-deploy", "2026-12-22", "ñandú-ñandú-0a1b2c3d"];
        assert_eq!(others.map(proposal_id), others);
    }

    #[test]
    fn people_read_units() {
        assert_eq!(seconds(0.25), "250 ms");
        assert_eq!(seconds(12.34), "12.3 s");
        assert_eq!(seconds(125.0), "2m 05s");
        assert_eq!(seconds(7300.0), "2h 01m");
        assert_eq!(
            [0.2, 1.0, 59.6, 748.0, 6000.0].map(about),
            ["less than a second", "about 1 second", "about 1 minute", "about 12 minutes", "about 1.7 hours"]
        );
        assert_eq!(megabytes(512), "512 MB");
        assert_eq!(megabytes(1536), "1.5 GB");
        assert_eq!(megabytes(49152), "48 GB");
        assert_eq!(count(12_345), "12.3k");
        assert_eq!(ago(100.0, 190.0), "2m ago");
    }

    #[test]
    fn unknown_is_never_zero() {
        assert_eq!(opt_megabytes(None), UNKNOWN);
        assert_eq!(opt_seconds(None), UNKNOWN);
        assert_eq!(share(None), UNKNOWN);
        assert_eq!(ago(0.0, 10.0), UNKNOWN);
    }
}

//! Numbers for people. An unknown value is "—", never 0.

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

/// How long ago `at` (epoch seconds) was, from `now`.
pub fn ago(at: f64, now: f64) -> String {
    if at <= 0.0 || !at.is_finite() {
        return UNKNOWN.into();
    }
    let d = (now - at).max(0.0);
    match d {
        d if d < 5.0 => "now".into(),
        d if d < 60.0 => format!("{d:.0}s ago"),
        d if d < 3600.0 => format!("{:.0}m ago", d / 60.0),
        d if d < 86400.0 => format!("{:.0}h ago", d / 3600.0),
        d => format!("{:.0}d ago", d / 86400.0),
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

/// A path as a person reads it: under `home`, from `~`.
pub fn home_path(path: &std::path::Path, home: Option<&std::path::Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// The command that records a PASS of a repository's current code, quoted for a shell.
pub fn verify_command(path: &std::path::Path) -> String {
    let p = path.display().to_string();
    let safe = p.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~+".contains(c));
    if safe { format!("forjen verify -C {p}") } else { format!("forjen verify -C '{}'", p.replace('\'', "'\\''")) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_under_home_reads_from_tilde_and_a_command_is_quoted() {
        use std::path::Path;
        let home = Some(Path::new("/Users/ana"));
        assert_eq!(super::home_path(Path::new("/Users/ana/dev/api"), home), "~/dev/api");
        assert_eq!(super::home_path(Path::new("/Users/anabel/api"), home), "/Users/anabel/api", "a sibling is not under home");
        assert_eq!(super::home_path(Path::new("/srv/api"), None), "/srv/api");
        assert_eq!(super::verify_command(Path::new("/w/api")), "forjen verify -C /w/api");
        assert_eq!(super::verify_command(Path::new("/w/it's api")), "forjen verify -C '/w/it'\\''s api'");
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
    fn people_read_units() {
        assert_eq!(seconds(0.25), "250 ms");
        assert_eq!(seconds(12.34), "12.3 s");
        assert_eq!(seconds(125.0), "2m 05s");
        assert_eq!(seconds(7300.0), "2h 01m");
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

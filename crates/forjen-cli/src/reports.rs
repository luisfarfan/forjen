//! The coverage reports of a verification: which files, and reading them.

use std::path::{Path, PathBuf};

use forjen_contract::profile::CoverageFiles;
use forjen_static::coverage::{self, Coverage, Report};
use forjen_static::safe;

/// The biggest report FORJEN reads: a coverage.py JSON of a very large project is tens of megabytes.
const MAX_REPORT_BYTES: u64 = 256 * 1024 * 1024;

/// What the command line asked for.
#[derive(Clone, Debug, Default)]
pub struct Flags {
    pub head: Option<PathBuf>,
    pub base: Option<PathBuf>,
    pub only: bool,
}

/// The reports to judge with, or None when coverage is not asked for. A report that cannot be read or
/// is not coverage data is an error: a verification that was told to use it cannot pass without it.
pub fn load(root: &Path, flags: &Flags, files: &CoverageFiles) -> Result<Option<Coverage>, String> {
    let Some(head) = choose(root, flags.head.as_ref(), &files.report)? else {
        return if flags.base.is_some() || flags.only {
            Err("--base-coverage and --only-coverage need a coverage report: pass --coverage FILE or set [coverage] report in forjen.toml".into())
        } else {
            Ok(None)
        };
    };
    let base = choose(root, flags.base.as_ref(), &files.base_report)?;
    // Paths in a report are usually real paths: compare them with the real path of the repository.
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let real = real.to_string_lossy();
    Ok(Some(Coverage { head: read(&head, &real)?, base: base.map(|path| read(&path, &real)).transpose()?, only: flags.only }))
}

/// The flag wins; otherwise the profile's path, which stays inside the repository and never goes through a link.
fn choose(root: &Path, flag: Option<&PathBuf>, declared: &str) -> Result<Option<PathBuf>, String> {
    if let Some(path) = flag {
        return Ok(Some(path.clone()));
    }
    if declared.is_empty() {
        return Ok(None);
    }
    safe::resolve(root, declared).map(Some).map_err(|why| format!("[coverage]: {why}"))
}

/// One report given on the command line, for a reading of the repository that judges no change.
pub fn given(root: &Path, path: &Path) -> Result<Report, String> {
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    read(path, &real.to_string_lossy())
}

fn read(path: &Path, root: &str) -> Result<Report, String> {
    let shown = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("coverage report {shown}: {e}"))?;
    if !meta.is_file() || meta.len() > MAX_REPORT_BYTES {
        return Err(format!("coverage report {shown}: not a regular file, or larger than {} MiB", MAX_REPORT_BYTES / 1024 / 1024));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("coverage report {shown}: {e}"))?;
    coverage::parse(&text, root).map_err(|why| format!("coverage report {shown}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("forjen-reports-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn without_a_report_coverage_is_not_asked_for() {
        let dir = temp("none");
        assert!(load(&dir, &Flags::default(), &CoverageFiles::default()).unwrap().is_none());
        assert!(load(&dir, &Flags { only: true, ..Flags::default() }, &CoverageFiles::default()).is_err(), "only needs a report");
        assert!(load(&dir, &Flags { base: Some("b".into()), ..Flags::default() }, &CoverageFiles::default()).is_err());
    }

    #[test]
    fn a_missing_or_invalid_report_is_an_error_with_its_name() {
        let dir = temp("bad");
        let missing = Flags { head: Some(dir.join("nope.json")), ..Flags::default() };
        assert!(load(&dir, &missing, &CoverageFiles::default()).unwrap_err().contains("nope.json"));
        std::fs::write(dir.join("bad.json"), "{broken").unwrap();
        let invalid = Flags { head: Some(dir.join("bad.json")), ..Flags::default() };
        assert!(load(&dir, &invalid, &CoverageFiles::default()).unwrap_err().contains("not valid coverage JSON"));
    }

    #[test]
    fn the_profile_names_the_reports_when_no_flag_does() {
        let dir = temp("profile");
        std::fs::write(dir.join("cov.lcov"), "SF:a.py\nDA:1,1\nend_of_record\n").unwrap();
        let files = CoverageFiles { report: "cov.lcov".into(), base_report: String::new() };
        let loaded = load(&dir, &Flags::default(), &files).unwrap().unwrap();
        assert!(loaded.head.contains_key("a.py") && loaded.base.is_none());
        let outside = CoverageFiles { report: "../cov.lcov".into(), base_report: String::new() };
        assert!(load(&dir, &Flags::default(), &outside).is_err(), "a report named by the profile stays inside the repository");
    }
}

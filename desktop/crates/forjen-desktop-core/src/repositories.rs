//! The repositories in view, a line each: whether it follows the organization's standard, whether its
//! current code is proven and what it needs from a person. Built from the harness status, the
//! certification and the projects; what was not read says so.

use crate::i18n::{tr, trn};
use crate::trf;
use std::path::{Path, PathBuf};

use forjen_contract::harness::{HarnessReport, HarnessState};

use crate::certify::{CertificationSet, Certified, under};
use crate::overview::Level;
use crate::projects::Project;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub name: String,
    /// Its folder on this machine; `None` when this machine does not have it.
    pub path: Option<PathBuf>,
    /// Where it stands against the organization's standard; `None` without an organization.
    pub standard: Option<HarnessState>,
    /// Whether its current code is proven; `None` while that is not read.
    pub code: Option<Certified>,
    /// What an update would change in it, in FORJEN's words.
    pub changes: Vec<String>,
    /// Why FORJEN could not judge it.
    pub problems: Vec<String>,
    /// Where the organization's list still has it, when it moved.
    pub listed_at: Option<String>,
}

impl Row {
    /// What it needs, in a few words; `None` when it asks for nothing. Code without a full check on record
    /// is not a need: nothing failed.
    pub fn needs(&self) -> Option<String> {
        match (self.standard, &self.code) {
            (Some(HarnessState::Drift), _) => Some(match self.changes.len() {
                0 => tr("An update").to_owned(),
                n => trn(n, "An update with {n} change", "An update with {n} changes"),
            }),
            (Some(HarnessState::Moved), _) => Some(tr("Its new folder in the organization’s list").to_owned()),
            (Some(HarnessState::Unable), _) => Some(tr("A look at why it can’t be read").to_owned()),
            (_, Some(Certified::NotJudged(_))) => Some(tr("A look at why its code can’t be checked").to_owned()),
            _ => None,
        }
    }

    pub fn standard_text(&self) -> (Level, &'static str) {
        match self.standard {
            Some(HarnessState::Current) => (Level::Ok, tr("Up to date")),
            Some(HarnessState::Drift) => (Level::Attention, tr("Behind")),
            Some(HarnessState::Moved) => (Level::Attention, tr("Moved")),
            Some(HarnessState::Unable) => (Level::Critical, tr("Can’t be read")),
            Some(HarnessState::Absent) => (Level::Unknown, tr("Not on this machine")),
            None => (Level::Unknown, tr("No organization")),
        }
    }

    pub fn code_text(&self) -> (Level, &'static str) {
        match &self.code {
            Some(Certified::Proven(_)) => (Level::Ok, tr("Proven")),
            Some(Certified::NotOnRecord) => (Level::Unknown, tr("Not checked yet")),
            Some(Certified::NotJudged(_)) => (Level::Critical, tr("Can’t be checked")),
            None => (Level::Unknown, tr("Not read")),
        }
    }

    fn rank(&self) -> u8 {
        match self.standard {
            Some(HarnessState::Unable) => 0,
            _ if matches!(self.code, Some(Certified::NotJudged(_))) => 1,
            Some(HarnessState::Drift) => 2,
            Some(HarnessState::Moved) => 3,
            Some(HarnessState::Absent) => 5,
            _ => 4,
        }
    }
}

fn code_of(set: Option<&CertificationSet>, path: &Path) -> Option<Certified> {
    set?.repos.iter().find(|r| r.path == path).map(|r| r.state.clone())
}

fn sorted(mut rows: Vec<Row>) -> Vec<Row> {
    rows.sort_by(|a, b| a.rank().cmp(&b.rank()).then_with(|| a.name.cmp(&b.name)));
    rows
}

/// An organization's repositories, the ones that need something first. `root` is its harness's folder.
pub fn of_organization(root: &Path, report: &HarnessReport, set: Option<&CertificationSet>) -> Vec<Row> {
    let row = |r: &forjen_contract::harness::HarnessRepo| {
        let folder = under(root, r.new_path.as_deref().unwrap_or(&r.path));
        let here = r.state != HarnessState::Absent;
        Row {
            name: folder.file_name().map_or_else(|| r.path.clone(), |n| n.to_string_lossy().into_owned()),
            standard: Some(r.state),
            code: code_of(set, &folder).filter(|_| here),
            changes: r.changes.clone(),
            problems: r.problems.clone(),
            listed_at: r.new_path.as_ref().map(|_| r.path.clone()),
            path: here.then_some(folder),
        }
    };
    sorted(report.repos.iter().map(row).collect())
}

/// This machine's projects, when no organization is chosen.
pub fn of_machine(projects: &[Project], set: Option<&CertificationSet>) -> Vec<Row> {
    let row = |p: &Project| {
        let path = p.root().cloned();
        Row {
            name: p.name.clone(),
            standard: None,
            code: path.as_deref().and_then(|p| code_of(set, p)),
            changes: vec![],
            problems: vec![],
            listed_at: None,
            path,
        }
    };
    sorted(projects.iter().map(row).collect())
}

/// The screen's answer: how many need something, of how many this machine has.
pub fn headline(rows: &[Row]) -> String {
    let here = rows.iter().filter(|r| r.path.is_some()).count();
    match (rows.iter().filter(|r| r.needs().is_some()).count(), here) {
        (_, 0) => tr("No repository on this machine").to_owned(),
        (0, 1) => tr("The repository needs nothing").to_owned(),
        (0, n) => trf!("None of the {n} repositories needs anything", n = n),
        (1, 1) => tr("The repository needs something").to_owned(),
        (1, n) => trf!("1 of {n} repositories needs something", n = n),
        (needs, n) => trf!("{needs} of {n} repositories need something", needs = needs, n = n),
    }
}

/// How the repositories that ask for nothing are, in a sentence: never more than what was read of them.
pub fn in_order(rows: &[&Row]) -> String {
    let proven = rows.iter().filter(|r| matches!(r.code, Some(Certified::Proven(_)))).count();
    let read = rows.iter().any(|r| r.code.is_some());
    let code = match proven {
        _ if !read => tr("whether their current code is proven is not read yet").to_owned(),
        0 => tr("none has a full check of its current code on record").to_owned(),
        n if n == rows.len() => tr("their current code is proven").to_owned(),
        n => trf!("the current code of {n} is proven", n = n),
    };
    if rows.iter().all(|r| r.standard == Some(HarnessState::Current)) {
        trf!("They follow the standard, and {code}.", code = code)
    } else {
        let mut chars = code.chars();
        chars.next().map_or_else(String::new, |first| format!("{}{}.", first.to_uppercase(), chars.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::certify::RepoCertification;

    fn report() -> HarnessReport {
        serde_json::from_str(include_str!("../../forjen-desktop/tests/fixtures/harness-status.json")).unwrap()
    }

    fn set(list: &[(&str, Certified)]) -> CertificationSet {
        let repos = list.iter().map(|(p, s)| RepoCertification { name: (*p).into(), path: Path::new("/work").join(p), state: s.clone() }).collect();
        CertificationSet { org: Some("acme".into()), repos, listed: list.len() }
    }

    #[test]
    fn what_needs_a_person_comes_first_and_says_what() {
        let rows = of_organization(Path::new("/work/acme-harness"), &report(), None);
        let said: Vec<(&str, Option<String>)> = rows.iter().map(|r| (r.name.as_str(), r.needs())).collect();
        assert_eq!(said[0], ("billing", Some("A look at why it can’t be read".into())));
        assert_eq!(said[1], ("web", Some("An update with 2 changes".into())));
        assert_eq!(said[2], ("catalog", Some("Its new folder in the organization’s list".into())));
        assert_eq!((said[3].clone(), said[4].clone()), (("api", None), ("search", None)));
        assert_eq!(rows[2].path.as_deref(), Some(Path::new("/work/services/catalog")), "opened where it is now");
        assert_eq!(rows[2].listed_at.as_deref(), Some("../catalog"));
        assert_eq!(headline(&rows), "3 of 5 repositories need something");
        assert_eq!(rows[3].code_text().1, "Not read", "not read is not the same as not checked");
    }

    #[test]
    fn code_without_a_record_is_not_a_need_and_code_that_cannot_be_judged_is() {
        let found = set(&[("api", Certified::NotOnRecord), ("search", Certified::NotJudged("no git".into()))]);
        let rows = of_organization(Path::new("/work/acme-harness"), &report(), Some(&found));
        let of = |name: &str| rows.iter().find(|r| r.name == name).unwrap();
        assert_eq!((of("api").needs(), of("api").code_text().1), (None, "Not checked yet"));
        assert!(of("search").needs().is_some());
        assert_eq!(headline(&rows), "4 of 5 repositories need something");
    }

    #[test]
    fn a_repository_this_machine_lacks_is_listed_last_and_not_counted() {
        let mut r = report();
        r.repos[0].state = HarnessState::Absent;
        let rows = of_organization(Path::new("/work/acme-harness"), &r, None);
        let last = rows.last().unwrap();
        assert_eq!((last.name.as_str(), &last.path, last.needs()), ("api", &None, None));
        assert_eq!(headline(&rows), "3 of 4 repositories need something");
    }

    #[test]
    fn what_is_in_order_says_only_what_was_read() {
        let row = |code: Option<Certified>| Row {
            name: "a".into(),
            path: Some("/a".into()),
            standard: Some(HarnessState::Current),
            code,
            changes: vec![],
            problems: vec![],
            listed_at: None,
        };
        let (unread, none) = (row(None), row(Some(Certified::NotOnRecord)));
        assert_eq!(in_order(&[&unread]), "They follow the standard, and whether their current code is proven is not read yet.");
        assert_eq!(in_order(&[&none, &none]), "They follow the standard, and none has a full check of its current code on record.");
        let machine = Row { standard: None, ..none.clone() };
        assert_eq!(in_order(&[&machine]), "None has a full check of its current code on record.");
        assert_eq!(headline(&[none.clone(), none]), "None of the 2 repositories needs anything");
    }
}

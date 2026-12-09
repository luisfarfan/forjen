//! `forjen harness resolve ID take=<repo>|skip|rename=<name>`: how a conflict is decided (D6). The decision
//! is a `[[resolution]]` in harness.toml, appended to the text a person keeps, and nothing else changes;
//! the next `forjen harness import` completes what the conflict held back.

use std::collections::BTreeSet;
use std::path::Path;

use forjen_contract::exit;
use forjen_contract::harness::HarnessManifest;
use forjen_contract::lock::Lock;

use super::import::{self, plain_name};
use super::scaffold::{self, MANIFEST};
use crate::materialize::Planner;

/// What a person decided about one conflict.
#[derive(Debug, PartialEq, Eq)]
pub enum Choice {
    /// The version held by this repository (its path or its folder name) is the organization's.
    Take(String),
    /// Nothing of this name is imported.
    Skip,
    /// Both versions are kept: the second keeps its content under this name.
    Rename(String),
}

/// A `choose` as harness.toml holds it: `skip`, `rename=<name>`, or the repository (`take=<repo>` too).
pub fn parse_choice(choose: &str) -> Choice {
    if choose == "skip" {
        Choice::Skip
    } else if let Some(name) = choose.strip_prefix("rename=") {
        Choice::Rename(name.into())
    } else {
        Choice::Take(choose.strip_prefix("take=").unwrap_or(choose).into())
    }
}

pub struct Args<'a> {
    pub dir: &'a Path,
    pub id: &'a str,
    pub choice: &'a str,
    pub reason: Option<&'a str>,
    pub dry_run: bool,
}

/// What `choose` holds for an argument of the command: the argument, checked.
fn choose_of(id: &str, argument: &str) -> Result<String, String> {
    let named = |what: &str| format!("{argument:?}: {what}");
    if argument == "skip" {
        return Ok("skip".into());
    }
    if let Some(name) = argument.strip_prefix("rename=") {
        let item = ["skill:", "rule:", "command:"].iter().any(|p| id.starts_with(p));
        if !item {
            return Err(named("only a skill, rule or command can be renamed"));
        }
        return if plain_name(name) { Ok(argument.into()) } else { Err(named("a new name is made of a-z, 0-9, `-` and `_`")) };
    }
    match argument.strip_prefix("take=") {
        Some(repo) if !repo.trim().is_empty() => {
            // A repository that is called `skip` or starts like another choice is written out in full.
            let plain = repo == "skip" || repo.starts_with("rename=") || repo.starts_with("take=");
            Ok(if plain { argument.into() } else { repo.into() })
        }
        _ => Err(named("the choices are take=<repo>, skip and rename=<name>")),
    }
}

/// The ids of D6: `skill:<n>`, `rule:<n>`, `command:<n>`, `identity:<id>`, `policy:<repo>:<what>`.
fn check_id(id: &str) -> Result<(), String> {
    if id.starts_with("policy:") && id.ends_with(":org") {
        return Err(format!("{id}: no decision settles it; add `org = \"<org>\"` under [harness] in that repository's forjen.toml"));
    }
    let known = ["skill:", "rule:", "command:", "identity:", "policy:"];
    match known.iter().find_map(|p| id.strip_prefix(p)) {
        Some(rest) if !rest.trim().is_empty() => Ok(()),
        _ => Err(format!("{id:?}: a conflict id is skill:<name>, rule:<name>, command:<name>, identity:<id> or policy:<repo>:<what>")),
    }
}

fn quoted(text: &str) -> String {
    toml::Value::String(text.into()).to_string()
}

/// harness.toml with the decision appended. The text a person keeps stays as it is.
fn decided(text: &str, id: &str, choose: &str, reason: Option<&str>) -> Result<String, String> {
    let manifest = HarnessManifest::from_toml(text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    if manifest.resolutions.iter().any(|r| r.conflict == id) {
        return Err(format!("{id} is already decided in {MANIFEST}: edit its [[resolution]] there to change the decision"));
    }
    let mut out = text.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n[[resolution]]\nconflict = {}\nchoose = {}\n", quoted(id), quoted(choose)));
    if let Some(reason) = reason.map(str::trim).filter(|r| !r.is_empty()) {
        out.push_str(&format!("reason = {}\n", quoted(reason)));
    }
    HarnessManifest::from_toml(&out).map_err(|e| format!("{MANIFEST}: {e}"))?;
    Ok(out)
}

pub fn run(args: &Args) -> Result<i32, String> {
    check_id(args.id)?;
    let choose = choose_of(args.id, args.choice)?;
    let text = forjen_static::safe::read_text(args.dir, MANIFEST, forjen_static::safe::MAX_FILE_BYTES)
        .ok_or_else(|| format!("no {MANIFEST} in {}: run this in the harness root", args.dir.display()))?;
    let text = decided(&text, args.id, &choose, args.reason)?;
    println!("Decision for {}: {choose}", args.id);
    if args.dry_run {
        println!("Dry run: nothing was changed.");
        return Ok(exit::PASS);
    }
    let lock = scaffold::read_lock(args.dir)?;
    write(args.dir, lock, &text)?;
    println!("Recorded in {MANIFEST}. Next: forjen harness import ROOT\nTo undo this: forjen rollback");
    Ok(exit::PASS)
}

/// Records the new harness.toml in the harness root's own turn and journal, so `forjen rollback` undoes it.
fn write(dir: &Path, lock: Option<Lock>, text: &str) -> Result<(), String> {
    let docs = vec![(MANIFEST.to_string(), text.to_string())];
    let except: BTreeSet<String> = BTreeSet::from([MANIFEST.to_string()]);
    let desired = import::carried(dir, lock.as_ref(), &except);
    let planner =
        Planner { root: dir, lock: lock.as_ref(), mode: forjen_contract::profile::Mode::Versioned, tracked: &|_| false, pending: Default::default() };
    let plan = planner.plan(&desired);
    import::write(dir, &plan, scaffold::lock_for(lock.as_ref()), &docs, "harness resolve")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_read_back_as_they_were_written() {
        assert_eq!(parse_choice("skip"), Choice::Skip);
        assert_eq!(parse_choice("rename=review-b"), Choice::Rename("review-b".into()));
        assert_eq!(parse_choice("service-a"), Choice::Take("service-a".into()));
        assert_eq!(parse_choice("take=skip"), Choice::Take("skip".into()));
        assert_eq!(choose_of("skill:x", "take=a").unwrap(), "a");
        assert_eq!(choose_of("skill:x", "take=skip").unwrap(), "take=skip");
        assert!(choose_of("identity:git:1", "rename=x").is_err());
        assert!(choose_of("skill:x", "rename=Bad Name").is_err());
        assert!(choose_of("skill:x", "take=").is_err() && choose_of("skill:x", "keep").is_err());
    }

    #[test]
    fn a_conflict_is_decided_once_and_the_text_around_it_stays() {
        let text = "# mine\nschema = 1\norg = \"acme\"\n";
        let out = decided(text, "skill:review", "a", Some("a is the newer")).unwrap();
        assert!(out.starts_with(text) && out.contains("conflict = \"skill:review\"") && out.contains("reason = \"a is the newer\""));
        assert!(decided(&out, "skill:review", "b", None).unwrap_err().contains("already decided"));
        assert!(check_id("review").is_err() && check_id("skill:").is_err() && check_id("policy:a:b").is_ok());
    }
}

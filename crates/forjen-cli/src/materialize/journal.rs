//! Applying a plan: every write atomic, and what it replaces kept in a journal so that the last change
//! can be rolled back.

use super::*;

#[derive(Serialize, Deserialize, Debug)]
struct JournalEntry {
    path: String,
    /// Content before the change; None when the file did not exist.
    before: Option<String>,
    /// Hash of what the change left; None when it deleted the file.
    after: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
struct Journal {
    forjen: String,
    at: String,
    what: String,
    entries: Vec<JournalEntry>,
}

fn journals(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> =
        fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    found.sort();
    found
}

/// Carries out a plan and writes the lock. `extra` are further whole files to write in the same change
/// (the profile). Returns the lock as written.
pub fn apply(root: &Path, plan: &Plan, lock: Lock, extra: &[(String, String)], journal_dir: &Path, what: &str) -> Result<Lock, String> {
    apply_as(root, plan, lock, (extra, crate::context::LOCK_FILE), journal_dir, what)
}

/// `apply`, recording ownership in `lock_file` (`harness.lock` in an organization's harness root).
pub fn apply_as(
    root: &Path,
    plan: &Plan,
    lock: Lock,
    (extra, lock_file): (&[(String, String)], &str),
    journal_dir: &Path,
    what: &str,
) -> Result<Lock, String> {
    let mut lock = lock;
    lock.files = plan
        .steps
        .iter()
        .filter_map(|step| {
            step.owned.as_ref().map(|sha| Managed {
                path: step.path.clone(),
                kind: step.kind,
                sha256: sha.clone(),
                source: step.source.clone(),
                key: step.key.clone(),
            })
        })
        .collect();
    lock.files.sort_by(|a, b| (&a.path, &a.key).cmp(&(&b.path, &b.key)));
    let mut writes: BTreeMap<String, Option<String>> = BTreeMap::new();
    for step in &plan.steps {
        match step.action {
            Action::Create | Action::Update => {
                writes.insert(step.path.clone(), step.after.clone());
            }
            Action::Remove => {
                writes.insert(step.path.clone(), step.after.clone());
            }
            Action::Unchanged | Action::Adopt | Action::Keep(_) => {}
        }
    }
    for (path, content) in extra {
        writes.insert(path.clone(), Some(content.clone()));
    }
    let lock_text = lock.to_json();
    let keep_lock = !lock.files.is_empty() || !extra.is_empty() || what != "uninstall";
    writes.insert(lock_file.into(), keep_lock.then_some(lock_text));
    let mut entries = Vec::new();
    for (path, content) in &writes {
        let before = read(root, path)?;
        if before.as_ref() == content.as_ref() {
            continue;
        }
        entries.push(JournalEntry { path: path.clone(), before, after: content.as_ref().map(|c| sha256_hex(c.as_bytes())) });
    }
    if entries.is_empty() {
        return Ok(lock);
    }
    let journal = Journal { forjen: crate::context::VERSION.into(), at: crate::context::now(), what: what.into(), entries };
    let name = format!("{:06}-{}.json", journals(journal_dir).len() + 1, what);
    write_atomic(&journal_dir.join(name), serde_json::to_string_pretty(&journal).map_err(|e| e.to_string())?.as_bytes())?;
    for (path, content) in &writes {
        let full = safe::resolve(root, path)?;
        match content {
            Some(text) => crate::pack::content::write(&full, text)?,
            None if full.exists() => {
                fs::remove_file(&full).map_err(|e| format!("{path}: {e}"))?;
                prune_empty_dirs(root, &full);
            }
            None => {}
        }
    }
    Ok(lock)
}

/// Removes the directories a deletion left empty, up to the root.
fn prune_empty_dirs(root: &Path, file: &Path) {
    let mut dir = file.parent();
    while let Some(current) = dir {
        if current == root || !current.starts_with(root) || fs::remove_dir(current).is_err() {
            break;
        }
        dir = current.parent();
    }
}

#[derive(Debug, Default)]
pub struct RolledBack {
    pub what: String,
    pub restored: Vec<String>,
    /// Files changed since: left as they are.
    pub kept: Vec<String>,
}

/// Undoes the last change FORJEN made. A file edited since that change is left alone and reported.
pub fn rollback(root: &Path, journal_dir: &Path) -> Result<Option<RolledBack>, String> {
    let Some(last) = journals(journal_dir).pop() else {
        return Ok(None);
    };
    let journal: Journal =
        serde_json::from_str(&fs::read_to_string(&last).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", last.display()))?;
    let mut out = RolledBack { what: journal.what.clone(), ..RolledBack::default() };
    for entry in &journal.entries {
        let current = read(root, &entry.path)?.map(|text| sha256_hex(text.as_bytes()));
        if current != entry.after {
            out.kept.push(entry.path.clone());
            continue;
        }
        let full = safe::resolve(root, &entry.path)?;
        match &entry.before {
            Some(text) => crate::pack::content::write(&full, text)?,
            None => {
                let _ = fs::remove_file(&full);
                prune_empty_dirs(root, &full);
            }
        }
        out.restored.push(entry.path.clone());
    }
    fs::remove_file(&last).map_err(|e| e.to_string())?;
    Ok(Some(out))
}

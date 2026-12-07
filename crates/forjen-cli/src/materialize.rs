//! The harness on disk: what FORJEN writes into a repository, and only that.
//!
//! Every change is planned first and shown. A file, a marked block or a hook entry is FORJEN's only while
//! its content is exactly what FORJEN wrote (the lock records a hash of it); anything a person edited or
//! that FORJEN did not create is kept and reported, never overwritten or removed. Writes are atomic, and
//! what they replace is kept in a journal so the last change can be rolled back.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use forjen_contract::lock::{Lock, Managed, ManagedKind};
use forjen_contract::profile::Mode;
use forjen_static::packs::sha256_hex;
use forjen_static::safe;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const BLOCK_BEGIN: &str =
    "<!-- forjen:begin — managed by FORJEN; edits here are kept and reported, not overwritten -->";
pub const BLOCK_END: &str = "<!-- forjen:end -->";
const BLOCK_BEGIN_PREFIX: &str = "<!-- forjen:begin";
/// Every hook FORJEN installs runs this.
pub const HOOK_PREFIX: &str = "forjen hook ";

/// Something FORJEN wants to exist.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: String,
    pub kind: ManagedKind,
    /// The file, the block body, or for a hook entry `{"event": …, "command": …, "timeout": …}`.
    pub content: String,
    pub source: String,
    /// Which entry of the document: the event, for a hook. Empty otherwise.
    pub key: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Create,
    Update,
    Unchanged,
    /// The same content already exists without an owner: FORJEN takes it over.
    Adopt,
    Remove,
    /// Kept exactly as it is, with the reason.
    Keep(String),
}

#[derive(Clone, Debug)]
pub struct Step {
    pub path: String,
    pub kind: ManagedKind,
    pub action: Action,
    pub source: String,
    pub key: String,
    /// The whole file after the step. None: the file is deleted (or left alone).
    after: Option<String>,
    /// Hash recorded in the lock for what FORJEN owns after the step.
    owned: Option<String>,
}

#[derive(Debug, Default)]
pub struct Plan {
    pub steps: Vec<Step>,
}

impl Plan {
    pub fn changes(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| {
                matches!(
                    s.action,
                    Action::Create | Action::Update | Action::Remove | Action::Adopt
                )
            })
            .count()
    }

    pub fn kept(&self) -> Vec<&Step> {
        self.steps
            .iter()
            .filter(|s| matches!(s.action, Action::Keep(_)))
            .collect()
    }
}

/// Writes a file through a temporary sibling and a rename: readers see the old content or the new one.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| format!("{}: no parent directory", path.display()))?;
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = dir.join(format!(".{name}.forjen-{}", std::process::id()));
    fs::write(&temp, bytes).map_err(|e| format!("{}: {e}", temp.display()))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("{}: {e}", path.display())
    })
}

fn read(root: &Path, path: &str) -> Result<Option<String>, String> {
    let full = safe::resolve(root, path)?;
    match fs::symlink_metadata(&full) {
        Err(_) => Ok(None),
        Ok(meta) if !meta.file_type().is_file() => Err(format!("{path}: not a regular file")),
        Ok(_) => fs::read_to_string(&full)
            .map(Some)
            .map_err(|e| format!("{path}: {e}")),
    }
}

// --- blocks ---------------------------------------------------------------------------------------------------

/// `(before, body, after)` of the managed block of a text, when it has one.
fn split_block(text: &str) -> Result<Option<(&str, &str, &str)>, String> {
    let Some(start) = text.find(BLOCK_BEGIN_PREFIX) else {
        return Ok(None);
    };
    let Some(open_end) = text[start..].find('\n').map(|i| start + i + 1) else {
        return Err("the managed block is not closed".into());
    };
    let Some(close) = text[open_end..].find(BLOCK_END).map(|i| open_end + i) else {
        return Err("the managed block is not closed".into());
    };
    Ok(Some((
        &text[..start],
        &text[open_end..close],
        &text[close + BLOCK_END.len()..],
    )))
}

fn with_block(before: &str, body: &str, after: &str) -> String {
    let mut out = String::from(before);
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push_str(if out.ends_with('\n') { "\n" } else { "\n\n" });
    }
    out.push_str(BLOCK_BEGIN);
    out.push('\n');
    out.push_str(body);
    if !body.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(BLOCK_END);
    out.push_str(if after.is_empty() { "\n" } else { after });
    out
}

fn normalize_body(body: &str) -> String {
    if body.ends_with('\n') {
        body.to_string()
    } else {
        format!("{body}\n")
    }
}

// --- hook entries ---------------------------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Hook {
    event: String,
    command: String,
    timeout: u64,
}

fn hook_identity(hook: &Hook) -> String {
    sha256_hex(format!("{}\0{}\0{}", hook.event, hook.command, hook.timeout).as_bytes())
}

/// FORJEN's hook for an event in a settings document, as `(group index, hook index, entry)`.
fn find_hook(doc: &Value, event: &str) -> Option<(usize, usize, Hook)> {
    let groups = doc.get("hooks")?.get(event)?.as_array()?;
    for (g, group) in groups.iter().enumerate() {
        for (h, hook) in group.get("hooks")?.as_array()?.iter().enumerate() {
            let command = hook.get("command").and_then(Value::as_str).unwrap_or("");
            if command.starts_with(HOOK_PREFIX) {
                let timeout = hook.get("timeout").and_then(Value::as_u64).unwrap_or(0);
                return Some((
                    g,
                    h,
                    Hook {
                        event: event.into(),
                        command: command.into(),
                        timeout,
                    },
                ));
            }
        }
    }
    None
}

fn pretty(doc: &Value) -> String {
    let mut text = serde_json::to_string_pretty(doc).unwrap_or_default();
    text.push('\n');
    text
}

fn set_hook(doc: &mut Value, hook: &Hook) -> Result<(), String> {
    let entry = json!({"type": "command", "command": hook.command, "timeout": hook.timeout});
    let existing = find_hook(doc, &hook.event);
    let root = doc
        .as_object_mut()
        .ok_or("the settings file is not a JSON object")?;
    let hooks = root
        .entry("hooks")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("`hooks` is not an object")?;
    let groups = hooks
        .entry(hook.event.clone())
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or("the event's hooks are not a list")?;
    match existing {
        Some((g, h, _)) => groups[g]["hooks"][h] = entry,
        None => groups.push(json!({"hooks": [entry]})),
    }
    Ok(())
}

/// Removes FORJEN's hook and whatever it leaves empty. True when the document has nothing left.
fn unset_hook(doc: &mut Value, hook: &Hook) -> bool {
    let Some((g, h, _)) = find_hook(doc, &hook.event) else {
        return false;
    };
    let Some(root) = doc.as_object_mut() else {
        return false;
    };
    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        if let Some(groups) = hooks.get_mut(&hook.event).and_then(Value::as_array_mut) {
            if let Some(list) = groups[g].get_mut("hooks").and_then(Value::as_array_mut) {
                list.remove(h);
                if list.is_empty() {
                    groups.remove(g);
                }
            }
            if groups.is_empty() {
                hooks.remove(&hook.event);
            }
        }
        if hooks.is_empty() {
            root.remove("hooks");
        }
    }
    root.is_empty()
}

// --- planning -------------------------------------------------------------------------------------------------

pub struct Planner<'a> {
    pub root: &'a Path,
    pub lock: Option<&'a Lock>,
    pub mode: Mode,
    /// The path is under version control. In local mode FORJEN does not change such files.
    pub tracked: &'a dyn Fn(&str) -> bool,
    /// Files as earlier steps of the plan leave them.
    pub pending: std::cell::RefCell<BTreeMap<String, Option<String>>>,
}

impl Planner<'_> {
    fn owned(&self, item: &Item) -> Option<&Managed> {
        self.lock.and_then(|l| {
            l.files
                .iter()
                .find(|m| m.path == item.path && m.kind == item.kind && m.key == item.key)
        })
    }

    fn step(
        &self,
        item: &Item,
        action: Action,
        after: Option<String>,
        owned: Option<String>,
    ) -> Step {
        Step {
            path: item.path.clone(),
            kind: item.kind,
            action,
            source: item.source.clone(),
            key: item.key.clone(),
            after,
            owned,
        }
    }

    fn keep(&self, item: &Item, why: impl Into<String>, still_owned: Option<String>) -> Step {
        self.step(item, Action::Keep(why.into()), None, still_owned)
    }

    /// What it takes to make the repository hold `desired`, and to drop what the lock holds beyond it.
    pub fn plan(&self, desired: &[Item]) -> Plan {
        self.pending.borrow_mut().clear();
        let mut steps: Vec<Step> = desired.iter().map(|item| self.want(item)).collect();
        for managed in self.lock.map_or(&[][..], |l| l.files.as_slice()) {
            if !desired
                .iter()
                .any(|d| d.path == managed.path && d.kind == managed.kind && d.key == managed.key)
            {
                let step = self.drop(managed);
                self.remember(&step);
                steps.push(step);
            }
        }
        Plan { steps }
    }

    fn want(&self, item: &Item) -> Step {
        let current = match self.pending.borrow().get(&item.path) {
            Some(planned) => Ok(planned.clone()),
            None => read(self.root, &item.path),
        };
        let current = match current {
            Ok(current) => current,
            Err(why) => return self.keep(item, why, None),
        };
        let local_tracked =
            self.mode == Mode::Local && current.is_some() && (self.tracked)(&item.path);
        let step = match item.kind {
            ManagedKind::File => self.want_file(item, current, local_tracked),
            ManagedKind::Block => self.want_block(item, current, local_tracked),
            ManagedKind::JsonEntry => self.want_hook(item, current, local_tracked),
        };
        self.remember(&step);
        step
    }

    /// Later steps on the same file start from what earlier ones leave.
    fn remember(&self, step: &Step) {
        if matches!(
            step.action,
            Action::Create | Action::Update | Action::Remove
        ) {
            self.pending
                .borrow_mut()
                .insert(step.path.clone(), step.after.clone());
        }
    }

    fn want_file(&self, item: &Item, current: Option<String>, local_tracked: bool) -> Step {
        let wanted = sha256_hex(item.content.as_bytes());
        let owned = self.owned(item);
        let Some(current) = current else {
            return self.step(
                item,
                Action::Create,
                Some(item.content.clone()),
                Some(wanted),
            );
        };
        let now = sha256_hex(current.as_bytes());
        match owned {
            _ if now == wanted => self.step(
                item,
                if owned.is_some() {
                    Action::Unchanged
                } else {
                    Action::Adopt
                },
                None,
                Some(wanted),
            ),
            Some(_) if local_tracked => self.keep(
                item,
                "tracked file: local mode does not change files under version control",
                None,
            ),
            Some(managed) if managed.sha256 == now => self.step(
                item,
                Action::Update,
                Some(item.content.clone()),
                Some(wanted),
            ),
            Some(managed) => self.keep(
                item,
                "edited since FORJEN wrote it",
                Some(managed.sha256.clone()),
            ),
            None => self.keep(item, "exists and is not managed by FORJEN", None),
        }
    }

    fn want_block(&self, item: &Item, current: Option<String>, local_tracked: bool) -> Step {
        let body = normalize_body(&item.content);
        let wanted = sha256_hex(body.as_bytes());
        let owned = self.owned(item);
        let Some(current) = current else {
            return self.step(
                item,
                Action::Create,
                Some(with_block("", &body, "")),
                Some(wanted),
            );
        };
        let parts = match split_block(&current) {
            Ok(parts) => parts,
            Err(why) => return self.keep(item, why, owned.map(|m| m.sha256.clone())),
        };
        let now = parts.map(|(_, existing, _)| sha256_hex(existing.as_bytes()));
        if now.as_ref() == Some(&wanted) {
            return self.step(
                item,
                if owned.is_some() {
                    Action::Unchanged
                } else {
                    Action::Adopt
                },
                None,
                Some(wanted),
            );
        }
        if local_tracked {
            return self.keep(
                item,
                "tracked file: local mode does not change files under version control",
                None,
            );
        }
        match (parts, owned) {
            (None, _) => self.step(
                item,
                Action::Create,
                Some(with_block(&current, &body, "")),
                Some(wanted),
            ),
            (Some((before, _, after)), Some(managed)) if Some(&managed.sha256) == now.as_ref() => {
                self.step(
                    item,
                    Action::Update,
                    Some(with_block(before, &body, after)),
                    Some(wanted),
                )
            }
            (Some(_), Some(managed)) => self.keep(
                item,
                "the managed block was edited",
                Some(managed.sha256.clone()),
            ),
            (Some(_), None) => self.keep(
                item,
                "a managed block exists that this lock does not own",
                None,
            ),
        }
    }

    fn want_hook(&self, item: &Item, current: Option<String>, local_tracked: bool) -> Step {
        let Ok(hook) = serde_json::from_str::<Hook>(&item.content) else {
            return self.keep(item, "internal: malformed hook item", None);
        };
        let wanted = hook_identity(&hook);
        let owned = self.owned(item);
        let mut doc: Value = match &current {
            None => json!({}),
            Some(text) if text.trim().is_empty() => json!({}),
            Some(text) => match serde_json::from_str(text) {
                Ok(doc) => doc,
                Err(e) => {
                    return self.keep(
                        item,
                        format!("not valid JSON ({e})"),
                        owned.map(|m| m.sha256.clone()),
                    );
                }
            },
        };
        let existing = find_hook(&doc, &hook.event);
        let now = existing.as_ref().map(|(_, _, found)| hook_identity(found));
        if now.as_ref() == Some(&wanted) {
            return self.step(
                item,
                if owned.is_some() {
                    Action::Unchanged
                } else {
                    Action::Adopt
                },
                None,
                Some(wanted),
            );
        }
        if local_tracked {
            return self.keep(
                item,
                "tracked file: local mode does not change files under version control",
                None,
            );
        }
        if let (Some(found), Some(managed)) = (&now, owned) {
            if &managed.sha256 != found {
                return self.keep(
                    item,
                    "the hook entry was edited",
                    Some(managed.sha256.clone()),
                );
            }
        } else if now.is_some() {
            return self.keep(
                item,
                "a FORJEN hook exists that this lock does not own",
                None,
            );
        }
        if let Err(why) = set_hook(&mut doc, &hook) {
            return self.keep(item, why, None);
        }
        let action = if current.is_none() || now.is_none() {
            Action::Create
        } else {
            Action::Update
        };
        self.step(item, action, Some(pretty(&doc)), Some(wanted))
    }

    fn drop(&self, managed: &Managed) -> Step {
        let item = Item {
            path: managed.path.clone(),
            kind: managed.kind,
            content: String::new(),
            source: managed.source.clone(),
            key: managed.key.clone(),
        };
        let gone = |step: Step| Step {
            owned: None,
            ..step
        };
        let current = match self.pending.borrow().get(&managed.path) {
            Some(planned) => Ok(planned.clone()),
            None => read(self.root, &managed.path),
        };
        let current = match current {
            Ok(Some(current)) => current,
            Ok(None) => return gone(self.step(&item, Action::Unchanged, None, None)),
            Err(why) => return self.keep(&item, why, Some(managed.sha256.clone())),
        };
        let edited = |what: &str| self.keep(&item, format!("{what} since FORJEN wrote it"), None);
        match managed.kind {
            ManagedKind::File if sha256_hex(current.as_bytes()) == managed.sha256 => {
                self.step(&item, Action::Remove, None, None)
            }
            ManagedKind::File => edited("edited"),
            ManagedKind::Block => match split_block(&current) {
                Ok(Some((before, body, after)))
                    if sha256_hex(body.as_bytes()) == managed.sha256 =>
                {
                    let rest = format!(
                        "{}{}",
                        before.trim_end_matches('\n'),
                        if after.trim().is_empty() {
                            "\n".to_string()
                        } else {
                            format!("\n{}", after.trim_start_matches('\n'))
                        }
                    );
                    let rest = if rest.trim().is_empty() {
                        None
                    } else {
                        Some(rest)
                    };
                    Step {
                        after: rest,
                        ..self.step(&item, Action::Remove, None, None)
                    }
                }
                Ok(Some(_)) => edited("the managed block was edited"),
                Ok(None) => gone(self.step(&item, Action::Unchanged, None, None)),
                Err(why) => self.keep(&item, why, None),
            },
            ManagedKind::JsonEntry => {
                let Ok(mut doc) = serde_json::from_str::<Value>(&current) else {
                    return self.keep(&item, "not valid JSON", None);
                };
                match find_hook(&doc, &managed.key).map(|(_, _, hook)| hook) {
                    Some(hook) if hook_identity(&hook) == managed.sha256 => {
                        let empty = unset_hook(&mut doc, &hook);
                        Step {
                            after: (!empty).then(|| pretty(&doc)),
                            ..self.step(&item, Action::Remove, None, None)
                        }
                    }
                    Some(_) => edited("the hook entry was edited"),
                    None => gone(self.step(&item, Action::Unchanged, None, None)),
                }
            }
        }
    }
}

// --- applying -------------------------------------------------------------------------------------------------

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
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    found.sort();
    found
}

/// Carries out a plan and writes the lock. `extra` are further whole files to write in the same change
/// (the profile). Returns the lock as written.
pub fn apply(
    root: &Path,
    plan: &Plan,
    lock: Lock,
    extra: &[(String, String)],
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
    lock.files
        .sort_by(|a, b| (&a.path, &a.key).cmp(&(&b.path, &b.key)));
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
    writes.insert(
        crate::context::LOCK_FILE.into(),
        keep_lock.then_some(lock_text),
    );
    let mut entries = Vec::new();
    for (path, content) in &writes {
        let before = read(root, path)?;
        if before.as_ref() == content.as_ref() {
            continue;
        }
        entries.push(JournalEntry {
            path: path.clone(),
            before,
            after: content.as_ref().map(|c| sha256_hex(c.as_bytes())),
        });
    }
    if entries.is_empty() {
        return Ok(lock);
    }
    let journal = Journal {
        forjen: crate::context::VERSION.into(),
        at: crate::context::now(),
        what: what.into(),
        entries,
    };
    let name = format!("{:06}-{}.json", journals(journal_dir).len() + 1, what);
    write_atomic(
        &journal_dir.join(name),
        serde_json::to_string_pretty(&journal)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )?;
    for (path, content) in &writes {
        let full = safe::resolve(root, path)?;
        match content {
            Some(text) => write_atomic(&full, text.as_bytes())?,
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
        serde_json::from_str(&fs::read_to_string(&last).map_err(|e| e.to_string())?)
            .map_err(|e| format!("{}: {e}", last.display()))?;
    let mut out = RolledBack {
        what: journal.what.clone(),
        ..RolledBack::default()
    };
    for entry in &journal.entries {
        let current = read(root, &entry.path)?.map(|text| sha256_hex(text.as_bytes()));
        if current != entry.after {
            out.kept.push(entry.path.clone());
            continue;
        }
        let full = safe::resolve(root, &entry.path)?;
        match &entry.before {
            Some(text) => write_atomic(&full, text.as_bytes())?,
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

/// Keeps the given paths out of version control without touching any tracked file, through the
/// repository's own exclude list. An empty list removes FORJEN's entries.
pub fn exclude_locally(common_dir: &Path, paths: &[String]) -> Result<(), String> {
    const BEGIN: &str = "# forjen:begin";
    const END: &str = "# forjen:end";
    let file = common_dir.join("info").join("exclude");
    let current = fs::read_to_string(&file).unwrap_or_default();
    let mut kept: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in current.lines() {
        match line.trim() {
            BEGIN => inside = true,
            END => inside = false,
            _ if !inside => kept.push(line),
            _ => {}
        }
    }
    let mut text = kept.join("\n");
    if !text.is_empty() {
        text.push('\n');
    }
    if !paths.is_empty() {
        text.push_str(BEGIN);
        text.push('\n');
        for path in paths {
            text.push('/');
            text.push_str(path);
            text.push('\n');
        }
        text.push_str(END);
        text.push('\n');
    }
    if text != current {
        write_atomic(&file, text.as_bytes())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str, kind: ManagedKind, content: &str) -> Item {
        let key = if kind == ManagedKind::JsonEntry {
            "Stop".to_string()
        } else {
            String::new()
        };
        Item {
            path: path.into(),
            kind,
            content: content.into(),
            source: "core/test".into(),
            key,
        }
    }

    fn hook(agent: &str, timeout: u64) -> String {
        format!(r#"{{"event":"Stop","command":"forjen hook {agent} stop","timeout":{timeout}}}"#)
    }

    struct Repo {
        dir: tempfile::TempDir,
        journal: tempfile::TempDir,
    }

    impl Repo {
        fn new() -> Repo {
            Repo {
                dir: tempfile::tempdir().unwrap(),
                journal: tempfile::tempdir().unwrap(),
            }
        }

        fn write(&self, path: &str, text: &str) {
            let full = self.dir.path().join(path);
            fs::create_dir_all(full.parent().unwrap()).unwrap();
            fs::write(full, text).unwrap();
        }

        fn read(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.dir.path().join(path)).ok()
        }

        fn lock(&self) -> Option<Lock> {
            self.read("forjen.lock")
                .map(|text| Lock::from_json(&text).unwrap())
        }

        fn run(&self, desired: &[Item], mode: Mode, tracked: &[&str], what: &str) -> Plan {
            let lock = self.lock();
            let is_tracked = |p: &str| tracked.contains(&p);
            let plan = Planner {
                root: self.dir.path(),
                lock: lock.as_ref(),
                mode,
                tracked: &is_tracked,
                pending: Default::default(),
            }
            .plan(desired);
            apply(
                self.dir.path(),
                &plan,
                Lock::new("0.1.0", mode),
                &[],
                self.journal.path(),
                what,
            )
            .unwrap();
            plan
        }

        fn actions(plan: &Plan) -> Vec<(String, Action)> {
            plan.steps
                .iter()
                .map(|s| (s.path.clone(), s.action.clone()))
                .collect()
        }
    }

    fn desired() -> Vec<Item> {
        vec![
            item(
                "AGENTS.md",
                ManagedKind::Block,
                "Run `forjen verify` before you say a change is done.\n",
            ),
            item(
                ".claude/skills/forjen-start/SKILL.md",
                ManagedKind::File,
                "---\nname: forjen-start\n---\nbody\n",
            ),
            item(
                ".claude/settings.json",
                ManagedKind::JsonEntry,
                &hook("claude", 120),
            ),
        ]
    }

    #[test]
    fn installs_next_to_what_is_there_and_leaves_no_trace_when_removed() {
        let repo = Repo::new();
        repo.write("AGENTS.md", "# Project\n\nHouse rules.\n");
        repo.write(".claude/settings.json", "{\n  \"permissions\": {\"allow\": [\"Bash(ls)\"]},\n  \"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"./mine.sh\"}]}]}\n}\n");
        let before_agents = repo.read("AGENTS.md").unwrap();
        let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
        assert!(plan.steps.iter().all(|s| s.action == Action::Create));
        let agents = repo.read("AGENTS.md").unwrap();
        assert!(
            agents.starts_with("# Project\n\nHouse rules.\n\n<!-- forjen:begin"),
            "{agents}"
        );
        let settings: Value =
            serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
        assert_eq!(settings["permissions"]["allow"][0], "Bash(ls)");
        assert_eq!(
            settings["hooks"]["Stop"][0]["hooks"][0]["command"], "./mine.sh",
            "the user's hook is untouched"
        );
        assert_eq!(
            settings["hooks"]["Stop"][1]["hooks"][0]["command"],
            "forjen hook claude stop"
        );
        assert_eq!(repo.lock().unwrap().files.len(), 3);

        // A second run changes nothing.
        let again = repo.run(&desired(), Mode::Versioned, &[], "update");
        assert!(
            again.steps.iter().all(|s| s.action == Action::Unchanged),
            "{:?}",
            Repo::actions(&again)
        );

        // Uninstall removes exactly what was installed.
        repo.run(&[], Mode::Versioned, &[], "uninstall");
        assert_eq!(repo.read("AGENTS.md").unwrap(), before_agents);
        assert!(repo.read(".claude/skills/forjen-start/SKILL.md").is_none());
        assert!(
            !repo.dir.path().join(".claude/skills").exists(),
            "empty directories go too"
        );
        let settings: Value =
            serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
        assert_eq!(settings["hooks"]["Stop"].as_array().unwrap().len(), 1);
        assert!(repo.read("forjen.lock").is_none());
    }

    #[test]
    fn a_fresh_repository_gets_files_and_loses_them_on_uninstall() {
        let repo = Repo::new();
        repo.run(&desired(), Mode::Versioned, &[], "init");
        assert!(
            repo.read("AGENTS.md")
                .unwrap()
                .starts_with("<!-- forjen:begin")
        );
        repo.run(&[], Mode::Versioned, &[], "uninstall");
        assert!(repo.read("AGENTS.md").is_none() && repo.read(".claude/settings.json").is_none());
        assert_eq!(
            fs::read_dir(repo.dir.path()).unwrap().count(),
            0,
            "nothing is left behind"
        );
    }

    #[test]
    fn what_a_person_edited_is_kept() {
        let repo = Repo::new();
        repo.run(&desired(), Mode::Versioned, &[], "init");
        repo.write(".claude/skills/forjen-start/SKILL.md", "my own version\n");
        let agents = repo
            .read("AGENTS.md")
            .unwrap()
            .replace("before you say", "BEFORE you say");
        repo.write("AGENTS.md", &agents);
        let mut newer = desired();
        newer[0].content = "New wording.\n".into();
        newer[1].content = "new skill body\n".into();
        newer[2].content = hook("claude", 300);
        let plan = repo.run(&newer, Mode::Versioned, &[], "update");
        let kept: Vec<&str> = plan.kept().iter().map(|s| s.path.as_str()).collect();
        assert_eq!(kept, ["AGENTS.md", ".claude/skills/forjen-start/SKILL.md"]);
        assert_eq!(
            repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(),
            "my own version\n"
        );
        assert!(repo.read("AGENTS.md").unwrap().contains("BEFORE you say"));
        assert!(
            repo.read(".claude/settings.json")
                .unwrap()
                .contains("\"timeout\": 300"),
            "the untouched entry is updated"
        );
        // Uninstall leaves the edited ones in place.
        let plan = repo.run(&[], Mode::Versioned, &[], "uninstall");
        assert_eq!(plan.kept().len(), 2);
        assert_eq!(
            repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(),
            "my own version\n"
        );
    }

    #[test]
    fn two_hooks_share_one_settings_file() {
        let repo = Repo::new();
        let mut both = desired();
        both.push(Item { key: "SessionStart".into(), content: r#"{"event":"SessionStart","command":"forjen hook claude session-start","timeout":10}"#.into(), ..both[2].clone() });
        repo.run(&both, Mode::Versioned, &[], "init");
        let settings: Value =
            serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
        assert_eq!(
            settings["hooks"]["Stop"][0]["hooks"][0]["command"],
            "forjen hook claude stop"
        );
        assert_eq!(
            settings["hooks"]["SessionStart"][0]["hooks"][0]["timeout"],
            10
        );
        assert_eq!(
            repo.lock()
                .unwrap()
                .files
                .iter()
                .filter(|m| m.kind == ManagedKind::JsonEntry)
                .count(),
            2
        );
        // Dropping one of them leaves the other.
        repo.run(&desired(), Mode::Versioned, &[], "update");
        let settings: Value =
            serde_json::from_str(&repo.read(".claude/settings.json").unwrap()).unwrap();
        assert!(
            settings["hooks"].get("SessionStart").is_none() && settings["hooks"]["Stop"].is_array()
        );
        repo.run(&[], Mode::Versioned, &[], "uninstall");
        assert!(repo.read(".claude/settings.json").is_none());
    }

    #[test]
    fn a_file_forjen_did_not_create_is_never_overwritten() {
        let repo = Repo::new();
        repo.write(
            ".claude/skills/forjen-start/SKILL.md",
            "someone else's file\n",
        );
        let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
        assert!(matches!(plan.steps[1].action, Action::Keep(_)));
        assert_eq!(
            repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(),
            "someone else's file\n"
        );
        assert!(
            repo.lock()
                .unwrap()
                .entry(".claude/skills/forjen-start/SKILL.md")
                .is_none(),
            "not owned, so uninstall will not touch it"
        );
    }

    #[test]
    fn rollback_restores_the_previous_state() {
        let repo = Repo::new();
        repo.write("AGENTS.md", "# Project\n");
        repo.run(&desired(), Mode::Versioned, &[], "init");
        let mut newer = desired();
        newer[0].content = "Second wording.\n".into();
        repo.run(&newer, Mode::Versioned, &[], "update");
        assert!(repo.read("AGENTS.md").unwrap().contains("Second wording."));
        let back = rollback(repo.dir.path(), repo.journal.path())
            .unwrap()
            .unwrap();
        assert_eq!(back.what, "update");
        assert!(repo.read("AGENTS.md").unwrap().contains("before you say"));
        rollback(repo.dir.path(), repo.journal.path())
            .unwrap()
            .unwrap();
        assert_eq!(repo.read("AGENTS.md").unwrap(), "# Project\n");
        assert!(repo.read("forjen.lock").is_none() && repo.read(".claude/settings.json").is_none());
        assert!(
            rollback(repo.dir.path(), repo.journal.path())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn rollback_keeps_what_changed_since() {
        let repo = Repo::new();
        repo.run(&desired(), Mode::Versioned, &[], "init");
        repo.write(
            ".claude/skills/forjen-start/SKILL.md",
            "edited after init\n",
        );
        let back = rollback(repo.dir.path(), repo.journal.path())
            .unwrap()
            .unwrap();
        assert_eq!(back.kept, [".claude/skills/forjen-start/SKILL.md"]);
        assert_eq!(
            repo.read(".claude/skills/forjen-start/SKILL.md").unwrap(),
            "edited after init\n"
        );
        assert!(repo.read("AGENTS.md").is_none());
    }

    #[test]
    fn local_mode_does_not_change_tracked_files() {
        let repo = Repo::new();
        repo.write("AGENTS.md", "# Project\n");
        let plan = repo.run(&desired(), Mode::Local, &["AGENTS.md"], "init");
        assert!(matches!(plan.steps[0].action, Action::Keep(_)));
        assert_eq!(repo.read("AGENTS.md").unwrap(), "# Project\n");
        assert!(repo.read(".claude/skills/forjen-start/SKILL.md").is_some());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_written_through() {
        let repo = Repo::new();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("target.md"), "outside\n").unwrap();
        std::os::unix::fs::symlink(
            outside.path().join("target.md"),
            repo.dir.path().join("AGENTS.md"),
        )
        .unwrap();
        std::os::unix::fs::symlink(outside.path(), repo.dir.path().join(".claude")).unwrap();
        let plan = repo.run(&desired(), Mode::Versioned, &[], "init");
        assert!(
            plan.steps
                .iter()
                .all(|s| matches!(s.action, Action::Keep(_))),
            "{:?}",
            Repo::actions(&plan)
        );
        assert_eq!(
            fs::read_to_string(outside.path().join("target.md")).unwrap(),
            "outside\n"
        );
        assert_eq!(
            fs::read_dir(outside.path()).unwrap().count(),
            1,
            "nothing was written outside the repository"
        );
    }

    #[test]
    fn the_local_exclude_list_is_managed_as_a_block() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("info")).unwrap();
        fs::write(dir.path().join("info/exclude"), "# mine\n*.swp\n").unwrap();
        exclude_locally(
            dir.path(),
            &[
                "forjen.lock".into(),
                ".claude/skills/forjen-start/SKILL.md".into(),
            ],
        )
        .unwrap();
        let text = fs::read_to_string(dir.path().join("info/exclude")).unwrap();
        assert_eq!(
            text,
            "# mine\n*.swp\n# forjen:begin\n/forjen.lock\n/.claude/skills/forjen-start/SKILL.md\n# forjen:end\n"
        );
        exclude_locally(dir.path(), &[]).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path().join("info/exclude")).unwrap(),
            "# mine\n*.swp\n"
        );
    }
}

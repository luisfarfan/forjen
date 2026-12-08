//! Reading a pack from a directory. Every file under it is either part of the pack or a reason to refuse
//! the pack, said by name: nothing is left out quietly. Only a repository's own data (`.git`) and the
//! folder notes of macOS (`.DS_Store`) are passed over, and the docs say so.

use std::collections::BTreeMap;
use std::path::Path;

use forjen_static::safe;

/// Names passed over wherever they appear.
pub const PASSED_OVER: &[&str] = &[".git", ".DS_Store"];

/// More files than this is not a pack.
const MAX_FILES: usize = 20_000;

/// Why one file cannot be part of a pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Refusal {
    Link,
    Special,
    Unknown,
    TooLarge,
    NotText,
    Executable,
}

impl Refusal {
    fn says(self) -> String {
        match self {
            Refusal::Link => "links (a pack holds the files themselves)".into(),
            Refusal::Special => "not regular files".into(),
            Refusal::Unknown => "not a file a pack holds (pack.toml, remediation.toml, stacks/*.toml, guides/*.md, skills/<name>/SKILL.md \
                                and the files beside it, rules/<name>.md, commands/<name>.md)"
                .into(),
            Refusal::TooLarge => format!("larger than {} MiB", safe::MAX_FILE_BYTES / (1024 * 1024)),
            Refusal::NotText => "not UTF-8 text (images, archives, compiled files): a pack carries text".into(),
            Refusal::Executable => "executable: a pack is data and nothing in it is run (call a script through its interpreter, \
                                   or keep it with the installer of the team that owns it)"
                .into(),
        }
    }
}

/// What a walk of the pack found so far: the files taken, and those refused with their reason.
#[derive(Default)]
struct Found {
    files: BTreeMap<String, String>,
    refused: BTreeMap<Refusal, Vec<String>>,
}

impl Found {
    fn count(&self) -> usize {
        self.files.len() + self.refused.values().map(Vec::len).sum::<usize>()
    }

    /// Takes or refuses one file.
    fn file(&mut self, dir: &Path, path: String, meta: &std::fs::Metadata) {
        match judge(dir, &path, meta) {
            Ok(text) => {
                self.files.insert(path, text);
            }
            Err(why) => self.refused.entry(why).or_default().push(path),
        }
    }

    /// Every refusal, by reason, with the files named (the first twelve of each).
    fn refusal(self, dir: &Path) -> String {
        let mut out = format!("{} cannot be added as it is; nothing was left out quietly:", dir.display());
        for (why, mut paths) in self.refused {
            paths.sort();
            let shown: Vec<&str> = paths.iter().take(12).map(String::as_str).collect();
            let more = paths.len().saturating_sub(shown.len());
            out.push_str(&format!("\n  {} file(s) {}: {}", paths.len(), why.says(), shown.join(", ")));
            if more > 0 {
                out.push_str(&format!(" and {more} more"));
            }
        }
        out
    }
}

/// Reads one directory of the pack: its files are judged, its directories returned to be read next.
fn directory(dir: &Path, rel: &str, found: &mut Found) -> Result<Vec<String>, String> {
    let here = if rel.is_empty() { dir.to_path_buf() } else { dir.join(rel) };
    let mut below = Vec::new();
    for entry in std::fs::read_dir(&here).map_err(|e| format!("{}: {e}", here.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", here.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if PASSED_OVER.contains(&name.as_str()) {
            continue;
        }
        let path = if rel.is_empty() { name } else { format!("{rel}/{name}") };
        let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| format!("{path}: {e}"))?;
        if meta.is_dir() {
            below.push(path);
        } else {
            found.file(dir, path, &meta);
        }
        if found.count() > MAX_FILES {
            return Err(format!("{}: more than {MAX_FILES} files is not a pack", dir.display()));
        }
    }
    Ok(below)
}

/// Every file of the pack in `dir`, by its path in the pack, or every reason it is not one.
pub fn read(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut found = Found::default();
    let mut pending = vec![String::new()];
    while let Some(rel) = pending.pop() {
        pending.extend(directory(dir, &rel, &mut found)?);
    }
    if found.refused.is_empty() { Ok(found.files) } else { Err(found.refusal(dir)) }
}

fn judge(dir: &Path, path: &str, meta: &std::fs::Metadata) -> Result<String, Refusal> {
    if meta.file_type().is_symlink() {
        return Err(Refusal::Link);
    }
    if !meta.is_file() {
        return Err(Refusal::Special);
    }
    if !super::pack_file_allowed(path) {
        return Err(Refusal::Unknown);
    }
    if meta.len() > safe::MAX_FILE_BYTES {
        return Err(Refusal::TooLarge);
    }
    if executable(meta) {
        return Err(Refusal::Executable);
    }
    let bytes = std::fs::read(dir.join(path)).map_err(|_| Refusal::Special)?;
    if bytes.contains(&0) {
        return Err(Refusal::NotText);
    }
    String::from_utf8(bytes).map_err(|_| Refusal::NotText)
}

#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(dir: &Path, path: &str, bytes: &[u8]) {
        let full = dir.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, bytes).unwrap();
    }

    #[test]
    fn every_file_is_taken_or_named_as_the_reason_to_refuse() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "pack.toml", b"name = \"p\"\n");
        put(dir.path(), "skills/a/SKILL.md", b"---\nname: a\ndescription: d\n---\n");
        put(dir.path(), "skills/a/references/deep/er/still/fine.md", b"text");
        put(dir.path(), ".git/HEAD", b"ref");
        put(dir.path(), ".DS_Store", &[0, 1]);
        let read = read(dir.path()).unwrap();
        assert_eq!(read.keys().collect::<Vec<_>>(), ["pack.toml", "skills/a/SKILL.md", "skills/a/references/deep/er/still/fine.md"]);

        put(dir.path(), "skills/a/assets/photo.jpg", &[0xff, 0xd8, 0x00, 0x10]);
        put(dir.path(), "skills/a/notes.txt", &[0xc3, 0x28]);
        put(dir.path(), "README.md", b"not part of a pack");
        put(dir.path(), "skills/a/.hidden/x.md", b"x");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            put(dir.path(), "skills/a/scripts/run.sh", b"#!/bin/sh\n");
            std::fs::set_permissions(dir.path().join("skills/a/scripts/run.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
            std::os::unix::fs::symlink("SKILL.md", dir.path().join("skills/a/link.md")).unwrap();
        }
        let refused = super::read(dir.path()).unwrap_err();
        for said in ["photo.jpg", "notes.txt", "README.md", ".hidden/x.md", "not UTF-8 text", "nothing was left out quietly"] {
            assert!(refused.contains(said), "{said} in {refused}");
        }
        #[cfg(unix)]
        assert!(refused.contains("scripts/run.sh") && refused.contains("executable") && refused.contains("link.md") && refused.contains("links"));
    }
}

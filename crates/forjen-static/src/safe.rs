//! Reading a repository as untrusted input: paths stay inside the root, links are not followed, sizes
//! and counts are bounded, and nothing read is ever executed.

use std::fs;
use std::path::{Component, Path, PathBuf};

pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_FILES: usize = 200_000;

/// A repository-relative path with `/`, without `..`, absolute parts or empty segments.
pub fn relative(path: &str) -> Result<&str, String> {
    let clean = !path.contains('\0')
        && !path.contains('\\')
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if clean {
        Ok(path)
    } else {
        Err(format!("unsafe path {path:?}"))
    }
}

/// The absolute path of a file inside `root`, refusing links anywhere along the way.
pub fn resolve(root: &Path, path: &str) -> Result<PathBuf, String> {
    let mut full = root.to_path_buf();
    for segment in relative(path)?.split('/') {
        full.push(segment);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!("{path}: is or crosses a symbolic link"));
            }
            _ => {}
        }
    }
    Ok(full)
}

/// The text of a regular file inside `root`. None when it does not exist, is not a regular file, is
/// larger than `max_bytes` or is binary. Invalid UTF-8 is replaced, never rejected.
pub fn read_text(root: &Path, path: &str, max_bytes: u64) -> Option<String> {
    let full = resolve(root, path).ok()?;
    let meta = fs::symlink_metadata(&full).ok()?;
    if !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    let bytes = fs::read(&full).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Every regular file under `root`, for directories that are not git repositories. Links and hidden
/// directories are skipped; `skip` decides which directories are not entered.
pub fn walk(root: &Path, skip: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(if dir.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&dir)
        }) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let rel = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            if kind.is_dir() {
                if !name.starts_with('.') && !skip(&format!("{rel}/x")) {
                    pending.push(rel);
                }
            } else if kind.is_file() {
                out.push(rel);
                if out.len() >= MAX_FILES {
                    out.sort();
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        assert!(relative("src/a.py").is_ok());
        for bad in [
            "../a",
            "/etc/passwd",
            "a/../../b",
            "",
            "a//b",
            "a\\b",
            "a/",
            "./a",
            "a\0b",
        ] {
            assert!(relative(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret"), "top secret").unwrap();
        fs::write(dir.path().join("real.txt"), "hello").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("link.txt"))
            .unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("linked")).unwrap();
        assert_eq!(
            read_text(dir.path(), "real.txt", 100).as_deref(),
            Some("hello")
        );
        assert_eq!(read_text(dir.path(), "link.txt", 100), None);
        assert_eq!(read_text(dir.path(), "linked/secret", 100), None);
        assert_eq!(
            read_text(dir.path(), "real.txt", 3),
            None,
            "over the size limit"
        );
        fs::write(dir.path().join("bin"), [1u8, 0, 2]).unwrap();
        assert_eq!(read_text(dir.path(), "bin", 100), None);
        assert_eq!(walk(dir.path(), &|_| false), ["bin", "real.txt"]);
    }
}

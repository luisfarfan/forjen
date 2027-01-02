//! The `PATH` of what the desktop starts. macOS opens an app with the system's folders alone, and what
//! FORJEN starts in turn (the program that reaches another machine, a tool a check names) is usually in
//! a folder of the person's that only their shell adds.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// Where a person's own programs usually are, under their home folder.
const IN_HOME: [&str; 3] = [".local/bin", ".cargo/bin", ".orbstack/bin"];

/// Where they are for the whole machine: Homebrew on each architecture and on Linux, then the system's
/// own, which a missing `PATH` would leave out.
const ON_MACHINE: [&str; 5] = ["/opt/homebrew/bin", "/usr/local/bin", "/home/linuxbrew/.linuxbrew/bin", "/usr/bin", "/bin"];

/// The folders to look for a program in: those of `inherited`, in their order, then the usual ones it
/// lacks. Each once, and only absolute ones: the desktop's working folder is nobody's choice.
pub fn folders(inherited: Option<&OsStr>, home: Option<&Path>) -> Vec<PathBuf> {
    let own = inherited.map(|path| std::env::split_paths(path).collect::<Vec<_>>()).unwrap_or_default();
    let usual: &[&str] = if cfg!(unix) { &ON_MACHINE } else { &[] };
    let in_home = home.into_iter().flat_map(|home| IN_HOME.map(|dir| home.join(dir)));
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in own.into_iter().chain(in_home).chain(usual.iter().map(PathBuf::from)) {
        // A folder whose name holds the separator cannot be in a `PATH`.
        if dir.is_absolute() && !found.contains(&dir) && std::env::join_paths([&dir]).is_ok() {
            found.push(dir);
        }
    }
    found
}

/// [`folders`] of this process.
pub fn here() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    folders(std::env::var_os("PATH").as_deref(), home.as_deref())
}

/// The `PATH` given to every command the desktop runs.
pub fn for_commands() -> OsString {
    std::env::join_paths(here()).unwrap_or_default()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn joined(inherited: Option<&str>, home: Option<&str>) -> String {
        let dirs = folders(inherited.map(OsStr::new), home.map(Path::new));
        std::env::join_paths(dirs).unwrap().into_string().unwrap()
    }

    #[test]
    fn what_macos_gives_an_app_gains_the_usual_folders_after_its_own() {
        assert_eq!(
            joined(Some("/usr/bin:/bin:/usr/sbin:/sbin"), Some("/home/ana")),
            "/usr/bin:/bin:/usr/sbin:/sbin:/home/ana/.local/bin:/home/ana/.cargo/bin:/home/ana/.orbstack/bin:\
             /opt/homebrew/bin:/usr/local/bin:/home/linuxbrew/.linuxbrew/bin"
        );
    }

    #[test]
    fn the_person_s_order_is_kept_and_nothing_is_repeated() {
        let path = joined(Some("/usr/local/bin:/mine:/home/ana/.local/bin:/mine:/usr/bin"), Some("/home/ana"));
        assert!(path.starts_with("/usr/local/bin:/mine:/home/ana/.local/bin:/usr/bin:/home/ana/.cargo/bin:"), "{path}");
        let dirs: Vec<&str> = path.split(':').collect();
        let once: std::collections::BTreeSet<&&str> = dirs.iter().collect();
        assert_eq!(once.len(), dirs.len(), "{path}");
    }

    #[test]
    fn only_absolute_folders_and_only_ones_a_path_can_hold() {
        // An empty entry means the working folder.
        let path = joined(Some(":bin:./x:/mine:"), Some("relative"));
        assert!(path.split(':').all(|dir| dir.starts_with('/')), "{path}");
        assert!(path.starts_with("/mine:/opt/homebrew/bin:"), "{path}");
        assert!(joined(Some("/mine"), Some("/a:b")).starts_with("/mine:/opt/homebrew/bin:"));
    }

    #[test]
    fn without_a_path_the_system_s_folders_are_still_there() {
        let path = joined(None, None);
        assert!(path.ends_with(":/usr/bin:/bin"), "{path}");
    }
}

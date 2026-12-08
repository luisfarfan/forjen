//! The analysis cache: what the analyzer found in a file, kept on disk so that the next run does not parse
//! the same bytes again.
//!
//! An entry is keyed by everything the analysis depends on: the language definition (with the version of
//! this crate and a fingerprint of the grammars), what in the path changes the result (the grammar an
//! extension selects, whether the file is one the unused-import rule skips), the limits the analyzer ran
//! with, and the bytes of the file. Nothing else can change an analysis, so a hit is exact.
//!
//! The cache is only ever a shortcut. Any problem with it (no directory, a full disk, a corrupt entry, a
//! concurrent writer) is a miss, and the file is analyzed. Entries are written atomically. The directory is
//! bounded: past its cap the oldest entries (by modification time, which a hit refreshes) are removed.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use forjen_contract::analysis::Analysis;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::analyze::Limits;
use crate::lang::Lang;
use crate::packs::hex;

/// Changes when what an entry holds, or what its key means, changes shape.
const FORMAT: &str = "analysis-v1";
const MIB: u64 = 1024 * 1024;
const DEFAULT_MAX_BYTES: u64 = 512 * MIB;
/// Eviction leaves the cache at this share of its cap, so that it does not run again at the next write.
const KEEP_AFTER_EVICTION: f64 = 0.9;
/// A hit refreshes the entry's age only when it is older than this: one cheap call per entry per day.
const TOUCH_AFTER: Duration = Duration::from_secs(24 * 3600);
/// The size estimate is checked against the disk at least this often.
const ESTIMATE_STALE: Duration = Duration::from_secs(7 * 24 * 3600);
/// A temporary file older than this was left by a process that died.
const STRAY_TEMP: Duration = Duration::from_secs(3600);
const ESTIMATE_FILE: &str = ".size";

#[derive(Serialize)]
struct Stored<'a> {
    key: &'a str,
    analysis: &'a Analysis,
}

#[derive(Deserialize)]
struct Loaded {
    key: String,
    analysis: Analysis,
}

/// Where analyses are kept, and whether they may be read.
#[derive(Debug)]
pub struct Cache {
    /// `<cache dir>/analysis/v1`; None when the cache is off.
    root: Option<PathBuf>,
    /// False for `--fresh`: nothing is read, what is found is still written.
    read: bool,
    max_bytes: u64,
    /// Bytes this process added to the directory.
    wrote: AtomicU64,
    trimmed: AtomicBool,
}

impl Cache {
    pub fn off() -> Cache {
        Cache { root: None, read: false, max_bytes: 0, wrote: AtomicU64::new(0), trimmed: AtomicBool::new(false) }
    }

    /// A cache under `base`, which holds at most `max_bytes`. With `fresh` it is written but not read.
    pub fn at(base: &Path, max_bytes: u64, fresh: bool) -> Cache {
        Cache { root: Some(base.join("analysis").join("v1")), read: !fresh, max_bytes, wrote: AtomicU64::new(0), trimmed: AtomicBool::new(false) }
    }

    /// The cache the environment asks for: `FORJEN_CACHE=off` disables it, `FORJEN_CACHE_DIR` or
    /// `XDG_CACHE_HOME/forjen` or `~/.cache/forjen` is its place, `FORJEN_CACHE_MAX_MIB` its cap in MiB.
    pub fn from_env(fresh: bool) -> Cache {
        Cache::from_vars(fresh, &|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
    }

    fn from_vars(fresh: bool, var: &dyn Fn(&str) -> Option<String>) -> Cache {
        if var("FORJEN_CACHE").is_some_and(|v| matches!(v.to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no")) {
            return Cache::off();
        }
        let absolute = |value: String| Some(PathBuf::from(value)).filter(|p| p.is_absolute());
        let base = var("FORJEN_CACHE_DIR")
            .and_then(absolute)
            .or_else(|| var("XDG_CACHE_HOME").and_then(absolute).map(|dir| dir.join("forjen")))
            .or_else(|| var("HOME").and_then(absolute).map(|home| home.join(".cache").join("forjen")));
        let max = var("FORJEN_CACHE_MAX_MIB").and_then(|v| v.parse::<u64>().ok()).map_or(DEFAULT_MAX_BYTES, |mib| mib * MIB);
        base.map_or_else(Cache::off, |base| Cache::at(&base, max, fresh))
    }

    pub fn enabled(&self) -> bool {
        self.root.is_some()
    }

    /// The key of one file's analysis. None when the cache is off.
    pub fn key(&self, lang: &Lang, path: &str, text: &str, limits: &Limits) -> Option<String> {
        self.root.as_ref()?;
        let limits = format!("{}|{}|{}|{}", limits.max_bytes, limits.max_depth, limits.window_min_lines, limits.window_min_nodes);
        let mut hasher = Sha256::new();
        for part in [FORMAT, lang.digest.as_str(), lang.path_facts(path).as_str(), limits.as_str()] {
            hasher.update(part.as_bytes());
            hasher.update([0]);
        }
        hasher.update(text.as_bytes());
        Some(hex(&hasher.finalize()))
    }

    fn entry(&self, key: &str) -> Option<PathBuf> {
        Some(self.root.as_ref()?.join(key.get(..2)?).join(format!("{key}.json")))
    }

    /// The analysis kept under `key`, or None: not there, not readable, or not what the key says.
    pub fn get(&self, key: &str) -> Option<Analysis> {
        if !self.read {
            return None;
        }
        let path = self.entry(key)?;
        let loaded: Loaded = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        if loaded.key != key {
            return None;
        }
        refresh(&path);
        Some(loaded.analysis)
    }

    /// Keeps an analysis. A file that could not be analyzed is not kept: the reason may be a deadline.
    pub fn put(&self, key: &str, analysis: &Analysis) {
        if analysis.error.is_some() {
            return;
        }
        let Some(path) = self.entry(key) else {
            return;
        };
        let Ok(bytes) = serde_json::to_vec(&Stored { key, analysis }) else {
            return;
        };
        // Only growth counts towards the size estimate: rewriting an entry adds nothing.
        let before = fs::metadata(&path).map_or(0, |m| m.len());
        if write_atomically(&path, &bytes).is_ok() {
            self.wrote.fetch_add((bytes.len() as u64).saturating_sub(before), Ordering::Relaxed);
        }
    }

    /// Keeps the directory within its cap. Runs at most once per process and only if this process added
    /// something; the size is an estimate kept in a small file (what it was plus what was added) and the
    /// directory is scanned only when the estimate says the cap is exceeded, or is a week old.
    pub fn trim(&self) {
        let Some(root) = &self.root else {
            return;
        };
        let added = self.wrote.load(Ordering::Relaxed);
        if added == 0 || self.trimmed.swap(true, Ordering::Relaxed) {
            return;
        }
        let file = root.join(ESTIMATE_FILE);
        let known = fs::read_to_string(&file).ok().and_then(|text| text.trim().parse::<u64>().ok());
        let fresh = fs::metadata(&file).and_then(|m| m.modified()).ok().is_some_and(|at| age(at) < ESTIMATE_STALE);
        let total = match known {
            Some(known) if fresh && known + added <= self.max_bytes => known + added,
            _ => self.evict(root),
        };
        let _ = fs::write(&file, total.to_string());
    }

    /// Removes the oldest entries until the directory is under its cap; returns what it holds.
    fn evict(&self, root: &Path) -> u64 {
        let mut entries = scan(root);
        entries.retain(|e| {
            let stray = e.path.extension().is_some_and(|x| x == "tmp") && age(e.modified) > STRAY_TEMP;
            !(stray && fs::remove_file(&e.path).is_ok())
        });
        let mut total: u64 = entries.iter().map(|e| e.size).sum();
        if total <= self.max_bytes {
            return total;
        }
        entries.sort_by_key(|e| e.modified);
        let target = (self.max_bytes as f64 * KEEP_AFTER_EVICTION) as u64;
        for entry in entries {
            if total <= target {
                break;
            }
            if fs::remove_file(&entry.path).is_ok() {
                total -= entry.size;
            }
        }
        total
    }
}

struct OnDisk {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

fn scan(root: &Path) -> Vec<OnDisk> {
    let mut out = Vec::new();
    let Ok(shards) = fs::read_dir(root) else {
        return out;
    };
    for shard in shards.flatten().filter(|s| s.file_type().is_ok_and(|t| t.is_dir())) {
        for entry in fs::read_dir(shard.path()).into_iter().flatten().flatten() {
            if let Ok(meta) = entry.metadata().and_then(|m| if m.is_file() { Ok(m) } else { Err(std::io::ErrorKind::Other.into()) }) {
                out.push(OnDisk { path: entry.path(), size: meta.len(), modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) });
            }
        }
    }
    out
}

fn age(at: SystemTime) -> Duration {
    SystemTime::now().duration_since(at).unwrap_or_default()
}

/// A hit makes the entry young again, so that what is used survives eviction. Best effort.
fn refresh(path: &Path) {
    let old = fs::metadata(path).and_then(|m| m.modified()).ok().is_some_and(|at| age(at) > TOUCH_AFTER);
    if old && let Ok(file) = fs::File::open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

/// Writes to a temporary file in the same directory and renames it: a reader sees all of an entry or none.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("entry");
    let temp = dir.join(format!("{name}.{}.{}.tmp", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed)));
    let written = fs::File::create(&temp).and_then(|mut file| file.write_all(bytes)).and_then(|()| fs::rename(&temp, path));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_string())
    }

    #[test]
    fn the_environment_picks_the_place_and_can_turn_it_off() {
        let root = |c: &Cache| c.root.clone().unwrap();
        let explicit = Cache::from_vars(false, &vars(&[("FORJEN_CACHE_DIR", "/c"), ("XDG_CACHE_HOME", "/x"), ("HOME", "/h")]));
        assert_eq!(root(&explicit), Path::new("/c/analysis/v1"));
        let xdg = Cache::from_vars(false, &vars(&[("XDG_CACHE_HOME", "/x"), ("HOME", "/h")]));
        assert_eq!(root(&xdg), Path::new("/x/forjen/analysis/v1"));
        let home = Cache::from_vars(false, &vars(&[("HOME", "/h")]));
        assert_eq!(root(&home), Path::new("/h/.cache/forjen/analysis/v1"));
        assert!(!Cache::from_vars(false, &vars(&[("HOME", "/h"), ("FORJEN_CACHE", "off")])).enabled());
        assert!(!Cache::from_vars(false, &vars(&[("HOME", "relative")])).enabled(), "a relative place is no place");
        assert!(!Cache::from_vars(false, &vars(&[])).enabled());
        assert_eq!(Cache::from_vars(false, &vars(&[("HOME", "/h"), ("FORJEN_CACHE_MAX_MIB", "7")])).max_bytes, 7 * MIB);
        assert!(!Cache::from_vars(true, &vars(&[("HOME", "/h")])).read, "--fresh does not read");
    }

    fn sample(path: &str) -> Analysis {
        Analysis { path: path.into(), lang: "python".into(), code_lines: 3, ..Analysis::default() }
    }

    #[test]
    fn an_entry_round_trips_and_a_bad_one_is_a_miss() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::at(dir.path(), MIB, false);
        let key = "ab".repeat(32);
        assert!(cache.get(&key).is_none());
        cache.put(&key, &sample("a.py"));
        assert_eq!(cache.get(&key), Some(sample("a.py")));
        let path = cache.entry(&key).unwrap();
        fs::write(&path, b"{\"key\": \"ab").unwrap();
        assert!(cache.get(&key).is_none(), "a truncated entry is a miss");
        fs::write(&path, serde_json::to_vec(&Stored { key: "cd", analysis: &sample("a.py") }).unwrap()).unwrap();
        assert!(cache.get(&key).is_none(), "an entry under the wrong key is a miss");
        let broken = Analysis { error: Some("deadline".into()), ..sample("a.py") };
        let other = "cd".repeat(32);
        cache.put(&other, &broken);
        assert!(cache.get(&other).is_none(), "an analysis that failed is not kept");
        assert!(Cache::off().get(&key).is_none());
    }

    #[test]
    fn fresh_writes_but_does_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let key = "ef".repeat(32);
        Cache::at(dir.path(), MIB, true).put(&key, &sample("a.py"));
        assert!(Cache::at(dir.path(), MIB, true).get(&key).is_none());
        assert!(Cache::at(dir.path(), MIB, false).get(&key).is_some());
    }

    #[test]
    fn a_cache_that_cannot_be_written_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("file");
        fs::write(&blocker, "x").unwrap();
        let cache = Cache::at(&blocker, MIB, false);
        let key = "12".repeat(32);
        cache.put(&key, &sample("a.py"));
        assert!(cache.get(&key).is_none());
        cache.trim();
    }

    #[test]
    fn the_oldest_entries_go_first_and_only_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let keys: Vec<String> = (0..6).map(|n| format!("{n:02x}").repeat(32)).collect();
        let sizing = Cache::at(dir.path(), u64::MAX, false);
        sizing.put(&keys[0], &sample("a.py"));
        let size = fs::metadata(sizing.entry(&keys[0]).unwrap()).unwrap().len();
        // Room for four entries; eviction leaves 90% of that, which is three.
        let cache = Cache::at(dir.path(), size * 4, false);
        for (n, key) in keys.iter().enumerate() {
            cache.put(key, &sample("a.py"));
            let at = SystemTime::now() - Duration::from_secs(1000 - n as u64 * 100);
            fs::File::open(cache.entry(key).unwrap()).unwrap().set_modified(at).unwrap();
        }
        cache.trim();
        let kept: Vec<bool> = keys.iter().map(|k| cache.entry(k).unwrap().exists()).collect();
        assert_eq!(kept, [false, false, false, true, true, true], "the three oldest were removed");
        let again = Cache::at(dir.path(), size * 4, false);
        again.put(&keys[0], &sample("a.py"));
        again.trim();
        assert!(again.entry(&keys[3]).unwrap().exists(), "an estimate under the cap does not scan or remove");
    }

    #[test]
    fn a_hit_makes_an_old_entry_young_again() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::at(dir.path(), MIB, false);
        let key = "34".repeat(32);
        cache.put(&key, &sample("a.py"));
        let path = cache.entry(&key).unwrap();
        fs::File::open(&path).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3 * 24 * 3600)).unwrap();
        assert!(cache.get(&key).is_some());
        assert!(age(fs::metadata(&path).unwrap().modified().unwrap()) < Duration::from_secs(60));
    }
}

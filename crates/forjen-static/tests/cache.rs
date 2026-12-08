//! The analysis cache: a hit is exactly what analyzing would have given.

use std::fs;
use std::path::Path;

use forjen_static::analyze::{Limits, analyze_many};
use forjen_static::cache::Cache;
use forjen_static::lang::Languages;

const PYTHON: &str = "import os\nimport json\n\n\ndef load(raw):\n    unused = 1\n    return json.loads(raw)\n";
const TYPESCRIPT: &str = "import { a } from './a';\nexport function f(x: number): number {\n  return x + 1;\n}\n";
const RUST: &str = "pub fn add(a: i32, b: i32) -> i32 {\n    if a > b { a - b } else { a + b }\n}\n";

fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(p, t)| ((*p).to_string(), (*t).to_string())).collect()
}

fn entries(dir: &Path) -> usize {
    let root = dir.join("analysis").join("v1");
    fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|shard| shard.path().is_dir())
        .map(|shard| fs::read_dir(shard.path()).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).count())
        .sum()
}

#[test]
fn a_warm_run_is_identical_to_a_cold_one() {
    let langs = Languages::core();
    let sources = files(&[("src/a.py", PYTHON), ("web/b.ts", TYPESCRIPT), ("web/c.tsx", TYPESCRIPT), ("lib/d.rs", RUST)]);
    let limits = Limits::default();
    let uncached = analyze_many(&langs, &sources, &limits, &Cache::off());
    let dir = tempfile::tempdir().unwrap();
    let cold = analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, false));
    assert_eq!(entries(dir.path()), 4, "every analysis was kept");
    let warm = analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, false));
    assert_eq!(cold, uncached, "a cold run is what analyzing gives");
    assert_eq!(warm, uncached, "a warm run is what analyzing gives");
    assert!(!uncached["src/a.py"].counts.is_empty(), "the fixture has findings to lose");
}

#[test]
fn the_same_bytes_under_another_name_keep_their_own_path_and_facts() {
    let langs = Languages::core();
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::at(dir.path(), 1 << 30, false);
    let source = "import os\n\n\ndef run() -> int:\n    return 1\n";
    let limits = Limits::default();
    // An `__init__.py` is never judged for unused imports; the same bytes in another file are.
    let first = analyze_many(&langs, &files(&[("pkg/__init__.py", source), ("pkg/mod.py", source)]), &limits, &cache);
    assert_eq!(entries(dir.path()), 2, "the two files do not share an entry");
    assert!(!first["pkg/__init__.py"].counts.contains_key("unused-import"));
    assert_eq!(first["pkg/mod.py"].counts["unused-import"].len(), 1);
    // Warm, in the opposite order and under new names: each still gets its own answer and its own path.
    let second = analyze_many(&langs, &files(&[("other/mod.py", source), ("other/__init__.py", source)]), &limits, &cache);
    assert_eq!(entries(dir.path()), 2, "the facts are the same, so the entries are");
    assert!(!second["other/__init__.py"].counts.contains_key("unused-import"));
    assert_eq!(second["other/mod.py"].counts["unused-import"].len(), 1);
    assert_eq!(second["other/mod.py"].path, "other/mod.py");
    // The extension selects the grammar: the same bytes as .ts and .tsx are two entries.
    let ts = files(&[("a.ts", TYPESCRIPT), ("a.tsx", TYPESCRIPT)]);
    analyze_many(&langs, &ts, &limits, &cache);
    assert_eq!(entries(dir.path()), 4);
}

#[test]
fn what_the_analyzer_ran_with_is_part_of_the_key() {
    let langs = Languages::core();
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::at(dir.path(), 1 << 30, false);
    let sources = files(&[("a.py", PYTHON)]);
    analyze_many(&langs, &sources, &Limits::default(), &cache);
    analyze_many(&langs, &sources, &Limits { window_min_lines: 3, ..Limits::default() }, &cache);
    assert_eq!(entries(dir.path()), 2);
    let changed = files(&[("a.py", &format!("{PYTHON}\n"))]);
    analyze_many(&langs, &changed, &Limits::default(), &cache);
    assert_eq!(entries(dir.path()), 3, "other bytes are another entry");
}

#[test]
fn a_corrupt_entry_is_analyzed_again_and_repaired() {
    let langs = Languages::core();
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::at(dir.path(), 1 << 30, false);
    let sources = files(&[("a.py", PYTHON)]);
    let limits = Limits::default();
    let expected = analyze_many(&langs, &sources, &limits, &Cache::off());
    analyze_many(&langs, &sources, &limits, &cache);
    let key = cache.key(langs.for_path("a.py").unwrap(), "a.py", PYTHON, &limits).unwrap();
    let entry = dir.path().join("analysis/v1").join(&key[..2]).join(format!("{key}.json"));
    fs::write(&entry, "not json").unwrap();
    assert_eq!(analyze_many(&langs, &sources, &limits, &cache), expected);
    assert_eq!(analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, false)), expected, "the entry was rewritten");
    assert!(fs::read_to_string(&entry).unwrap().starts_with('{'));
}

#[test]
fn fresh_ignores_what_is_kept_and_refreshes_it() {
    let langs = Languages::core();
    let dir = tempfile::tempdir().unwrap();
    let sources = files(&[("a.py", PYTHON)]);
    let limits = Limits::default();
    let cache = Cache::at(dir.path(), 1 << 30, false);
    analyze_many(&langs, &sources, &limits, &cache);
    let key = cache.key(langs.for_path("a.py").unwrap(), "a.py", PYTHON, &limits).unwrap();
    let entry = dir.path().join("analysis/v1").join(&key[..2]).join(format!("{key}.json"));
    // Plant an entry that a read would believe: valid, under the right key, and wrong.
    let mut planted: serde_json::Value = serde_json::from_slice(&fs::read(&entry).unwrap()).unwrap();
    planted["analysis"]["code_lines"] = 999.into();
    fs::write(&entry, serde_json::to_vec(&planted).unwrap()).unwrap();
    let believed = analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, false));
    assert_eq!(believed["a.py"].code_lines, 999, "a normal run trusts the cache");
    let fresh = analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, true));
    assert_ne!(fresh["a.py"].code_lines, 999, "--fresh analyzes");
    let after = analyze_many(&langs, &sources, &limits, &Cache::at(dir.path(), 1 << 30, false));
    assert_eq!(after["a.py"].code_lines, fresh["a.py"].code_lines, "and leaves the right entry behind");
}

#[test]
fn the_cache_stays_within_its_cap() {
    let langs = Languages::core();
    let dir = tempfile::tempdir().unwrap();
    let limits = Limits::default();
    let many: Vec<(String, String)> = (0..40).map(|n| (format!("m{n}.py"), format!("{PYTHON}\nVALUE_{n} = {n}\n"))).collect();
    let probe = Cache::at(dir.path(), 1 << 30, false);
    analyze_many(&langs, &many[..1], &limits, &probe);
    let one = fs::read_dir(dir.path().join("analysis/v1"))
        .unwrap()
        .flatten()
        .find(|s| s.path().is_dir())
        .map(|s| fs::read_dir(s.path()).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum::<u64>());
    let cap = one.unwrap() * 10;
    let small = Cache::at(dir.path(), cap, false);
    analyze_many(&langs, &many, &limits, &small);
    assert!(entries(dir.path()) <= 10, "{} entries kept under a cap of ten", entries(dir.path()));
    assert!(entries(dir.path()) >= 5, "eviction stops when the cache is back under its cap");
}

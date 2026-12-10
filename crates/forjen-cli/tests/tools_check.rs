//! `forjen tools check` and the tools section of `forjen doctor`: the tools a profile requires
//! (`[tools.<name>]`), found on a `PATH` of scripts made here. FORJEN names none of them itself.

#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

struct Ran {
    code: i32,
    out: String,
    err: String,
}

fn script(bin: &Path, name: &str, body: &str) {
    let path = bin.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn world(profile: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("forjen.toml"), format!("schema = 1\n{profile}")).unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    script(
        &bin,
        "fake",
        r#"if [ "$1" = "self" ]; then echo '{"schema":"fake.self-check.v1","tool":"fake","installed":"1.4.0","latest":"1.5.0","update_available":true,"method":"homebrew","update_command":"brew upgrade fake","checked_at":"x","cached":false}'; else echo "fake 1.4.0 (abc)"; fi"#,
    );
    script(&bin, "old", "echo old v2.0.0");
    script(&bin, "quiet", "echo no version here");
    dir
}

fn forjen(dir: &Path, args: &[&str]) -> Ran {
    let out = Command::new(env!("CARGO_BIN_EXE_forjen"))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("HOME", dir.join("home"))
        .env("PATH", format!("{}:/usr/bin:/bin", dir.join("bin").display()))
        .env("FORJEN_HOME", dir.join("state"))
        .env("FORJEN_ISOLATED_ENGINE", dir.join("engine"))
        .env("FORJEN_RELEASE_API", "https://127.0.0.1:9/releases")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    Ran { code: out.status.code().unwrap_or(-1), out: String::from_utf8_lossy(&out.stdout).into(), err: String::from_utf8_lossy(&out.stderr).into() }
}

const PROFILE: &str = r#"
[tools.fake]
version = ">=1.2, <2"
install = "brew install example/tap/fake"

[tools.absent]
install = "brew install example/tap/absent"

[tools.old]
version = ">=3"
update = "manual"

[tools.forjen]
version = ">=0.6"
"#;

fn by_name<'a>(doc: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    doc["tools"].as_array().unwrap().iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("{name} missing from {doc}"))
}

#[test]
fn each_required_tool_is_found_and_judged_against_its_requirement() {
    let w = world(PROFILE);
    let ran = forjen(w.path(), &["tools", "check", "--json"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    let doc: serde_json::Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(doc["online"], false);
    assert_eq!(doc["problems"], 2);
    let fake = by_name(&doc, "fake");
    assert_eq!((fake["state"].as_str(), fake["version"].as_str()), (Some("ok"), Some("1.4.0")));
    let absent = by_name(&doc, "absent");
    assert_eq!(absent["state"], "missing");
    assert_eq!(absent["remedy"], "brew install example/tap/absent");
    let old = by_name(&doc, "old");
    assert_eq!((old["state"].as_str(), old["update"].as_str()), (Some("outdated"), Some("manual")));
    assert_eq!(by_name(&doc, "forjen")["state"], "ok", "FORJEN judges its own version without running anything");

    let text = forjen(w.path(), &["tools", "check"]);
    assert!(text.out.contains("ok tool fake (needs >=1.2, <2): 1.4.0") && text.out.contains("!! tool absent"), "{}", text.out);
    let doctor = forjen(w.path(), &["doctor"]);
    assert!(doctor.out.contains("!! tool absent: not on PATH: brew install example/tap/absent"), "{}", doctor.out);
}

#[test]
fn online_asks_each_tool_for_its_latest_release() {
    let w = world("[tools.fake]\nversion = \">=1\"\n\n[tools.quiet]\n");
    let ran = forjen(w.path(), &["tools", "check", "--online", "--json"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let doc: serde_json::Value = serde_json::from_str(&ran.out).unwrap();
    let fake = by_name(&doc, "fake");
    assert_eq!((fake["latest"].as_str(), fake["update_available"].as_bool()), (Some("1.5.0"), Some(true)));
    assert!(fake["remedy"].as_str().unwrap().contains("brew upgrade fake"), "{fake}");
    let quiet = by_name(&doc, "quiet");
    assert_eq!(quiet["state"], "ok", "no requirement: found is enough");
    assert!(quiet["remedy"].as_str().unwrap().contains("cannot say"), "{quiet}");
}

#[test]
fn a_tool_with_no_version_to_judge_is_a_problem_only_under_a_requirement() {
    let w = world("[tools.quiet]\nversion = \"^1\"\n");
    let ran = forjen(w.path(), &["tools", "check", "--json"]);
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("unknown-version"), "{}", ran.out);
}

#[test]
fn a_harness_without_tools_requires_none() {
    let w = world("");
    let ran = forjen(w.path(), &["tools", "check"]);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("requires no tool"), "{}", ran.out);
}

#[test]
fn a_requirement_that_does_not_parse_is_refused_with_the_profile() {
    for bad in ["[tools.fake]\nversion = \"newest\"\n", "[tools.Fake]\n", "[tools.fake]\nupdate = \"always\"\n", "[tools.fake]\nchannel = \"x\"\n"] {
        let w = world(bad);
        let ran = forjen(w.path(), &["tools", "check"]);
        assert_eq!(ran.code, 126, "{bad}: {}{}", ran.out, ran.err);
        assert!(ran.err.contains("forjen.toml") || ran.err.contains("tools"), "{bad}: {}", ran.err);
    }
}

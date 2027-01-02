//! What the desktop starts finds the person's programs when the app was opened with the system's `PATH`
//! alone, as macOS opens it. Each case runs this same test again in a process with that environment:
//! the environment of a process is shared by its tests.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use forjen_desktop_core::exec::{CancelToken, Flow};
use forjen_desktop_core::gateway::{Cli, Gateway, locate_binary};
use forjen_desktop_core::request::Request;

/// Set in the process that stands for the app: what the program started must say.
const AS_APP: &str = "DESKTOP_PATH_TEST_EXPECTS";

fn program(file: &Path, script: &str) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Asks the `forjen` of this process's `HOME`, which starts `vmctl` by its name.
fn as_app(expected: &str) {
    let gateway = Cli { binary: locate_binary(None).expect("the forjen of this home"), env: vec![] };
    let answer = gateway.ask(&Request::Version, &CancelToken::new()).unwrap();
    assert_eq!(String::from_utf8_lossy(&answer.stdout).trim(), expected, "{}", String::from_utf8_lossy(&answer.stderr));
    let mut lines = Vec::new();
    let followed = gateway.follow(&Request::Version, &CancelToken::new(), &mut |line| {
        lines.push(line.to_owned());
        Flow::Continue
    });
    assert_eq!((followed, lines), (Ok(Some(0)), vec![expected.to_owned()]), "what is followed finds it too");
}

fn open_app(name: &str, home: &Path, path: &str, expected: &str) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env_clear()
        .env("HOME", home)
        .env("PATH", path)
        .env(AS_APP, expected)
        .current_dir("/")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_program_only_in_a_folder_of_the_person_s_is_found() {
    if let Ok(expected) = std::env::var(AS_APP) {
        return as_app(&expected);
    }
    let home = tempfile::tempdir().unwrap();
    program(&home.path().join(".local/bin/forjen"), "exec vmctl");
    program(&home.path().join(".orbstack/bin/vmctl"), "echo reached");
    open_app("a_program_only_in_a_folder_of_the_person_s_is_found", home.path(), "/usr/bin:/bin:/usr/sbin:/sbin", "reached");
}

#[test]
fn the_person_s_own_path_goes_first() {
    if let Ok(expected) = std::env::var(AS_APP) {
        return as_app(&expected);
    }
    let home = tempfile::tempdir().unwrap();
    program(&home.path().join(".local/bin/forjen"), "exec vmctl");
    program(&home.path().join(".orbstack/bin/vmctl"), "echo usual");
    program(&home.path().join("mine/vmctl"), "echo mine");
    let path = format!("/usr/bin:/bin:{}", home.path().join("mine").display());
    open_app("the_person_s_own_path_goes_first", home.path(), &path, "mine");
}

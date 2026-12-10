//! `forjen tools check`: the tools a harness requires (`[tools.<name>]` in `forjen.toml`), each found on
//! `PATH` and its `--version` judged against the requirement. FORJEN names no tool of its own accord and
//! installs or updates none: it reports, and prints the command the harness or the tool gives.

use std::collections::BTreeMap;
use std::time::Duration;

use forjen_contract::exit;
use forjen_contract::lifecycle::{ToolRequirement, ToolStatus, ToolsReport, UpdatePolicy, Version, VersionReq, version_in};

use super::{run_within, which};
use crate::context::{Ctx, VERSION};

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const SELF_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Where one tool stands, without the network.
pub fn judge(name: &str, wanted: &ToolRequirement) -> ToolStatus {
    let mut status = ToolStatus {
        name: name.into(),
        required: wanted.version.clone(),
        update: wanted.update.as_str().into(),
        state: "ok".into(),
        path: None,
        version: None,
        latest: None,
        update_available: None,
        remedy: String::new(),
    };
    let install =
        || wanted.install.clone().unwrap_or_else(|| format!("install {name} (the harness gives no command: add `install` to [tools.{name}])"));
    let found = if name == "forjen" { Some((super::detect().exe, Some(VERSION.to_string()))) } else { which(name).map(|p| (p, None)) };
    let Some((path, known)) = found else {
        status.state = "missing".into();
        status.remedy = install();
        return status;
    };
    status.path = Some(path.display().to_string());
    let printed = known.or_else(|| run_within(&path, &["--version"], VERSION_TIMEOUT).ok().map(|ran| format!("{}\n{}", ran.stdout, ran.stderr)));
    let version = printed.as_deref().and_then(version_in);
    status.version = version.as_ref().map(Version::to_string);
    let Some(req) = wanted.version.as_deref() else {
        return status;
    };
    // A requirement that does not parse was refused when the profile was read.
    let holds = VersionReq::parse(req).ok().zip(version.as_ref()).map(|(req, v)| req.matches(v));
    match holds {
        Some(true) => {}
        Some(false) => {
            status.state = "outdated".into();
            status.remedy = format!("{name} {} does not meet {req}: {}", status.version.as_deref().unwrap_or("?"), install());
        }
        None => {
            status.state = "unknown-version".into();
            status.remedy = format!("`{name} --version` printed no version to judge against {req}");
        }
    }
    status
}

/// Asks the tool itself whether a newer release is out (`<tool> self check --json`), when it can say.
fn ask_online(status: &mut ToolStatus, policy: UpdatePolicy) {
    let answer = if status.name == "forjen" {
        super::release::latest(false)
            .ok()
            .map(|(latest, ..)| (latest.clone(), Version::parse(&latest) > Version::parse(VERSION), "forjen self update".to_string()))
    } else {
        status.path.as_deref().and_then(|path| {
            let ran = run_within(std::path::Path::new(path), &["self", "check", "--json"], SELF_CHECK_TIMEOUT).ok().filter(|r| r.code == Some(0))?;
            let value: serde_json::Value = serde_json::from_str(&ran.stdout).ok()?;
            let latest = value.get("latest")?.as_str()?.to_string();
            let available = value.get("update_available")?.as_bool()?;
            let command = value.get("update_command").and_then(|c| c.as_str()).unwrap_or_default().to_string();
            Some((latest, available, command))
        })
    };
    let Some((latest, available, command)) = answer else {
        if status.path.is_some() {
            status.remedy = join(&status.remedy, &format!("{} cannot say whether a newer release is out (no `self check --json`)", status.name));
        }
        return;
    };
    status.latest = Some(latest.clone());
    status.update_available = Some(available);
    if available {
        let said = match policy {
            UpdatePolicy::Notify => format!("{} {latest} is available: {command}", status.name),
            UpdatePolicy::Pin => format!("{} {latest} is available; the harness pins this tool: not suggested", status.name),
            UpdatePolicy::Manual => format!("{} {latest} is available; the harness leaves its update to a person", status.name),
        };
        status.remedy = join(&status.remedy, &said);
    }
}

fn join(first: &str, second: &str) -> String {
    if first.is_empty() { second.to_string() } else { format!("{first}; {second}") }
}

pub fn report(tools: &BTreeMap<String, ToolRequirement>, online: bool) -> ToolsReport {
    let mut statuses = Vec::new();
    for (name, wanted) in tools {
        let mut status = judge(name, wanted);
        if online {
            ask_online(&mut status, wanted.update);
        }
        statuses.push(status);
    }
    let problems = statuses.iter().filter(|s| s.state != "ok").count() as u32;
    ToolsReport { schema: forjen_contract::SCHEMA, forjen: VERSION.into(), online, tools: statuses, problems }
}

/// The line `doctor` and `tools check` print for one tool.
pub fn line(status: &ToolStatus) -> String {
    let wanted = status.required.as_deref().map_or(String::new(), |r| format!(" (needs {r})"));
    let found = match (&status.version, &status.path) {
        (Some(v), _) => v.to_string(),
        (None, Some(_)) => "found".into(),
        (None, None) => "not on PATH".into(),
    };
    let remedy = if status.remedy.is_empty() { String::new() } else { format!(": {}", status.remedy) };
    format!("tool {}{wanted}: {found}{remedy}", status.name)
}

pub fn check(ctx: &Ctx, online: bool, json: bool) -> Result<i32, String> {
    let tools = ctx.profile()?.map(|p| p.tools).unwrap_or_default();
    let report = report(&tools, online);
    if json {
        println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
    } else if report.tools.is_empty() {
        println!("This harness requires no tool ([tools.<name>] in forjen.toml).");
    } else {
        for status in &report.tools {
            println!("  {} {}", if status.state == "ok" { "ok" } else { "!!" }, line(status));
        }
    }
    Ok(if report.problems == 0 { exit::PASS } else { exit::FAIL })
}

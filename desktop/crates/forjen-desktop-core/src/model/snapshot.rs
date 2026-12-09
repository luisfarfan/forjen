//! `forjen engine snapshot`: one machine as admission sees it. Every figure FORJEN could not measure is
//! absent here too, and `host.unknown` says why.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::run::{Resource, Run};

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Host {
    pub id: String,
    pub platform: String,
    pub cores: u32,
    pub load1: Option<f64>,
    pub cpu_busy: Option<f64>,
    pub total_mb: Option<u64>,
    pub available_mb: Option<u64>,
    pub swap_used_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub pressure: Option<f64>,
    pub shared_mb: Option<u64>,
    pub oom_kills: Option<u64>,
    pub limited_by: String,
    pub unknown: Vec<String>,
}

impl Host {
    /// Memory in use, as a share of the total, when both are known.
    pub fn memory_used_share(&self) -> Option<f64> {
        let (total, available) = (self.total_mb?, self.available_mb?);
        (total > 0).then(|| 1.0 - available as f64 / total as f64)
    }
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Admits {
    pub workers: u32,
    #[serde(default)]
    pub reason: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Capacity {
    pub slots_used: u32,
    pub slots_total: u32,
    pub interactive_used: u32,
    pub interactive_total: u32,
    pub workers: u32,
    pub reserved_mb: u64,
    pub resources_mb: u64,
    pub disk_promised_mb: u64,
    pub tmpfs_promised_mb: u64,
    pub peers_mb: u64,
    pub exclusive: BTreeMap<String, String>,
    pub admits: BTreeMap<String, Admits>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Pause {
    pub since: f64,
    pub until: f64,
    #[serde(default)]
    pub actor: String,
}

/// An operation the queue recorded, the desktop's among them.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Operation {
    pub id: String,
    pub action: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub requested: f64,
    pub state: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct ForeignRun {
    pub pid: i32,
    #[serde(default)]
    pub user: String,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Queue {
    pub dir: String,
    pub scope: String,
    pub foreign: Vec<ForeignRun>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Snapshot {
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub captured: f64,
    #[serde(default)]
    pub role: String,
    /// False on a machine that never ran FORJEN: nothing is wrong, there is no history yet.
    #[serde(default)]
    pub ledger: bool,
    #[serde(default)]
    pub queue: Queue,
    pub host: Host,
    #[serde(default)]
    pub capacity: Capacity,
    #[serde(default)]
    pub pause: Option<Pause>,
    #[serde(default)]
    pub active: Vec<Run>,
    #[serde(default)]
    pub recent: Vec<Run>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub operations: Vec<Operation>,
    /// The machines this queue reaches by name (FORJEN 0.4.1, `snapshot-remotes`).
    #[serde(default)]
    pub remotes: Vec<String>,
}

impl Snapshot {
    pub fn waiting(&self) -> impl Iterator<Item = &Run> {
        self.active.iter().filter(|r| r.state.known().is_some_and(|s| s.is_waiting()))
    }

    pub fn running(&self) -> impl Iterator<Item = &Run> {
        self.active.iter().filter(|r| !r.state.known().is_some_and(|s| s.is_waiting()))
    }

    pub fn is_paused(&self, now: f64) -> bool {
        self.pause.as_ref().is_some_and(|p| p.until <= 0.0 || p.until > now)
    }

    /// Resources whose cleanup could not be proven.
    pub fn pending_cleanup(&self) -> usize {
        self.active.iter().chain(&self.recent).filter(|r| r.cleanup == "pending").count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_without_a_ledger_reads_as_empty_not_broken() {
        let s: Snapshot = serde_json::from_str(r#"{"schema":1,"ledger":false,"host":{"id":"m","cores":4}}"#).unwrap();
        assert!(!s.ledger);
        assert_eq!(s.host.available_mb, None);
        assert_eq!(s.host.memory_used_share(), None);
        assert_eq!(s.waiting().count(), 0);
    }

    #[test]
    fn memory_share_needs_both_figures() {
        let host = Host { total_mb: Some(1000), available_mb: Some(250), ..Default::default() };
        assert_eq!(host.memory_used_share(), Some(0.75));
    }

    #[test]
    fn waiting_and_running_are_told_apart() {
        let s: Snapshot = serde_json::from_str(
            r#"{"host":{},"active":[{"id":"aaaa","state":"queued"},{"id":"bbbb","state":"running"},{"id":"cccc","state":"held"}]}"#,
        )
        .unwrap();
        assert_eq!(s.waiting().count(), 2);
        assert_eq!(s.running().count(), 1);
    }
}

/// `forjen engine reservations`: what this engine holds, for another engine on the machine to count.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Reservations {
    pub reserved_mb: u64,
    pub workers: u32,
}

/// `forjen doctor --json` (`doctor-report`, FORJEN 0.4.1).
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DoctorReport {
    pub forjen: String,
    pub os: String,
    pub arch: String,
    pub checks: Vec<DoctorCheck>,
    pub problems: u32,
}

#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct DoctorCheck {
    pub ok: bool,
    pub text: String,
}

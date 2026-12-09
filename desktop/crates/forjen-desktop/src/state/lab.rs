//! The improvement lab's documents (FORJEN 0.4.0).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_desktop_core::gateway::Capabilities;
use forjen_desktop_core::model::lab::{
    ExperimentResult, FleetReport, LabReport, Opportunities, PackCatalog, PackHistory, PackLint, PerfReport, Proposal,
};
use forjen_desktop_core::source::Source;
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

/// One of the lab's documents, to read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabDoc {
    Report,
    Perf,
    Proposals,
    Fleet,
    Opportunities,
    Packs,
}

/// What a lab document is read for: what FORJEN offers, the period, the fleet manifest, the pack.
pub struct Scope {
    pub caps: Option<Capabilities>,
    pub days: u32,
    pub manifest: Option<PathBuf>,
    pub pack: Option<String>,
}

#[derive(Default)]
pub struct Lab {
    pub report: Source<LabReport>,
    pub perf: Source<PerfReport>,
    pub proposals: Source<Vec<Proposal>>,
    pub fleet: Source<FleetReport>,
    pub lint: Source<PackLint>,
    pub opportunities: Source<Opportunities>,
    pub packs: Source<PackCatalog>,
    /// The versions kept of each pack, read when the pack is opened.
    pub pack_history: BTreeMap<String, Source<PackHistory>>,
    /// What `fleet apply` would do (its dry run), before the person confirms it.
    pub fleet_plan: Source<String>,
    /// Experiments compared in this session, by file, newest comparison kept.
    pub experiments: BTreeMap<PathBuf, Source<ExperimentResult>>,
    /// One proposal with its evaluation (the fingerprint a reviewer pins), by id.
    pub proposal: BTreeMap<String, Source<serde_json::Value>>,
    /// The catalogue arrived before any pack was chosen: look for opportunities once it is known.
    pub want_opportunities: bool,
}

impl Lab {
    pub fn has(&self, doc: LabDoc) -> bool {
        match doc {
            LabDoc::Report => self.report.value().is_some(),
            LabDoc::Perf => self.perf.value().is_some(),
            LabDoc::Proposals => self.proposals.value().is_some(),
            LabDoc::Fleet => self.fleet.value().is_some(),
            LabDoc::Opportunities => self.opportunities.value().is_some(),
            LabDoc::Packs => self.packs.value().is_some(),
        }
    }

    /// Reads `doc` again. Nothing is asked before FORJEN said what it offers.
    pub fn refresh(&mut self, doc: LabDoc, scope: Scope, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Scope { caps, days, manifest, pack } = scope;
        let Some(caps) = caps else { return };
        let now = SystemTime::now;
        match doc {
            LabDoc::Report => {
                self.report.begin();
                let key = format!("lab:{days}");
                reader.fetch_latest("lab", key, cx, move |c, k| c.lab_report(&caps, days, k), move |hub, r| hub.lab.report.settle(r, now()));
            }
            LabDoc::Perf => {
                self.perf.begin();
                let key = format!("perf:{days}");
                reader.fetch_latest("perf", key, cx, move |c, k| c.perf_report(&caps, days, k), move |hub, r| hub.lab.perf.settle(r, now()));
            }
            LabDoc::Proposals => {
                self.proposals.begin();
                reader.fetch_latest(
                    "proposals",
                    "proposals".into(),
                    cx,
                    move |c, k| c.proposals(&caps, k),
                    move |hub, r| hub.lab.proposals.settle(r, now()),
                );
            }
            // Found per pack: none is asked before a pack is known.
            LabDoc::Opportunities => {
                let Some(pack) = pack else { return };
                self.opportunities.begin();
                let key = format!("opportunities:{days}:{pack}");
                reader.fetch_latest(
                    "opportunities",
                    key,
                    cx,
                    move |c, k| c.opportunities(&caps, days, &pack, k),
                    move |hub, r| hub.lab.opportunities.settle(r, now()),
                );
            }
            LabDoc::Packs => {
                self.packs.begin();
                reader.fetch_latest(
                    "packs",
                    "packs".into(),
                    cx,
                    move |c, k| c.pack_catalog(&caps, k),
                    move |hub, r| {
                        hub.lab.packs.settle(r, now());
                        // Opportunities waited for a pack to look in.
                        hub.lab.want_opportunities = matches!(hub.lab.opportunities, Source::Idle);
                    },
                );
            }
            LabDoc::Fleet => self.refresh_fleet(caps, manifest, reader, cx),
        }
    }

    /// The fleet needs a manifest; without one, say whether this FORJEN could read it at all.
    fn refresh_fleet(&mut self, caps: Capabilities, manifest: Option<PathBuf>, reader: &mut Reader, cx: &mut Context<Hub>) {
        match manifest {
            Some(manifest) => {
                self.fleet.begin();
                let key = format!("fleet:{}", manifest.display());
                reader.fetch_latest("fleet", key, cx, move |c, k| c.fleet(&caps, &manifest, k), |hub, r| hub.lab.fleet.settle(r, SystemTime::now()));
            }
            None => {
                if let Err(missing) = caps.require("fleet-report") {
                    self.fleet.settle(Err(missing), SystemTime::now());
                }
            }
        }
    }

    /// The versions kept of `pack`.
    pub fn refresh_pack_history(&mut self, pack: &str, caps: Option<Capabilities>, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.pack_history.entry(pack.to_owned()).or_default().begin();
        let (p, p2) = (pack.to_owned(), pack.to_owned());
        reader.fetch_latest(
            &format!("pack-history:{pack}"),
            format!("pack-history:{pack}"),
            cx,
            move |c, k| c.pack_history(&caps, &p, k),
            move |hub, r| hub.lab.pack_history.entry(p2).or_default().settle(r, SystemTime::now()),
        );
    }

    /// What `fleet apply` would do with `manifest`.
    pub fn refresh_fleet_plan(&mut self, manifest: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.fleet_plan.begin();
        let m = manifest.to_path_buf();
        reader.fetch_latest(
            "fleet-plan",
            format!("fleet-plan:{}", manifest.display()),
            cx,
            move |c, k| c.fleet_dry_run(&m, k),
            |hub, r| hub.lab.fleet_plan.settle(r, SystemTime::now()),
        );
    }

    /// Compares an experiment written down before (TOML) against the runs of the last `days`.
    pub fn compare(&mut self, file: &Path, days: u32, caps: Option<Capabilities>, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.experiments.entry(file.to_path_buf()).or_default().begin();
        let (f, f2) = (file.to_path_buf(), file.to_path_buf());
        reader.fetch_latest(
            &format!("experiment:{}", file.display()),
            format!("experiment:{}:{days}", file.display()),
            cx,
            move |c, k| c.experiment(&caps, &f, days, k),
            move |hub, r| hub.lab.experiments.entry(f2).or_default().settle(r, SystemTime::now()),
        );
    }

    /// One proposal with its evaluation.
    pub fn refresh_proposal(&mut self, id: &str, caps: Option<Capabilities>, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.proposal.entry(id.to_owned()).or_default().begin();
        let (i, i2) = (id.to_owned(), id.to_owned());
        reader.fetch_latest(
            &format!("proposal:{id}"),
            format!("proposal:{id}"),
            cx,
            move |c, k| c.proposal(&caps, &i, k),
            move |hub, r| hub.lab.proposal.entry(i2).or_default().settle(r, SystemTime::now()),
        );
    }
}

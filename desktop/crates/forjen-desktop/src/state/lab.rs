//! The improvement lab's documents (FORJEN 0.4.0).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_desktop_core::gateway::Capabilities;
use forjen_desktop_core::model::FlowReport;
use forjen_desktop_core::model::lab::{
    ExperimentResult, FleetReport, LabReport, Opportunities, PackCatalog, PackHistory, PackLint, PerfReport, Proposal,
};
use forjen_desktop_core::source::Source;
use gpui_kit::{AsyncApp, Context, PathPromptOptions, WeakEntity};

use super::reader::Reader;
use crate::hub::Hub;

/// The runs an experiment is compared against.
pub const EXPERIMENT_DAYS: u32 = 30;

/// One of the lab's documents, to read again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabDoc {
    Report,
    Perf,
    Proposals,
    Fleet,
    Opportunities,
    Packs,
    /// How verification is spent on this machine (`flow-report`, 0.6.0).
    Flow,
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
    pub flow: Source<FlowReport>,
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
    /// The pack open in Skills and Governance.
    pub selected_pack: Option<String>,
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
            LabDoc::Flow => self.flow.value().is_some(),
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
                reader.fetch_latest("lab", key, cx, move |c, k| c.lab().lab_report(&caps, days, k), move |hub, r| hub.lab.report.settle(r, now()));
            }
            LabDoc::Perf => {
                self.perf.begin();
                let key = format!("perf:{days}");
                reader.fetch_latest("perf", key, cx, move |c, k| c.lab().perf_report(&caps, days, k), move |hub, r| hub.lab.perf.settle(r, now()));
            }
            LabDoc::Proposals => {
                self.proposals.begin();
                reader.fetch_latest(
                    "proposals",
                    "proposals".into(),
                    cx,
                    move |c, k| c.lab().proposals(&caps, k),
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
                    move |c, k| c.lab().opportunities(&caps, days, &pack, k),
                    move |hub, r| hub.lab.opportunities.settle(r, now()),
                );
            }
            LabDoc::Packs => {
                self.packs.begin();
                reader.fetch_latest(
                    "packs",
                    "packs".into(),
                    cx,
                    move |c, k| c.lab().pack_catalog(&caps, k),
                    move |hub, r| {
                        hub.lab.packs.settle(r, now());
                        // Opportunities waited for a pack to look in.
                        hub.lab.want_opportunities = matches!(hub.lab.opportunities, Source::Idle);
                    },
                );
            }
            LabDoc::Flow => {
                self.flow.begin();
                let key = format!("flow:{days}");
                reader.fetch_latest("flow", key, cx, move |c, k| c.lab().flow(&caps, days, k), move |hub, r| hub.lab.flow.settle(r, now()));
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
                reader.fetch_latest(
                    "fleet",
                    key,
                    cx,
                    move |c, k| c.lab().fleet(&caps, &manifest, k),
                    |hub, r| hub.lab.fleet.settle(r, SystemTime::now()),
                );
            }
            None => {
                if let Err(missing) = caps.require("fleet-report") {
                    self.fleet.settle(Err(missing), SystemTime::now());
                }
            }
        }
    }

    /// The pack opportunities are looked for in: the one open, else the first installed pack that has
    /// skills (the embedded `core` pack has none).
    pub fn opportunity_pack(&self) -> Option<String> {
        self.selected_pack.clone().or_else(|| self.packs.value()?.packs.iter().find(|p| !p.skills.is_empty()).map(|p| p.name.clone()))
    }

    /// Asks the person for an experiment file (TOML, written down before the change) and compares it
    /// against the runs of the last 30 days. Reading it changes nothing.
    pub fn pick_experiment(cx: &mut Context<Hub>) {
        let picked =
            cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Compare experiment".into()) });
        cx.spawn(async move |this: WeakEntity<Hub>, cx: &mut AsyncApp| {
            let Ok(Ok(Some(paths))) = picked.await else { return };
            let Some(file) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |hub, cx| {
                let caps = hub.caps.value().cloned();
                hub.lab.compare(&file, EXPERIMENT_DAYS, caps, &mut hub.reader, cx);
                cx.notify();
            });
        })
        .detach();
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
            move |c, k| c.lab().pack_history(&caps, &p, k),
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
            move |c, k| c.lab().fleet_dry_run(&m, k),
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
            move |c, k| c.lab().experiment(&caps, &f, days, k),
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
            move |c, k| c.lab().proposal(&caps, &i, k),
            move |hub, r| hub.lab.proposal.entry(i2).or_default().settle(r, SystemTime::now()),
        );
    }
}

//! The improvement lab's documents (FORJEN 0.4.0).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::{Capabilities, Shared};
use forjen_desktop_core::model::FlowReport;
use forjen_desktop_core::model::lab::{
    ExperimentResult, FleetReport, LabReport, Opportunities, PackCatalog, PackHistory, PackLint, PerfReport, Proposal,
};
use forjen_desktop_core::request::Org;
use forjen_desktop_core::source::{Problem, Source};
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
    pub manifest: Option<FleetManifest>,
    pub pack: Option<String>,
    /// The organization chosen: the lab's organization-wide reads (analysis, opportunities, flow) are
    /// made as it, and an answer for another is dropped.
    pub org: Option<Org>,
}

/// A fleet manifest, and the organization it is read as when it is that organization's harness's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetManifest {
    pub path: PathBuf,
    /// Some for the `fleet.toml` of the chosen organization's harness: read with `FORJEN_ORG`, and changed
    /// by `forjen harness update`, not applied from here.
    pub org: Option<Org>,
}

/// The fleet Governance shows: the manifest named in Settings, else the `fleet.toml` the chosen
/// organization's harness declares (the file `forjen harness` itself reads), else none. Resolved when
/// the organization or the settings change (`follow_manifest`), never while drawing.
pub fn fleet_manifest(hub: &Hub) -> Option<PathBuf> {
    hub.lab.manifest.as_ref().map(|m| m.path.clone())
}

/// Whether the fleet in view is the chosen organization's harness's (`FleetManifest::org`).
pub fn fleet_of_harness(hub: &Hub) -> bool {
    hub.lab.manifest.as_ref().is_some_and(|m| m.org.is_some())
}

/// The fleet manifest in view, with the organization it is read as.
pub fn fleet_scope(hub: &Hub) -> Option<FleetManifest> {
    hub.lab.manifest.clone()
}

/// Resolves the fleet manifest again after the organization or the settings changed; the fleet and its
/// preview of another manifest are forgotten, so an apply is never confirmed on another's dry run.
pub fn follow_manifest(hub: &mut Hub) {
    let named = hub.settings.fleet_manifest.clone().map(|path| FleetManifest { path, org: None });
    let now = named.or_else(|| {
        let path = hub.org.harness_root()?.join("fleet.toml");
        path.is_file().then(|| FleetManifest { path, org: hub.org.org() })
    });
    if now != hub.lab.manifest {
        hub.lab.forget_fleet();
        hub.lab.manifest = now;
    }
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
    /// What `fleet apply` would do (its dry run) with the manifest it was asked of, before the person
    /// confirms it.
    pub fleet_plan: Source<(PathBuf, String)>,
    /// The fleet manifest in view (`fleet_manifest`).
    manifest: Option<FleetManifest>,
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
    /// Forgets what the lab read as the organization before (its analysis, opportunities, flow, and its
    /// packs: their names are in its namespace).
    pub fn forget_org_reads(&mut self) {
        self.report = Source::Idle;
        self.opportunities = Source::Idle;
        self.flow = Source::Idle;
        self.packs = Source::Idle;
        self.pack_history.clear();
        self.selected_pack = None;
    }

    /// Forgets the fleet and its preview: they were of another manifest.
    pub fn forget_fleet(&mut self) {
        self.fleet = Source::Idle;
        self.fleet_plan = Source::Idle;
    }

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
        let Scope { caps, days, manifest, pack, org } = scope;
        let Some(caps) = caps else { return };
        let now = SystemTime::now;
        match doc {
            LabDoc::Report => {
                self.report.begin();
                let key = format!("lab:{org:?}:{days}");
                let job = move |c: &Shared, o: Option<&Org>, k: &CancelToken| c.lab_as(o).lab_report(&caps, days, k);
                fetch_as_org("lab", key, org, reader, cx, job, |hub| &mut hub.lab.report);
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
                let key = format!("opportunities:{org:?}:{days}:{pack}");
                let job = move |c: &Shared, o: Option<&Org>, k: &CancelToken| c.lab_as(o).opportunities(&caps, days, &pack, k);
                fetch_as_org("opportunities", key, org, reader, cx, job, |hub| &mut hub.lab.opportunities);
            }
            LabDoc::Packs => {
                self.packs.begin();
                // Pack names live in the organization's namespace: read as it, they are the names its
                // opportunities and history answer to.
                let asked = org.clone();
                reader.fetch_latest(
                    "packs",
                    format!("packs:{org:?}"),
                    cx,
                    move |c, k| c.lab_as(org.as_ref()).pack_catalog(&caps, k),
                    move |hub, r| {
                        if hub.org.org() != asked {
                            return;
                        }
                        hub.lab.packs.settle(r, now());
                        // Opportunities waited for a pack to look in.
                        hub.lab.want_opportunities = matches!(hub.lab.opportunities, Source::Idle);
                    },
                );
            }
            LabDoc::Flow => {
                self.flow.begin();
                let key = format!("flow:{org:?}:{days}");
                let job = move |c: &Shared, o: Option<&Org>, k: &CancelToken| c.lab_as(o).flow(&caps, days, k);
                fetch_as_org("flow", key, org, reader, cx, job, |hub| &mut hub.lab.flow);
            }
            LabDoc::Fleet => self.refresh_fleet(caps, manifest, reader, cx),
        }
    }

    /// The fleet needs a manifest; without one, say whether this FORJEN could read it at all.
    fn refresh_fleet(&mut self, caps: Capabilities, manifest: Option<FleetManifest>, reader: &mut Reader, cx: &mut Context<Hub>) {
        match manifest {
            Some(manifest) => {
                self.fleet.begin();
                let key = format!("fleet:{:?}:{}", manifest.org, manifest.path.display());
                let asked = manifest.clone();
                reader.fetch_latest(
                    "fleet",
                    key,
                    cx,
                    move |c, k| match &manifest.org {
                        Some(org) => c.org(org).fleet(&caps, &manifest.path, k),
                        None => c.lab().fleet(&caps, &manifest.path, k),
                    },
                    // A fleet of an organization no longer chosen is not shown for the one chosen now.
                    move |hub, r| {
                        if hub.lab.manifest.as_ref() == Some(&asked) {
                            hub.lab.fleet.settle(r, SystemTime::now());
                        }
                    },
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
    pub fn refresh_pack_history(&mut self, pack: &str, caps: Option<Capabilities>, org: Option<Org>, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.pack_history.entry(pack.to_owned()).or_default().begin();
        let (p, p2) = (pack.to_owned(), pack.to_owned());
        let asked = org.clone();
        reader.fetch_latest(
            &format!("pack-history:{pack}"),
            format!("pack-history:{org:?}:{pack}"),
            cx,
            move |c, k| c.lab_as(org.as_ref()).pack_history(&caps, &p, k),
            move |hub, r| {
                if hub.org.org() == asked {
                    hub.lab.pack_history.entry(p2).or_default().settle(r, SystemTime::now());
                }
            },
        );
    }

    /// What `fleet apply` would do with `manifest`.
    pub fn refresh_fleet_plan(&mut self, manifest: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.fleet_plan.begin();
        let (m, asked) = (manifest.to_path_buf(), manifest.to_path_buf());
        reader.fetch_latest(
            "fleet-plan",
            format!("fleet-plan:{}", manifest.display()),
            cx,
            move |c, k| c.lab().fleet_dry_run(&m, k).map(|text| (m, text)),
            // The preview of another manifest never stands for this one's apply.
            move |hub, r| {
                if fleet_manifest(hub).as_ref() == Some(&asked) {
                    hub.lab.fleet_plan.settle(r, SystemTime::now());
                }
            },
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

/// Reads one of the lab's organization-wide documents as `org`; the answer is kept only while `org` is
/// still the organization chosen (a late answer for another is dropped).
fn fetch_as_org<T: Send + 'static>(
    slot: &str,
    key: String,
    org: Option<Org>,
    reader: &mut Reader,
    cx: &mut Context<Hub>,
    job: impl FnOnce(&Shared, Option<&Org>, &CancelToken) -> Result<T, Problem> + Send + 'static,
    place: fn(&mut Hub) -> &mut Source<T>,
) {
    let asked = org.clone();
    reader.fetch_latest(
        slot,
        key,
        cx,
        move |c, k| job(c, org.as_ref(), k),
        move |hub, r| {
            if hub.org.org() == asked {
                place(hub).settle(r, SystemTime::now());
            }
        },
    );
}

/// Foundation › Harness shows what each repository receives: from the harness's fleet, read once.
pub fn ensure_harness_fleet(hub: &mut Hub, cx: &mut Context<Hub>) {
    if fleet_of_harness(hub) && matches!(hub.lab.fleet, Source::Idle) {
        hub.refresh_lab(LabDoc::Fleet, cx);
    }
}

/// The repository whose approvals and policy Packs & fleet shows: the one named in Settings, else the
/// project chosen, else the organization's harness (where its policy lives).
pub fn policy_repo(hub: &Hub) -> Option<std::path::PathBuf> {
    hub.settings.governance_repo.clone().or_else(|| hub.selected_project.clone()).or_else(|| hub.org.harness_root().map(std::path::Path::to_path_buf))
}

/// What the agents' work says, for the Overview: one short read (`lab analyze`), as the organization
/// chosen, unless it is read or on its way.
pub fn ensure_report(hub: &mut Hub, cx: &mut Context<Hub>) {
    if !hub.lab.has(LabDoc::Report) && !hub.lab.report.is_loading() {
        hub.refresh_lab(LabDoc::Report, cx);
    }
}

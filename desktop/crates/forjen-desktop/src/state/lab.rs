//! The improvement lab's documents (FORJEN 0.4.0).

use std::path::PathBuf;
use std::time::SystemTime;

use forjen_desktop_core::gateway::Capabilities;
use forjen_desktop_core::model::lab::{FleetReport, LabReport, PackLint, PerfReport, Proposal};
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
}

#[derive(Default)]
pub struct Lab {
    pub report: Source<LabReport>,
    pub perf: Source<PerfReport>,
    pub proposals: Source<Vec<Proposal>>,
    pub fleet: Source<FleetReport>,
    pub lint: Source<PackLint>,
}

impl Lab {
    pub fn has(&self, doc: LabDoc) -> bool {
        match doc {
            LabDoc::Report => self.report.value().is_some(),
            LabDoc::Perf => self.perf.value().is_some(),
            LabDoc::Proposals => self.proposals.value().is_some(),
            LabDoc::Fleet => self.fleet.value().is_some(),
        }
    }

    /// Reads `doc` again. Nothing is asked before FORJEN said what it offers.
    pub fn refresh(
        &mut self,
        doc: LabDoc,
        caps: Option<Capabilities>,
        days: u32,
        manifest: Option<PathBuf>,
        reader: &mut Reader,
        cx: &mut Context<Hub>,
    ) {
        let Some(caps) = caps else { return };
        let now = SystemTime::now;
        match doc {
            LabDoc::Report => {
                self.report.begin();
                reader.fetch("lab".into(), cx, move |c, k| c.lab_report(&caps, days, k), move |hub, r| hub.lab.report.settle(r, now()));
            }
            LabDoc::Perf => {
                self.perf.begin();
                reader.fetch("perf".into(), cx, move |c, k| c.perf_report(&caps, days, k), move |hub, r| hub.lab.perf.settle(r, now()));
            }
            LabDoc::Proposals => {
                self.proposals.begin();
                reader.fetch("proposals".into(), cx, move |c, k| c.proposals(&caps, k), move |hub, r| hub.lab.proposals.settle(r, now()));
            }
            LabDoc::Fleet => self.refresh_fleet(caps, manifest, reader, cx),
        }
    }

    /// The fleet needs a manifest; without one, say whether this FORJEN could read it at all.
    fn refresh_fleet(&mut self, caps: Capabilities, manifest: Option<PathBuf>, reader: &mut Reader, cx: &mut Context<Hub>) {
        match manifest {
            Some(manifest) => {
                self.fleet.begin();
                reader.fetch("fleet".into(), cx, move |c, k| c.fleet(&caps, &manifest, k), |hub, r| hub.lab.fleet.settle(r, SystemTime::now()));
            }
            None => {
                if let Err(missing) = caps.require("fleet-report") {
                    self.fleet.settle(Err(missing), SystemTime::now());
                }
            }
        }
    }
}

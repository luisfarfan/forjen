//! What the desktop knows about each repository, and how it reads it again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_contract::mutation::MutationReport;
use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::Capabilities;
use forjen_desktop_core::gateway::Shared;
use forjen_desktop_core::model::{ApprovalState, CheckReport, PipelineMap, VelocityReport, VerifyReport};
use forjen_desktop_core::request::AdoptionMode;
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

#[derive(Default)]
pub struct Repo {
    pub check: Source<CheckReport>,
    pub lint: Source<VerifyReport>,
    pub approval: Source<ApprovalState>,
    /// What `init` would write, and in which mode it was asked.
    pub plan: Source<(AdoptionMode, String)>,
    pub verdict: Source<VerifyReport>,
    pub mutation: Source<MutationReport>,
    /// Delivery measured from its history (`velocity-report`, 0.6.0).
    pub velocity: Source<VelocityReport>,
    /// What its CI/CD declares (`pipeline-map`, 0.6.0).
    pub pipelines: Source<PipelineMap>,
}

#[derive(Default)]
pub struct Repos {
    known: HashMap<PathBuf, Repo>,
    /// Bumped when everything is forgotten: an answer to a read started before is dropped.
    generation: u64,
}

/// Where one document lives in a `Repo`.
type Slot<T> = fn(&mut Repo) -> &mut Source<T>;

impl Repos {
    pub fn get(&self, path: &Path) -> Option<&Repo> {
        self.known.get(path)
    }

    fn entry(&mut self, path: PathBuf) -> &mut Repo {
        self.known.entry(path).or_default()
    }

    /// Forgets everything read: after a change, each screen reads again what it shows.
    pub fn clear(&mut self) {
        self.known.clear();
        self.generation += 1;
    }

    fn read<T, J>(&mut self, path: &Path, what: &str, reader: &mut Reader, cx: &mut Context<Hub>, slot: Slot<T>, job: J)
    where
        T: Send + 'static,
        J: FnOnce(&Shared, &Path, &CancelToken) -> Result<T, Problem> + Send + 'static,
    {
        slot(self.entry(path.to_path_buf())).begin();
        let (p, q, generation) = (path.to_path_buf(), path.to_path_buf(), self.generation);
        reader.fetch(
            format!("{what}:{generation}:{}", path.display()),
            cx,
            move |c, k| job(c, &p, k),
            move |hub, r| {
                if hub.repos.generation == generation {
                    slot(hub.repos.entry(q)).settle(r, SystemTime::now());
                }
            },
        );
    }

    /// The analyses that only read: check, static verify, approval.
    pub fn refresh(&mut self, path: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "check", reader, cx, |r| &mut r.check, |c, p, k| c.check(p, false, k));
        self.read(path, "lint", reader, cx, |r| &mut r.lint, |c, p, k| c.verify_static(p, k));
        self.read(path, "approval", reader, cx, |r| &mut r.approval, |c, p, k| c.approval(p, k));
    }

    /// Delivery over the last `days`, from the repository's history. Nothing is asked before FORJEN said
    /// what it offers.
    pub fn refresh_velocity(&mut self, path: &Path, caps: Option<Capabilities>, days: u32, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.read(path, "velocity", reader, cx, |r| &mut r.velocity, move |c, p, k| c.lab().velocity(&caps, p, days, k));
    }

    /// The repository's pipelines, read from its files; nothing runs.
    pub fn refresh_pipelines(&mut self, path: &Path, caps: Option<Capabilities>, reader: &mut Reader, cx: &mut Context<Hub>) {
        let Some(caps) = caps else { return };
        self.read(path, "pipelines", reader, cx, |r| &mut r.pipelines, move |c, p, k| c.lab().pipelines(&caps, p, k));
    }

    /// What `forjen init` would write, without writing it.
    pub fn refresh_plan(&mut self, path: &Path, mode: AdoptionMode, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "plan", reader, cx, |r| &mut r.plan, move |c, p, k| c.init_plan(p, mode, k).map(|text| (mode, text)));
    }

    /// A gate or a mutation run was confirmed and sent: its slot shows it as running.
    pub fn started(&mut self, path: &Path, mutation: bool) {
        let repo = self.entry(path.to_path_buf());
        if mutation { repo.mutation.begin() } else { repo.verdict.begin() }
    }

    /// What a confirmed gate or mutation run reported (it went through the operations and their record).
    pub fn reported(&mut self, path: &Path, verdict: Option<VerifyReport>, mutation: Option<MutationReport>) {
        let at = SystemTime::now();
        let repo = self.entry(path.to_path_buf());
        if let Some(report) = verdict {
            repo.verdict.settle(Ok(report), at);
        }
        if let Some(report) = mutation {
            repo.mutation.settle(Ok(report), at);
        }
    }

    /// A gate or mutation run that came back without a report.
    pub fn failed(&mut self, path: &Path, mutation: bool, problem: Problem) {
        let repo = self.entry(path.to_path_buf());
        let slot = if mutation { &mut repo.mutation as &mut dyn Settle } else { &mut repo.verdict };
        slot.fail(problem);
    }
}

/// Settles a slot with a problem, whatever its document.
trait Settle {
    fn fail(&mut self, problem: Problem);
}

impl<T> Settle for Source<T> {
    fn fail(&mut self, problem: Problem) {
        self.settle(Err(problem), SystemTime::now());
    }
}

//! What the desktop knows about each repository, and how it reads it again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use forjen_contract::mutation::MutationReport;
use forjen_desktop_core::exec::CancelToken;
use forjen_desktop_core::gateway::Shared;
use forjen_desktop_core::model::{ApprovalState, CheckReport, VerifyReport};
use forjen_desktop_core::source::{Problem, Source};
use gpui_kit::Context;

use super::reader::Reader;
use crate::hub::Hub;

#[derive(Default)]
pub struct Repo {
    pub check: Source<CheckReport>,
    pub lint: Source<VerifyReport>,
    pub approval: Source<ApprovalState>,
    pub plan: Source<String>,
    pub verdict: Source<VerifyReport>,
    pub mutation: Source<MutationReport>,
}

#[derive(Default)]
pub struct Repos(HashMap<PathBuf, Repo>);

/// Where one document lives in a `Repo`.
type Slot<T> = fn(&mut Repo) -> &mut Source<T>;

impl Repos {
    pub fn get(&self, path: &Path) -> Option<&Repo> {
        self.0.get(path)
    }

    fn entry(&mut self, path: PathBuf) -> &mut Repo {
        self.0.entry(path).or_default()
    }

    /// Forgets everything read: after a change, each screen reads again what it shows.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    fn read<T, J>(&mut self, path: &Path, what: &str, reader: &mut Reader, cx: &mut Context<Hub>, slot: Slot<T>, job: J)
    where
        T: Send + 'static,
        J: FnOnce(&Shared, &Path, &CancelToken) -> Result<T, Problem> + Send + 'static,
    {
        slot(self.entry(path.to_path_buf())).begin();
        let (p, q) = (path.to_path_buf(), path.to_path_buf());
        reader.fetch(
            format!("{what}:{}", path.display()),
            cx,
            move |c, k| job(c, &p, k),
            move |hub, r| slot(hub.repos.entry(q)).settle(r, SystemTime::now()),
        );
    }

    /// The analyses that only read: check, static verify, approval.
    pub fn refresh(&mut self, path: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "check", reader, cx, |r| &mut r.check, |c, p, k| c.check(p, false, k));
        self.read(path, "lint", reader, cx, |r| &mut r.lint, |c, p, k| c.verify_static(p, k));
        self.read(path, "approval", reader, cx, |r| &mut r.approval, |c, p, k| c.approval(p, k));
    }

    /// What `forjen init` would write, without writing it.
    pub fn refresh_plan(&mut self, path: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "plan", reader, cx, |r| &mut r.plan, |c, p, k| c.init_plan(p, k));
    }

    /// The full quality gate: the repository's approved commands, through the engine. Long.
    pub fn run_gate(&mut self, path: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "verify", reader, cx, |r| &mut r.verdict, |c, p, k| c.verify(p, k));
    }

    pub fn run_mutation(&mut self, path: &Path, reader: &mut Reader, cx: &mut Context<Hub>) {
        self.read(path, "mutate", reader, cx, |r| &mut r.mutation, |c, p, k| c.mutate(p, k));
    }
}

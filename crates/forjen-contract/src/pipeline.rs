//! What a repository's CI/CD declares, read without running it (`pipeline-map`): pipelines, their
//! triggers, jobs and the order between them, the steps of each job and what those steps run (a task of
//! the repository's runner, a script, an action), with each reference either resolved to what it names
//! or listed as unknown with the reason. Nothing here is observed: how long a job takes, or whether it
//! ran, comes from runs (`forjen runs observe`), never from this map.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PipelineMap {
    pub schema: u32,
    /// The version of FORJEN that read it.
    pub forjen: String,
    pub repos: Vec<RepoPipelines>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RepoPipelines {
    /// The directory's name.
    pub repo: String,
    /// The repository's identity (`git:<root commit>`), empty when it has none.
    #[serde(default)]
    pub id: String,
    /// `owner/name` of the `origin` remote as `.git/config` writes it, when it is one of GitHub's or
    /// GitLab's; how an action of another repository of the workspace is recognized.
    #[serde(default)]
    pub remote: String,
    /// `github-actions`, `gitlab-ci`: the systems with at least one pipeline here.
    pub systems: Vec<String>,
    pub pipelines: Vec<Pipeline>,
    /// Actions of this repository (`action.yml` of a composite action), by path.
    #[serde(default)]
    pub actions: Vec<Action>,
    /// What the repository's task runners declare: `mise`, `make`, `npm`, `just`.
    #[serde(default)]
    pub tasks: Vec<Task>,
    /// What could not be resolved, and why.
    #[serde(default)]
    pub unknowns: Vec<Unknown>,
    /// Counts over everything above.
    pub summary: Summary,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    /// `github-actions` or `gitlab-ci`.
    pub system: String,
    /// The file it was read from, relative to the repository.
    pub file: String,
    pub name: String,
    pub triggers: Vec<Trigger>,
    /// Others call it (`workflow_call`): it runs only as part of another pipeline.
    #[serde(default)]
    pub reusable: bool,
    /// Its concurrency group as written, and whether a newer run cancels one in progress.
    #[serde(default)]
    pub concurrency: String,
    #[serde(default)]
    pub cancel_in_progress: bool,
    /// GitLab's stages, in order.
    #[serde(default)]
    pub stages: Vec<String>,
    pub jobs: Vec<Job>,
    /// The longest chain of `needs`, by number of jobs (the order, not a duration).
    pub depth: u32,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Trigger {
    /// `push`, `pull_request`, `schedule`, `workflow_dispatch`, `workflow_call`; for GitLab the
    /// `$CI_PIPELINE_SOURCE` a rule names, or `rules` when its rules say no source.
    pub event: String,
    /// Branches, tags, paths and cron expressions as written.
    #[serde(default)]
    pub filters: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// GitLab's stage.
    #[serde(default)]
    pub stage: String,
    pub needs: Vec<String>,
    /// Where it runs as written: labels of `runs-on`, a GitLab `tags`/`image`.
    #[serde(default)]
    pub runner: Vec<String>,
    /// The condition that decides whether it runs, as written (`if`, `rules`, `only`/`except`).
    #[serde(default)]
    pub condition: String,
    #[serde(default)]
    pub matrix: Vec<MatrixAxis>,
    /// Jobs the matrix makes, when every axis is a list; none when an axis is computed.
    #[serde(default)]
    pub matrix_size: Option<u32>,
    #[serde(default)]
    pub environment: String,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub timeout_minutes: Option<f64>,
    #[serde(default)]
    pub continue_on_error: bool,
    /// A reusable workflow, or a GitLab `trigger`, this job hands its work to.
    #[serde(default)]
    pub calls: Option<Reference>,
    /// Caches the job declares, as `kind: what` (`actions/cache`, `setup-uv: disabled`, `gitlab: key`).
    #[serde(default)]
    pub caches: Vec<String>,
    pub steps: Vec<Step>,
    /// The kinds of its steps, each once, in the order `StepKind` lists them.
    pub kinds: Vec<StepKind>,
    /// It deploys: an environment, or a step of kind `deploy`.
    pub deploys: bool,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MatrixAxis {
    pub name: String,
    /// Its values when they are written out; empty when computed (`${{ fromJSON(...) }}`).
    #[serde(default)]
    pub values: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(default)]
    pub name: String,
    /// An action it uses.
    #[serde(default)]
    pub uses: Option<Reference>,
    /// The command it runs, as written (at most 2000 characters).
    #[serde(default)]
    pub run: String,
    pub kind: StepKind,
    /// What the command or action resolves to: `mise:test`, `make:lint`, `npm:test`,
    /// `script:scripts/ci.sh`, `action:.github/actions/x`, `forjen:verify`.
    #[serde(default)]
    pub resolves: Vec<String>,
    #[serde(default)]
    pub continue_on_error: bool,
    #[serde(default)]
    pub condition: String,
}

/// What a step does, by what it runs. Read from the command's words and the names of tasks, scripts
/// and actions; `script` when it runs something of the repository that says nothing more, `other` when
/// nothing is known.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum StepKind {
    Checkout,
    Setup,
    Install,
    Cache,
    Lint,
    Types,
    Test,
    Verify,
    Build,
    Security,
    Artifact,
    Deploy,
    Release,
    Notify,
    Script,
    #[default]
    Other,
}

impl StepKind {
    pub fn name(self) -> &'static str {
        StepKind::NAMES.iter().find(|(kind, _)| *kind == self).map_or("other", |(_, name)| name)
    }

    const NAMES: [(StepKind, &'static str); 16] = [
        (StepKind::Checkout, "checkout"),
        (StepKind::Setup, "setup"),
        (StepKind::Install, "install"),
        (StepKind::Cache, "cache"),
        (StepKind::Lint, "lint"),
        (StepKind::Types, "types"),
        (StepKind::Test, "test"),
        (StepKind::Verify, "verify"),
        (StepKind::Build, "build"),
        (StepKind::Security, "security"),
        (StepKind::Artifact, "artifact"),
        (StepKind::Deploy, "deploy"),
        (StepKind::Release, "release"),
        (StepKind::Notify, "notify"),
        (StepKind::Script, "script"),
        (StepKind::Other, "other"),
    ];

    /// A kind that checks the code: what a certification is made of.
    pub fn verifies(self) -> bool {
        matches!(self, StepKind::Lint | StepKind::Types | StepKind::Test | StepKind::Verify | StepKind::Security)
    }
}

/// An action, a reusable workflow or an included file.
#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    /// As written.
    pub target: String,
    /// `local-action`, `remote-action`, `docker`, `local-workflow`, `remote-workflow`,
    /// `gitlab-local`, `gitlab-project`, `gitlab-remote`, `gitlab-template`, `gitlab-component`,
    /// `gitlab-trigger`.
    pub kind: String,
    /// `sha` (a full commit), `tag`, `branch` (anything else after `@`), or empty when there is no ref.
    #[serde(default)]
    pub pinned: String,
    /// `here` (in this repository), `workspace` (in another repository read in the same discovery,
    /// at its checked-out version: the pinned ref was not compared), `by-name` (another repository's,
    /// not read, whose kind its name says: `actions/checkout`), or empty when unresolved.
    #[serde(default)]
    pub resolved: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// Its directory, relative to the repository (`.github/actions/deploy`).
    pub path: String,
    #[serde(default)]
    pub name: String,
    /// `composite`, `docker`, `node20`...
    pub using: String,
    pub steps: Vec<Step>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Task {
    /// `mise`, `make`, `npm`, `just`.
    pub runner: String,
    pub name: String,
    pub file: String,
    /// What it runs, as written (at most 2000 characters).
    #[serde(default)]
    pub run: String,
    /// Tasks it depends on.
    #[serde(default)]
    pub depends: Vec<String>,
    pub kind: StepKind,
    /// What its command resolves to, as for a step.
    #[serde(default)]
    pub resolves: Vec<String>,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Unknown {
    /// What could not be resolved (`uses: org/repo/.github/actions/x@sha`, `mise run absent`).
    pub what: String,
    pub file: String,
    pub reason: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema, Clone, Debug, Default, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub pipelines: u32,
    pub jobs: u32,
    pub steps: u32,
    /// Jobs with at least one step that checks the code.
    pub verifying_jobs: u32,
    pub deploying_jobs: u32,
    /// References resolved, and those not.
    pub resolved: u32,
    pub unknown: u32,
}

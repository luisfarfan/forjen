# Engineering flow

How a change travels from a plan to an integrated commit, and what verifying it costs on the way. Four
commands read what already exists and run nothing:

| Command | Reads | Prints |
| --- | --- | --- |
| `forjen pipeline discover [DIR…] [--json]` | the CI/CD files of repositories | `pipeline-map` |
| `forjen lab ingest --source rein [--rein-root DIR]…` then `forjen lab flow [--parallel N] [--json]` | a planner's own records (REIN's gate logs and ship states), the engine's runs, the lab's sessions | `flow-report` |
| `forjen lab live [DIR…] [--follow] [--json]` | the records agents, git, the ledger and providers' adapters leave | `live-flow` |
| `forjen lab velocity [DIR] [--branch B] [--release-tags GLOB] [--json]` | the branch's first-parent history, release tags, the flow | `velocity-report` |

They are additive: no existing command, document or default changes. `forjen schema --features` lists
`pipeline-map` and `engineering-flow`.

## Pipelines: what CI declares

`forjen pipeline discover` reads GitHub Actions (`.github/workflows/*.yml`, composite actions,
reusable workflows) and GitLab CI (`.gitlab-ci.yml` with local `include`, `extends`, `default`,
`!reference`, `parallel:matrix`, `trigger`), and the tasks of `mise.toml`, `Makefile`, `package.json`
and `justfile`. For each pipeline: triggers, jobs, the order between them (`needs`, stages), matrices,
runners, and each step's kind (checkout, setup, install, lint, test, build, verify, security, deploy,
artifact, cache…). Each reference (a task, a script, an action, an included file, a reusable workflow) is
**resolved** to a file that is here, or to another repository read in the same call, or listed as
**unknown** with its reason: a path built from a variable, a remote include, a task the runner files do
not declare.

Safety: YAML is parsed as data by a bounded reader (a node budget refuses alias expansion past it; a depth
limit; `!reference` kept visible). No workflow, script, hook or task is run; nothing is fetched; symbolic
links are not followed. The same tree gives the same bytes.

## Flow: every execution, and why

`forjen lab ingest --source rein` reads, within the ingest's budget of files and bytes:

- `<root>/.rein/ship/*.gates.jsonl` and `archive/` for each `--rein-root`: the gates of shipped plans;
- `<root>/.rein/ship/*.json` and `archive/`: the state of each shipped change (tasks, agents, models,
  attempts, the commit each task started from);
- the local gate log (`$REIN_GATE_LOG_DIR`, else `~/.claude/rein/verify/log`): `rein gate` and
  `rein quick done`.

What is kept: numbers, outcomes, identifiers REIN gives (change, task, run, commit, tree digest) and the
shapes of commands. A path becomes a digest (the one sessions use, so the two join); a reason, a guard's
text, a file list or an argument is never kept. Everything passes the lab's redaction. A file unchanged
since it was read is not read again; a record read twice is kept once.

**Organizations.** With an organization active, only roots whose profile names it are read. A local log
does not name its checkout; REIN names its file after the checkout's path (`<folder>-<sha256(path)[:16]>`),
so a log is placed by that identifier when it is the log of a root given, of one of its worktrees, or of a
worktree a shipped plan of that root names. A log that cannot be placed is left out under an organization,
and counted.

`forjen lab flow` then reports:

- **verifications**: per repository, slot (`lint`, `test`…), tier (`task`, `full`) and source, the
  executions that ran, those served from the planner's cache, the failures, seconds, p50 and p95, and
  **why** each ran: `task-gate`, `task-retry-after-red`, `task-retry-after-setup`,
  `task-again-after-green`, the same for `full-…`, `local`, `quick`;
- **repeats**, with their basis:
  - `same-code` (measured): the gate names the commit and the tree state, and an earlier gate with the
    same repository, tier, policy and environment passed that slot on both;
  - `no-task-between` (a candidate): a change's full gate passed, and the next full gate ran it again with
    no task gate in between. Likely the same code, not proven: a shipped gate records no commit;
- **changes**: each traced plan → task → agent → worktree → commit → integration → CI → release →
  production, each link `known` with the identifier that joins it or `unknown` with why. Sessions join by
  the working tree's digest; CI runs only by the integrated commit;
- **concurrency**: the most changes under way at once, overall and per repository;
- **scenarios** (`--parallel N`): an estimate, from the window's medians, of N changes in a repository as
  recorded and with one full certification of the integrated candidate (below);
- **unknowns**: what the records cannot say.

**Counted once.** Totals are the planner's gates. Runs the engine supervised and runs CI reported are
counted apart and never added: a gate's check that itself runs under `forjen run` appears in both, and no
identifier they share says which run was which gate. Runs in the namespace `rein` are recognised as the
planner's and not counted at all. Joins are made on identifiers only, never on closeness in time.

## Certification efficiency

The policy the scenario models, and the conditions under which it is as safe as certifying each change in
full:

1. Each task gate runs what its task can reach (the selection the planner records, `affected`).
2. The integrated candidate is certified once, in full, on the exact commit that is merged.
3. A pass is reused only when the commit, the tree state, the policy and the environment are the same
   (FORJEN's evidence key already requires this for `forjen verify`; the flow's `same-code` repeats are
   the passes a planner could have reused).
4. A failing candidate is split in halves until the change at fault is found; nothing merges unproven.
5. On any doubt, run. A repeat that is only a candidate (`no-task-between`) is reported, never skipped.

FORJEN does not change how a planner gates: the flow says what it costs and what can be proven. A change of
policy is tried as an experiment (`forjen lab experiment`, two sides of runs compared by one measure),
reviewed by a person, and adopted in the planner's own configuration, where it can be undone.

## Velocity

`forjen lab velocity` measures, from the branch's first-parent history:

| Measure | From | Says nothing about |
| --- | --- | --- |
| `lead-time` | each change landed as a merge: from its earliest commit to the merge | time before the first commit; commits made on the branch itself (counted and left out: git records when a commit was made, not when it was pushed) |
| `throughput` | changes landed per week | their size |
| `deployment-frequency` | tags matching `--release-tags` | deployments without a tag; absent without the flag |
| `change-failure-rate` | reverts landed per change landed | failures fixed forward, incidents without a revert |
| `recovery-time` | from a change landing to its revert landing | incidents not undone by a revert |
| `verification-minutes-per-change` | the planner's gates in the window ÷ changes landed | engine and CI runs (not added) |
| `tokens-per-change` | sessions of the repository ÷ changes landed | which session made which change |

A measure without evidence is absent with its reason, never zero. The last two divide totals: they are
not joined change by change, because the planner does not record which landed commit a plan became. None of
these is a cause.

## Live: what is being developed now

`forjen lab live` joins, for one or more repositories (a harness root stands for its fleet), what is under
way into one graph: repositories, sessions, the agents they started, working trees, candidates,
verifications, branches, pull requests, releases, deployments and what is served. `--follow` prints the
document again, one per line, each time it says something new, until its reader goes away. Nothing is
installed in an agent, no model is run, nothing is fetched and nothing is written in a repository.

With `--follow` the first document does not wait for git to count what each working tree holds uncommitted, which
takes longest: its `uncommitted` is `counting`, of the tree and of its repository, and `certified` is left out where
it depends on that count. The next document has the counts. `counting` is not zero, clean or an error: a count git could
not give is left out, as before. Without `--follow` the one document has every count.

| Source | What it gives | What it does not |
| --- | --- | --- |
| Claude Code | open sessions with their state; each agent, who started it, its model, its own tree, whether it finished | which session made a commit |
| Codex | threads, the thread that started each, when a turn started and ended | which sessions are open: a turn that ended is `idle`, never "closed" |
| git | working trees, what was committed in each (its reflog), how far it is integrated, declared refs | a squash, unless a provider names the commit |
| the ledger | verifications and CI on a commit, deployments reported as runs, the repositories a session ran in | what ran without `forjen` and was not reported |
| REIN | the state of each change it ships, whether its driver runs | nothing is missing without it |
| Orca (`orca worktree ps`) | which tree was made from which, across repositories; linked pull requests | which conversation is in a terminal |
| `forjen lab observe` | pull requests, releases, deployments, served revisions | anything later than the last time somebody asked |

**States.** `active` needs evidence of work: a session that says it is busy, an agent whose record grew in
the last five minutes, a turn that started and did not end. A process, a session or a working tree that
merely exists is `idle` or `unknown`, with why; a process that was given the number of one that ended is not it. The end of a turn is not the end of a session.

**Relations** are made by exact identifiers only and each says its `basis` and `source`. `certified` is
`exact` only when the tree of the commit was certified and nothing is uncommitted on top; a pipeline that
passed is a verification, not a certification. Integrated, released, deployed and served are four facts:
an environment that answers with another commit than its last good deployment is `blocked`, and says both; one
last asked before that deployment is `stale`.

A working tree is joined (`delivered`) to the production branch and to a deployment only when git says that
commit holds its last one, or the commit a provider says its pull request was merged as. That a branch was
released says nothing of what else is in it.

Kinds, states and relations may grow in a later version: whoever reads the document skips a kind or a relation it
does not know and takes a state it does not know as `unknown`.

**Refs.** In `harness.toml`, what the organization's refs mean (patterns as `git for-each-ref` takes them):

```toml
[flow]
integration = ["develop"]
production = "main"
candidate = ["refs/remotes/origin/verification/*"]
waiting = ["refs/queue/waiting/*"]
turn = ["refs/queue/turn"]
rejected = ["refs/queue/rejected/*"]
```

**Providers.** FORJEN asks none. The scripts in `adapters/` do, with the session of whoever runs them:

```sh
adapters/github-deliveries.sh OWNER/NAME | forjen lab observe
adapters/gitlab-deliveries.sh GROUP/NAME | forjen lab observe
adapters/served-revision.sh OWNER/NAME prod https://api.example.com/health revision | forjen lab observe
```

## What a planner would need to record

Three fields turn candidates into measurements and close the chain to production. REIN 3.0 writes the first
and REIN 3.2 the other two. FORJEN reads each when present and changes nothing when absent, so records an
earlier REIN wrote keep their candidates and `unknown` links:

| Field | In | Turns |
| --- | --- | --- |
| `head`, `treeState` | each ship gate: REIN 3.0 writes them (a ship gate keeps the summary of `rein gate --json`); ship gates of earlier versions lack them | `no-task-between` into `same-code`, and makes a reused pass provable |
| `integrated` (commit) | the state `rein done` archives, per repository (REIN 3.2; left out when the landing commit cannot be named exactly, as after a squash) | the `integration`, `ci`, `release` and `production` links into known ones |
| `runId` (the runner's run id) | each slot admitted through `gate.execution` whose runner reports an `id` (REIN 3.2) | engine runs into duplicates removed by identifier, so they can be added |

## Evidence

[evidence/engineering-flow.md](evidence/engineering-flow.md): the pilot on the first adopter's records.

# Coverage: what FORJEN offers, where the desktop shows it, what it lets a person decide

Built against FORJEN 0.11.1, checked again on 0.12.0 (`forjen schema --features`: `runs-list-cursor`, `runs-logs-after`,
`snapshot-remotes`, `lab-propose-expect`, `organizational-harness`, `lab-export-repo`, `pipeline-map`,
`engineering-flow`, `self-lifecycle`, `harness-tools`, `repo-inventory`, `inventory-tasks`,
`harness-checkouts`). Desktop 0.6.0. Every row is read through `forjen-desktop-core::gateway` from a
versioned document; nothing is read from FORJEN's files, ledger or SQLite.

**Status**: *Implemented* (shown and acted on), *Partial* (shown in part; what is missing is named),
*Not shown* (the engine offers it; the desktop does not, and why), *Unknown* (the engine does not
offer the data: see `engine-gaps.md`).

## Overview

| Question | Documents | Screen | Decision it allows | Status |
|---|---|---|---|---|
| How is our engineering? | `engine-snapshot` per machine, `run-list` (24 h, the machine's runs of every organization; a floor, said once beside the title, when the history read ends inside the day: Runs › Load older completes it), `harness-report`, `certification`, `bottleneck-report` | Overview | where to look first; each block opens its detail | Implemented |
| What needs attention, and why? | the alerts of the snapshots and the history, `harness-report` (drift, moved, not judged, conflicts not decided), `certification` (BLOCKED, unless the harness already says why); up to two of a kind are named, more are one line | Overview → the list at the top | open the run, machine, harness or certification behind it | Implemented |
| Where are we losing time? | `bottleneck-report` (one line per check, most hours first, never added), `perf-experiment-list` (where its fix stands), `flow-report` (how long its runs take) | Overview, Where time goes | which check to fix first, and whether waiting for a turn is the problem | Implemented |
| What is certified or blocked? | `certification` per repository of the harness (or this machine's projects) | Overview, Repositories | where `forjen verify` must run; what FORJEN could not judge | Implemented |
| Which improvements produce results? | `perf-experiment-list` (`[record]`, `after`) | Experiments | adopt, reject or roll back, on a verdict that compares runs | Implemented |
| A single engineering score | none, on purpose (constitution: not a single quality score) | none | none | Not shown |

## Foundation

| Capability | Command → document | Screen | Decision | Status |
|---|---|---|---|---|
| Organization as global context | found from `harness-report` (`harness status` of each project in the run history), or Settings (`name=/harness/root`) → `FORJEN_ORG` on each organization request | toolbar (every screen) | which organization every organization screen reads | Implemented |
| Harness state, repositories, conflicts | `harness status` → `harness-report` | Repositories › Standard | resolve a conflict, update a repository | Implemented |
| What an update would change | `harness plan` → `harness-report` | Repositories › Standard (asked: minutes) | run `forjen harness update` | Implemented |
| A workspace's repositories, checkouts, inventory, tasks | `harness discover/checkouts/inventory [--tasks]` | Repositories › Standard (asked) | which worktree holds uncommitted work; which tools are unknown | Implemented |
| Tools the harness requires | `tools check` → `tools-report` | Repositories › Standard | install or update a tool (named, never run) | Implemented |
| Harness distribution: what each repository receives and why | `harness status` (state per repository) + the harness's fleet `fleet status` (packs, installed and locked) | Repositories › Standard (states and conflicts) and Repositories (what each needs, its packs, what an update would change and its command) | which repository to update or open | Implemented |
| Repositories, stack, commands, debt, adoption | `check`, `verify --static`, `trust`, `init --dry-run`, `init`, `rollback` | Repositories › Setup (the organization's harness repositories on this machine; this machine's projects with "This machine" chosen) | adopt in stages; roll back | Implemented |
| Packs, versions, consumers, rollback, fleet | `pack list/history/rollback`, `fleet status`, `fleet apply [--dry-run]`, `pack lint` | Repositories › Packs (fleet from Settings, else the harness's `fleet.toml` read as the organization) | roll a pack back; apply a fleet named in Settings (a harness's fleet is updated by `forjen harness update`) | Implemented |
| Skills and their use | `pack list`, `lab analyze`, `lab opportunities`, `lab export` (where and when the sessions named were; each as the organization chosen) | Skills (what is worth a skill, in which sessions; a table: each skill in its pack, its versions added) | copy a brief for an agent: create one, improve one, or look for what the person repeats; with no organization, draft a change to a skill that exists | Implemented |
| CI/CD as declared | `pipeline discover` → `pipeline-map` | Repositories › CI/CD | see what CI runs and in which order; nothing is run | Implemented |
| Harness validation | `harness validate` → `harness-report` | none | | Not shown: `status` already lists conflicts; `validate` is a CI gate |
| `harness init/import/resolve/update` | writes | none | | Not shown: they write a harness; a terminal command, named where it applies |

## Assurance

| Capability | Command → document | Screen | Decision | Status |
|---|---|---|---|---|
| Certification on the exact tree | `certified -C REPO` → `certification` (0: PASS, 1 `null`: not on record, 126: BLOCKED) | Repositories (proven, not checked yet or can't be checked; the panel gives the commands to copy) | verify where nothing is on record; fix what is blocked | Implemented |
| Static verdict, debt, hotspots | `verify --static`, `check` | Repositories › Code quality (HEAD's certification beside the verdict: PASS, PARTIAL for a selected scope, FAIL, BLOCKED, not on record) | | Implemented |
| The full gate and mutation testing | `verify`, `mutate` (confirmed, recorded, through the queue) | Repositories › Code quality | run the gate; find tests that do not catch a mutant | Implemented |
| Trend of verifications | `run-list` | Repositories › Code quality (supervised runs only; observed runs counted apart) | | Implemented |
| Backtest of the gate on past commits | `backtest` → `backtest-report` | none | | Not shown: a calibration tool for a person changing a policy (a rule change is its own change) |
| Certification of another revision, or on another machine's ledger | `certified REV`, `certified --remote MACHINE` | none | | Partial: the screen asks HEAD on this machine's ledger; a tree verified only on a CI machine reads "not on record" here, and the screen says "on this machine" |

## Engineering Flow

| Capability | Command → document | Screen | Decision | Status |
|---|---|---|---|---|
| What is being developed now, and how far each change has come | `lab live --follow` → `live-flow` (the organization chosen, or this machine's repositories) | Live: the pieces of work by what they need, each with its steps per repository, and the story of the one selected | what needs a person and why; what moves; what was left halfway; what was merged | Implemented from FORJEN 0.13; pull requests, releases and served revisions appear once `lab observe` was given them, and say so until then |
| Where verification goes, plan to integration | `lab flow` → `flow-report` (as the organization chosen) | Where time goes › Each change, from its plan to production: the process plan → task → agent → worktree → commit → integration → CI → release → production, with how many changes each step is known in; per change its chain and its tasks (agent, model, attempts, failed checks); › Checks made again on code that had not changed | which check repeats proof; where the trace stops and why | Implemented; gates without a planner's records are *unknown*, not 0, with `forjen lab ingest --source rein` |
| Delivery (time to reach the main branch, changes landed, changes undone) | `lab velocity` → `velocity-report` | Delivery | | Implemented; a measure without evidence is absent with its reason |
| Agents, models, tokens, tools | `lab analyze` → `lab-report` (as the organization chosen) | Agents (tokens without cache reads; its runs are the machine's, every organization) | | Partial: no session → subagent tree, runs not filtered by organization (`engine-gaps.md` 3, 11); no session read is said, not drawn as 0 |
| Sessions, worktrees and the `rein ship` change owning them | `harness checkouts` | Repositories › Standard (asked) | | Implemented |

## Efficiency

| Capability | Command → document | Screen | Decision | Status |
|---|---|---|---|---|
| Runs, filters, where a failed one broke (read from its log: Vitest, Jest, pytest, Rust, TypeScript, esbuild, else its last error), explanation, live log | `runs list --cursor`, `runs show/explain`, `runs logs --follow --after` | Runs (the organization's repositories, or every organization) | cancel, withdraw, suspend, continue, prioritise (confirmed, recorded; never on observed or another machine's runs) | Implemented |
| Machines, capacity, queue, reservations, resources | `engine snapshot [--remote]`, `engine reservations`, `resource list` | Machines | pause or resume a queue | Implemented |
| Where the time goes, by any grouping | `lab perf` → `perf-report`, `lab analyze` → `lab-report` | Where time goes › This machine's runs, by repository, agent or machine; › day by day (14 days from the history read; a day it does not cover is drawn dashed, unknown) | | Implemented; machines are the report's digests (`engine-gaps.md` #9) |
| Every measure of a check, its confidence and the runs behind it | `lab bottlenecks` → `bottleneck-report` | Where time goes › Every measure | which runs to check by hand | Implemented |

## Evolution

| Capability | Command → document | Screen | Decision | Status |
|---|---|---|---|---|
| The improvement loop and `forjen-improve` | `forjen guide improve` (named, never run) | Experiments | how an agent a person invokes takes a bottleneck through the loop | Implemented (guidance) |
| Experiments, records, verdicts after adoption | `lab experiments DIR` → `perf-experiment-list` | Experiments (grouped running, proposed, adopted, rejected, rolled back; baseline, candidate and after side by side); one file outside the folder can be compared there too (`lab experiment`) | adopt, reject, roll back | Implemented |
| Skill proposals: draft, evaluate, review, publish | `lab propose/proposals/evaluate/publish`; `lab review` at a terminal | Skill proposals | evaluate and publish after a person's review | Implemented |
| SkillLens, SkillOpt-Sleep | `lab extend NAME` | Skill proposals (named) | | Partial: their reports are not a versioned contract |
| The FORJEN binary's evolution | `self check` (network, cached an hour) → `self-check` | none | | Not shown: reaches the network; the constitution allows it only when a person asks |

## Settings

| Capability | Command → document | Status |
|---|---|---|
| Binary, remotes, organizations, cadence, look, theme | local settings | Implemented |
| Diagnostics | `doctor --json` → `doctor-report` | Implemented |
| The record of operations, interrupted and reconciled | the desktop's own log of operations | Implemented |

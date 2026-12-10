# Evidence: the engineering flow on the first adopter

The first adopter's own records, read on its machine on 2026-12-09 with a scratch `FORJEN_HOME`, the
organization active, and nothing written outside it. Only aggregates are reported; repositories are named by
role. Reproduce with the commands shown (paths are the adopter's).

## Pipelines (`forjen pipeline discover`)

| Repository | Pipelines | Jobs | Verify / deploy jobs | References resolved | Unknown | Time |
| --- | --- | --- | --- | --- | --- | --- |
| API (Python) | 4 | 13 | 11 / 2 | 38 | 6 | 0.04 s |
| engineering harness | 2 | 2 | 2 / 0 | 34 | 9 | 0.04 s |
| admin (TypeScript) | 4 | 9 | 5 / 1 | 30 | 8 | 0.04 s |

Every unknown carries its reason; on these repositories they are paths built from variables at run time
(`$RUNNER_TEMP/…`, `$engineering/scripts/…`) and one `make` target that names an npm script the runner
files do not declare. GitLab CI is certified by synthetic repositories only (`crates/forjen-static/src/pipeline/tests.rs`):
the adopter has none.

## Ingest (`forjen lab ingest --source rein --rein-root …` × 6 repositories)

- 320 record files, 8.0 MiB, in 1.3 s; again with nothing changed: 0 files read, 0.31 s.
- 1,571 gates and 116 shipped changes kept; no path, branch, file name, reason or argument (a test in
  `crates/forjen-cli/tests/lab_flow.rs` plants them and checks they are absent).
- 14,941 local gate logs were left out and counted: they belong to no checkout of the roots given
  (temporary checkouts, other machines' work), so their organization cannot be known.

## What verification cost (`forjen lab flow --since-days 120 --parallel 10`, 1.0 s)

**Counted once.** REIN writes each gate of a shipped plan twice: in the change's log and in the local log
of the working tree. 653 of the 915 local gates were such echoes (the same tree, the same slots with the same
durations to the millisecond) and are counted once. Before that rule the report said 43.9 h of planner
verification; after it, **25.0 h** (1,337 executions, 921 served from REIN's cache, 154 failed). The
engine's supervised runs (9,413, 210.9 h) and CI's (2,485, 76.3 h) are reported apart and never added: no
identifier ties a gate to the run beneath it.

The API repository, 44 shipped changes with gates, at most 3 under way at once (4 across repositories):

| Check | Executions | Time | p50 / p95 | Why it ran |
| --- | --- | --- | --- | --- |
| `test`, task tier | 215 (+38 cached) | 583 min | 52 s / 523 s | first gate of a task 153 (309 min) · again after red 50 (201 min) · again after setup 8 (67 min) · again after green 4 (6 min) |
| `test`, full tier | 64 (+19 cached) | 308 min | 217 s / 557 s | first full gate 29 (146 min) · again after green 19 (89 min) · again after red 15 (69 min) · after setup 1 |
| `lint`, task tier | 180 (+76 cached) | 1 min | 0.1 s / 2.5 s | — |

- A task needed a median of 4 gates; one needed 19. A third of the task-tier test time (201 min) went to
  gates after a red one: the cost of getting a task right, not a repeat.
- 19 full gates ran the suite again after a green one. Only 1 of them (4 s) had no task gate in between
  (`no-task-between`, a candidate); the other 18 followed a change of code (fix rounds after the audit) and
  were needed. Proven repeats (`same-code`) were 4 executions, 52 s: only 20 of the local gates record the
  commit and tree they judged, so most repeats cannot be proven either way.

**The suite.** 25,453 test functions in 2,850 files, and 2,448 `parametrize` marks, read statically (not
collected: collecting runs the code). About 30,000 cases is consistent with that. The full suite did not
take 30 minutes as run here: REIN's full gate measured p50 3.6 min and p95 9.3 min; CI's `pytest` job p50
9.1 min and p95 21.5 min; the engine's `test:affected` p95 29.9 min.

## Ten changes at once (an estimate, `--parallel 10`)

From the medians of the 44 changes (task gates 108 s per change, 1 full gate per change of 217 s):

| Policy | Verification time |
| --- | --- |
| As recorded: each change its task gates and its own full gate | 54.1 min |
| Task gates as recorded, one full certification of the integrated candidate | 21.6 min |
| The same, when the candidate fails once and is split in halves to find the change at fault | 39.6 min |

An estimate, not a measurement: it holds only under the conditions in
[engineering-flow.md](../engineering-flow.md#certification-efficiency) (the candidate certified on the
exact merged commit, reuse only on the same commit, tree, policy and environment), and it does not model
contention for the machine. It was not run: running ten implementations of the adopter's API is a change to
its repositories and its machine's time that a person decides.

## Delivery (`forjen lab velocity proxima-api --since-days 120 --release-tags 'proxima-api-v*'`, 2.1 s)

| Measure | Value |
| --- | --- |
| lead time | p50 5.6 h, p90 32.7 h, mean 20.2 h (161 changes) |
| throughput | 9.4 changes per week |
| deployment frequency | 0.4 releases per week (6 release tags; a tag is taken as a deployment) |
| change failure rate | 0 %: the 2 reverts found undo commits that never landed (reverted inside their own branch) |
| recovery time | absent: no revert of a landed change |
| verification per change | 6.2 min of the planner's gates per landed change |
| tokens per change | absent: no agent session of the repository ingested in this scratch lab |

## What this does not show

- A change's CI run, release and deployment: REIN does not record the commit a change was integrated as,
  so those links are `unknown` for all 116 changes. [engineering-flow.md](../engineering-flow.md#what-a-planner-would-need-to-record)
  lists the three fields that would close them.
- A failure fixed forward or an incident without a revert: change failure rate counts reverts only.
- Desktop views of these documents: not part of this change (see the limitations).

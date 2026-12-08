# Using FORJEN from CI or from an orchestrator

FORJEN works alone. Anything that drives it (a CI job, an agent orchestrator, a merge queue, a control
panel) should depend on its exit codes and its versioned documents ([contracts.md](contracts.md)), and
on nothing else: not on its files, its ledger's tables or the text it prints for people.

## 1. Exit codes

`0` pass · `1` fail · `126` could not judge. Treat `126` as **not verified**: retry after fixing the
environment, or stop. Never map it to success.

## 2. The verify report (`forjen verify --json`)

Schema: `schemas/verify-report.v1.json` (`forjen schema verify-report`).

```json
{
  "schema": 1,
  "tool": { "name": "forjen", "version": "0.1.0" },
  "verdict": "fail",
  "exit_code": 1,
  "scope": "full",
  "head": "worktree",
  "base": "4f1c2a9d1…",
  "quality": { "findings": [ { "rule": "cyclomatic", "path": "src/a.py", "line": 88,
      "entity": "Invoice.total", "state": "now-exceeds", "value": 17, "limit": 15, "before": 14 } ],
    "analyzed": { "python": 212 }, "changed_files": 2, "limitations": [] },
  "checks": [ { "id": "test", "kind": "test", "status": "passed", "required": true,
      "reused": true, "key": "…" } ],
  "absent": ["types"],
  "policy": [],
  "reasons": ["1 finding(s) the change introduced"]
}
```

Rules for consumers:

- Read `verdict` and `scope` together. `scope: "selected"` is a partial result whatever the verdict.
- A finding with `allowed` set is reported and does not block.
- `checks[].status` is one of the states in [evidence.md](evidence.md). `insufficient` and `unable`
  are not passes.
- Refuse a document whose `schema` is greater than the one you were written for.

## 3. Certification (`forjen certified REV --json`)

Schema: `schemas/certification.v1.json`. Answers "has this exact tree fully passed?" with exit `0`/`1`.
Useful to skip repeated work in a pipeline *on the same machine or runner cache*. Evidence is local:
a CI job that must be trusted runs `forjen verify` itself.

## 4. Diagnosis (`forjen check --json`)

Schema: `schemas/check-report.v1.json`. Read-only facts about a repository: stacks, proposed commands,
debt, hotspots. Safe to call on any checkout, including untrusted ones.

## 5. A supervised run (`forjen run --report FILE`)

Schema: `schemas/run-report.v1.json`. One document per run: `run` (the same view every other run
contract uses: `id`, `state`, `class`, `reason`, `cleanup`, `label`, `check`, `profile`, `parent`,
`retry_of`, `attempt`, `exit_code`, `signal`, the times, the width and memory it was admitted with,
`usage`, who asked and on what code) and `exit_code`, the code `forjen run` itself exits with.

Rules for consumers:

- Decide on `run.state` and `run.class`, not on the exit code alone. `class` says whose problem a
  failure is: `code` and `test` belong to the change; `infrastructure`, `admission`, `oom-confirmed`
  and `killed-unknown` belong to the machine and are the only ones worth retrying; `cancellation`,
  `timeout` and `stalled` say who or what stopped it.
- `75` (no room within the wait) and `125` (rejected or lost) mean **the command did not run or its
  result is unknown**. Never map them to a failed test, and never to success.
- Do not treat `137` as "out of memory". Read `class`.
- `run.cleanup: "pending"` means something the run left could not be removed or proven to be its own.

## 6. The history (`forjen runs list|show|explain --json`)

Schemas: `run-list`, `run-detail`, `run-explanation`. `runs explain` is the one to show a person or an
agent after a failure: `verdict`, `evidence` (sentences, each resting on the ledger), `unknown` (what
could not be established: never filled with a guess), `waits` (seconds per reason), the machine at
admission and at the end, the runs and resources that overlapped, and the incidents of that window.

Filter by what you know: `--repo`, `--session` (the agent session, by its identifier or by the digest
the history shows for it),
`--check`, `--parent`, `--state`, `--class`, `--since`.

## 7. The machine, for a panel (`forjen engine snapshot`)

Schema: `engine-snapshot`. One read-only document: the machine as admission sees it (with what could
not be measured), the capacity (slots, what each profile would get now and why not), a pause if there
is one, the open runs, the recent ones, the resources held and the last operations. It creates
nothing, so it is safe to poll from a dashboard, also on a machine that never ran FORJEN (`ledger:
false`). A panel that is down changes nothing for the engine: there is no service to be down.

To act, a panel calls `forjen engine operate ACTION --id <32 hex> [--run RUN] [--params JSON] --json`
(`engine-operation` schema). The identifier makes the call idempotent: a retry after a lost answer
returns the first result. A refusal is an answer (`state: "rejected"`, with `code` and `message`),
exit `1`.

## 8. Runs made elsewhere (`forjen runs observe`)

A CI job or a deploy that FORJEN did not supervise enters the same history as an **observed** run:
write an `external-run` document (`source`, `source_id`, `label`, `state`, `class`, `reason`,
`exit_code`, the times, `code`, `requester`) and give it to `forjen runs observe FILE`. The pair
`source` and `source_id` is its identity: observing it again updates nothing and adds nothing.
`state` is `running` or a final state; the states of FORJEN's own queue (`requested`, `queued`,
`held`) are refused, and so is a file larger than 16 MiB.
Everything FORJEN says about an observed run says that it did not measure it.

## 9. Who asked: sessions, tasks, plans

Every run records its requester. FORJEN recognises the agents that mark their own sessions (Claude
Code, Codex) and CI (GitHub Actions: repository, commit, run, attempt, job). Anything else an
integrating tool wants on the record is a **label**: `session`, `agent`, `task`, `plan`, `workflow`,
`deploy`, `worker`.

- Whoever starts the run declares it: `FORJEN_TASK=T-12 FORJEN_PLAN=catalog-3 forjen verify`.
- Or the machine maps a label to the variable a tool already sets, under `[engine.correlation]` in
  the machine's configuration, so the tool needs no change.

Session identifiers are stored as digests. No prompt, command line or environment is stored.

A run started from inside another (a test script that calls `forjen run`, a `verify` inside a
supervised session) is linked to it as its child and uses the room its parent holds. The orchestrator
does not have to pass anything: `FORJEN_RUN_ID` is in the environment of every supervised command.

## 10. Another engine on the same machine

See [engine.md](engine.md#sharing-a-machine-with-another-engine): reservations are exchanged as the
`engine-reservations` document, and heavy work excludes through shared lock files, until the machine
has one engine.

## Recipes

**A CI job** (the control that cannot be bypassed locally):

```sh
git fetch --no-tags origin main          # the base must be present: no shallow clone of the branch alone
forjen trust --fingerprint 4d86470a…     # what a person read with `forjen trust`; a changed command stops the job
forjen verify --base origin/main
```

In GitHub Actions the same three steps are one: `action.yml` at the root of this repository installs
the release it is told (checked against the SHA-256 published with it), works out the base, presents
the pinned fingerprint and runs `forjen verify`. Findings become annotations of the change and the
verdict the summary of the job.

The base is the newest commit already judged: the newest ancestor of the change whose push run of the
same workflow passed, on the branch that was pushed (for a pull request, on its target: never on its
own branch, whose runs execute whatever workflow its author pushed). That holds as long as the pull
request cannot change the workflow that calls the action: on `pull_request` the workflow comes from the
pull request itself, so the hosting service has to hold it (a required workflow or a ruleset, and
review of changes to `.github/`). A push over a red run is therefore judged together with what that run let in, instead
of taking it as the new baseline. Without a passing run yet it is what the branch was before the push,
or where the change left its target. The job needs `permissions: actions: read`; without it the step
stops with 126 rather than guess. A pull request that brings commits already judged on another branch
(a release cut from `develop` into `main`) names it with `judged-on: develop`, and is judged on what
those runs have not seen instead of on everything since the last release.

```yaml
- uses: actions/checkout@<sha>
  with: { fetch-depth: 0 }
- uses: luisfarfan/forjen@v0.2.0          # pin a tag or a commit
  with:
    version: v0.2.0
    token: ${{ secrets.FORJEN_READ_TOKEN }}   # may read the releases of the private repository
    fingerprint: 4d86470a…                   # as `forjen trust` shows it, pinned by a person
    coverage: coverage.json                   # optional: the report the suite already wrote
    args: --fresh                             # optional: anything else `forjen verify` takes
```

With `coverage`, the report is judged (`crap`, `diff-coverage`), kept as the artifact `forjen-coverage`
of the run, and compared with the one the base's own passing run kept: tests taken away from code the
change did not touch show. When the base kept none, only the changed lines are judged and the step
says so. The step clears what an earlier step of the job could have exported to bend the judgement
(`FORJEN_TODAY`, the cache, `BASH_ENV`).

**A pre-push or agent Stop hook** (fast feedback, not enforcement):

```sh
forjen verify --static
```

**An orchestrator handing work to an agent**: give the agent `forjen verify` as its definition of done,
read `--json` yourself, and gate integration on `forjen certified <sha>` or on your own `verify` run.
Keep the heavy commands of every worker behind `forjen run --` so that workers on one machine take
turns.

**Shadow mode beside an existing gate**: install with `forjen init --mode local`, run
`forjen verify --static --json` next to the existing gate, and compare verdicts before relying on it.
Nothing in the repository's history changes.

To install nothing at all, keep the profile outside the repository and judge commits straight from
git objects, without a checkout: `forjen verify --static --head <sha> --base <sha> --profile FILE
--json`. That is also how to replay a stretch of history through FORJEN and through the gate it would
replace, and to read every finding only one of them reports before trusting either.

## What FORJEN does not do for an orchestrator

It does not plan, split, schedule or review work, it does not start or talk to agents, and it does not
decide what to run: it gives a deterministic verdict about a tree, runs what it is given without
overrunning the machine, and keeps the record. Orchestration stays in the orchestrator, sessions in
whatever manages them, and dashboards in whatever draws them.

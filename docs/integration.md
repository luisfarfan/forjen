# Using FORJEN from CI or from an orchestrator

FORJEN works alone. Anything that drives it (a CI job, an agent orchestrator, a merge queue) should
depend on four small, versioned contracts and on nothing else.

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

## Recipes

**A CI job** (the control that cannot be bypassed locally):

```sh
git fetch --no-tags origin main          # the base must be present: no shallow clone of the branch alone
forjen trust --fingerprint 4d86470a…     # what a person read with `forjen trust`; a changed command stops the job
forjen verify --base origin/main
```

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

It does not plan, split, schedule or review work, and it does not talk to any agent API. It gives a
deterministic verdict about a tree and keeps the machine from being overrun. Orchestration stays in the
orchestrator.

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
  result is unknown**. Never map them to a failed test, and never to success. `75` is also the code of a
  run that was stopped to give way to memory pressure on a machine configured with
  `under_pressure = "shed"`: it did run, was stopped by the machine, and has `state: interrupted` and
  `class: infrastructure`; retrying it is right.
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

A run's `usage.pressure_seconds` says how long the machine was under critical memory pressure while it
went, and its resources carry what was registered and what was measured in memory, disk and tmpfs
separately (`memory_mb`, `disk_mb`, `tmpfs_mb`; `used.*`).

History of other machines: a queue can name them in `[engine.remotes.NAME]` of its settings (its `config.toml`, or
`/etc/forjen/config.toml` for the machine's queue), each
with the command that runs a shell line there (`ssh`, a virtual machine's shell). `--remote NAME` on
`runs list|show|logs|explain|export|cancel` and `engine status|snapshot|profiles|operate|pause|resume`
asks that machine's FORJEN and returns its output and exit code; `forjen runs sync [NAME…]` brings its
finished runs into this ledger, and their logs are read from where they were written. FORJEN opens no
network service: who may ask is whoever the reaching command lets in. An answer larger than 256 MiB is
refused, and `runs sync` imports only runs whose `origin` is the one declared for that machine. See
[engine.md](engine.md#one-history-across-machines).

## 7. The machine, for a panel (`forjen engine snapshot`)

Schema: `engine-snapshot`. One read-only document: which queue answered (`queue`: its directory, its
scope `machine`, `user` or `isolated`, and the runs of other FORJEN queues seen on the machine), the
machine as admission sees it (with what could not be measured), the capacity (slots, memory, and the
disk and tmpfs promised; what each profile would get now and why not), a pause if there is one, the open
runs, the recent ones, the resources held and the last operations. It creates nothing, so it is safe to
poll from a dashboard, also on a machine that never ran FORJEN (`ledger: false`). A panel that is down
changes nothing for the engine: there is no service to be down.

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
does not have to pass anything: `FORJEN_RUN_ID` is in the environment of every supervised command. A
process that must know which run it is part of, and cannot trust its environment, asks
`forjen runs current`: it prints the run's identifier, proven by the process's ancestry, and exits `1`
when the process belongs to none.

## 10. Another engine on the same machine

See [engine.md](engine.md#sharing-a-machine-with-another-engine): reservations are exchanged as the
`engine-reservations` document, and heavy work excludes through shared lock files, until the machine
has one engine.

## 11. Where runners and sandboxes queue

Admission works only if everything on a machine asks the same queue, so the queue is not placed by
`FORJEN_HOME`, `HOME` or `XDG_STATE_HOME`, which differ per runner, shell and sandbox. On a machine that
several users or runners share, whoever administers it declares the queue once in `/etc/forjen/engine.toml`
(owned by root, not writable by others): `authority = "/var/lib/forjen"`, a directory root lays out for the
group that may run work there:

```sh
install -d -m 0755 /var/lib/forjen
install -d -m 2770 -g GROUP /var/lib/forjen/ledger
install -d -m 3770 -g GROUP /var/lib/forjen/logs /var/lib/forjen/tmp
```

Only root writes in the directory itself, so no user can put another directory where the ledger, the logs
or the temporary files are ([engine.md](engine.md#one-queue-per-machine)). The queue's settings are then
`/etc/forjen/config.toml` (root's, in a directory that is root's); nothing inside the queue is read as
settings. Each user of the group should have a maintenance
timer of their own (`forjen engine schedule install --user NAME` as root). Without that file each user has one
queue, in `.local/state/forjen` of the home the user database gives them. A runner that moves `$HOME` is still
the same user and queues in the same place.

A container or sandbox that is a machine of its own, and the tests of FORJEN itself, ask for a queue apart
with `FORJEN_ISOLATED_ENGINE=/abs/dir`. It is announced on standard error at every run, such a queue does not
count the machine's other runs and they do not count it. On a machine that declares its queue it is refused
unless `/etc/forjen/engine.toml` says `isolation = "allow"`; the default there is deny. A queue belongs to one
machine: a directory reached from two (a shared mount) is refused while the first has runs open in it. If
`forjen doctor` reports another FORJEN queue running work on the machine, the machine needs one declared
queue. Keeping `forjen engine maintain` on a timer (`forjen engine schedule install`) closes what a dead run
left on a machine nobody asks; `doctor` reports a timer that stops arriving. Details:
[engine.md](engine.md#one-queue-per-machine).

## Recipes

**A CI job** (the control that cannot be bypassed locally):

```sh
git fetch --no-tags origin main          # the base must be present: no shallow clone of the branch alone
forjen trust --fingerprint 4d86470a…     # what a person read with `forjen trust`; a changed command stops the job
forjen verify --base origin/main
```

In GitHub Actions the same three steps are one: `action.yml` at the root of this repository installs the
release it is told (checked against the SHA-256 published with it, and against `sha256` when the
workflow pins one), works out the base, presents the pinned fingerprint and runs `forjen verify`.
Findings become annotations of the change and the verdict the summary of the job.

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
- uses: luisfarfan/forjen@v0.3.0          # pin a tag or a commit
  with:
    version: v0.3.0
    sha256: 6f1c…                             # optional: the archive must be exactly this one
    fingerprint: 4d86470a…                   # as `forjen trust` shows it, pinned by a person
    coverage: coverage.json                   # optional: the report the suite already wrote
    args: --fresh                             # optional: anything else `forjen verify` takes
```

**A pipeline that keeps the policy outside the repository.** When the repository commits no `forjen.toml`
and the pipeline generates the profile, name the file and its SHA-256 on every command, so that the
profile judged is provably the one the pipeline wrote, whatever else is on the runner:

```sh
sha="$(sha256sum "$profile" | cut -d' ' -f1)"       # or have the generator print it
forjen verify --static --profile "$profile" --profile-sha256 "$sha" --base "$base" --json
fingerprint="$(forjen trust --profile "$profile" --profile-sha256 "$sha" --json | jq -r .fingerprint)"
forjen trust --profile "$profile" --profile-sha256 "$sha" --fingerprint "$fingerprint"
forjen mutate --profile "$profile" --profile-sha256 "$sha" --base "$base" --json   # .profile.sha256 == $sha
```

`mutate` and `trust` read nothing else: not the profile local mode keeps, and a `forjen.toml` that appears
in the working tree stops them (exit `126`) instead of being obeyed. `verify` is different: there a
repository's own `forjen.toml` wins over the file given, in the commits and in a working tree that differs
from them. A pipeline that owns the policy refuses a repository that has one before it judges
(`git cat-file -e "$rev:forjen.toml"` for the base and the head, and the file in the working tree). Approving a fingerprint the pipeline
computed itself is a decision of whoever owns the pipeline: what a person reviewed is then the generator
and its inputs, not each command.

**Installing a pinned release** (the repository is public, so nothing needs a token or the GitHub CLI):

```sh
scripts/install.sh v0.6.0
FORJEN_SHA256=<sha256 of the archive for this platform> scripts/install.sh v0.6.0
```

The script downloads the archive and the checksums its release publishes with `curl` (`SHA256SUMS`, or the
archive's own `.sha256` before 0.6.0), checks the archive against them, checks its attestation when `gh`
is installed, and installs into `~/.local/lib/forjen/<version>/forjen` with a link in `~/.local/bin`
(`FORJEN_PREFIX` and `FORJEN_BIN_DIR` change them): the layout `forjen self update` manages. Without a tag
it installs the latest release. A checksum that is
published with the archive it describes proves the download was complete, not that the release is the one
you reviewed: with `FORJEN_SHA256` the archive must also hash to the value you pinned, and when it does not,
nothing is installed (exit `1`). The action's `sha256` input does the same (a mismatch stops the step with
`126`); its `token` input is only for a `repository` that is not public, and otherwise the job's own
`github-token` is used. A tag without a suffix (`v0.2.0`) publishes a release; one with a suffix
(`v0.2.0-rc.1`) publishes a candidate marked as a pre-release.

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

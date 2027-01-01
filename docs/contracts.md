# Contracts

What other programs may depend on. Everything else (the text printed for people, the files in FORJEN's
home, the tables of the ledger) can change in any release.

## Documents

Each document carries `schema`, the version of its shape. `forjen schema NAME` prints its JSON Schema;
the same files are in [`schemas/`](../schemas), and a test fails when one drifts from the code.

| Name | Written by | Read by |
| --- | --- | --- |
| `profile` | a person, `forjen init` | every command |
| `lock` | `forjen init`, `update` | the harness |
| `language`, `stack`, `pack` | pack authors | the analyzer and the harness |
| `verify-report` | `forjen verify --json` | CI, orchestrators |
| `check-report` | `forjen check --json` | agents, orchestrators |
| `backtest-report` | `forjen backtest --json` | whoever calibrates a policy |
| `mutation-report` | `forjen mutate --json` | CI |
| `certification` | `forjen certified --json` | pipelines |
| `approval` | `forjen trust --json` | pipelines, panels |
| `run-report` | `forjen run --report` | whoever started the run |
| `run-list`, `run-detail`, `run-explanation` | `forjen runs list\|show\|explain --json` | panels, agents |
| `engine-snapshot` | `forjen engine snapshot` | panels |
| `engine-operation` | `forjen engine operate --json` | panels |
| `engine-reservations` | `forjen engine reservations` | another engine on the machine |
| `external-run` | CI jobs, deploys | `forjen runs observe` |
| `run-log-record` | `forjen runs logs --json`, one per line | panels |
| `resource-list` | `forjen resource list --json` (an array, as in 0.3.0) | panels |
| `pack-lint` | `forjen pack lint --json` | pack authors, CI |
| `pack-catalog`, `pack-history` | `forjen pack list --json`, `forjen pack history NAME --json` (0.4.1) | panels |
| `doctor-report` | `forjen doctor --json` (0.4.1) | panels |
| `fleet`, `fleet-report` | a person · `forjen fleet status --json` | panels |
| `harness`, `harness-discovery`, `harness-report` | a person · `forjen harness discover --json` · `forjen harness validate --json` (from the next release) | panels |
| `lab-session`, `lab-inventory` | `forjen lab ingest` · the session-start hook, `forjen lab snapshot` | the lab |
| `lab-report` | `forjen lab analyze --json` | panels |
| `lab-opportunities` | `forjen lab opportunities --json` | panels, `forjen lab propose` |
| `lab-proposal`, `lab-proposal-list`, `lab-evaluation`, `lab-review` | `forjen lab propose\|proposals --json\|evaluate\|review` | panels |
| `perf-report` | `forjen lab perf --json` | panels |
| `pipeline-map` | `forjen pipeline discover --json` | panels, the lab |
| `repo-inventory`, `inventory-report` | `forjen harness update` (in the organization's namespace) · `forjen harness inventory --json` | panels |
| `inventory-tasks` | `forjen harness inventory --tasks --json` | panels |
| `checkout-report` | `forjen harness checkouts --json` | panels |
| `lab-gate`, `lab-change` | `forjen lab ingest --source rein` | the lab |
| `flow-report` | `forjen lab flow --json` | panels |
| `velocity-report` | `forjen lab velocity --json` | panels |
| `live-flow` | `forjen lab live --json`, one per line with `--follow` | panels |
| `delivery-observation` | whoever asks a provider (`adapters/`), one per line | `forjen lab observe` |
| `perf-experiment`, `perf-experiment-result` | a person · `forjen lab experiment --json` | panels |
| `schema-index` | `forjen schema --json` | every program that reads the others |
| `feature-list` | `forjen schema --features` (0.4.1) | programs that use what 0.4.1 added |

`pipeline-map`, `lab-gate`, `lab-change`, `flow-report` and `velocity-report` are new in 0.6.0
(features `pipeline-map` and `engineering-flow`).

### The index, for programs built against FORJEN

`forjen schema --json` prints `schema-index`: the version of FORJEN, each document with its `schema`
version and the sha256 of its JSON Schema, and which command prints which document. A program (FORJEN
Desktop, a pipeline) reads it first:

- a document it needs that is absent, or whose `version` is greater than the one it was built for: the
  FORJEN installed is newer in a way it cannot read; it says so instead of guessing;
- a different `sha256` with the same `version`: fields were added; it reads on, ignoring what it does
  not know;
- the command for a document is the one the index names; a program does not parse the text printed for
  people.

Which command prints which document is kept by a test that walks every command: a `--json` or
`--report` the index does not name fails the build. Three outputs are for people and may change in any
release: `measure --json`, `engine reconcile --json` and `engine maintain --json`; a program asks the
engine through `engine snapshot` and `engine operate`.

### Features (0.4.1)

`forjen schema --features` prints `feature-list`: what a program may ask beyond reading a document's
shape. It is a document of its own because the 0.4.0 shape of `schema-index` is closed; a FORJEN without
the option (exit `2`) offers none of them. A program uses a feature only where the FORJEN it asks lists
it; through `--remote` it asks the other
machine's FORJEN, which may be older, and falls back when the option is refused (exit `2`).

| Feature | What it offers |
| --- | --- |
| `runs-list-cursor` | `runs list --cursor NEXT`; `next` in `run-list` when the page is full. Opaque: given back as printed |
| `runs-logs-after` | `seq` in every `run-log-record`, increasing and stable while the log is kept; `runs logs --json --after SEQ [--follow]` |
| `snapshot-remotes` | `remotes` in `engine-snapshot`: the names `--remote` accepts |
| `lab-propose-expect` | `lab propose NUMBER --expect OPPORTUNITY` (the entry as `lab opportunities --json` printed it) refuses if the last list was written again since; `--pack` must be the list's pack |
| `organizational-harness` | `harness`, `harness-discovery` and `harness-report`; `id`, `product`, `team`, `adopt` in a fleet `[[repo]]`; `org` in a profile's `[harness]` |
| `lab-export-repo` | `lab export --repo NAME` (repeatable): only the sessions whose `repo` is exactly that name; a session with no `repo` is left out when any is given |
| `self-lifecycle` | `self check [--json] [--refresh]`, `self update`, `self rollback`; the `self-check` document, whose `schema` is the string `forjen.self-check.v1` shared by the tools of the same distribution contract |
| `harness-tools` | `[tools.<name>]` (`version`, `update`, `install`) in a profile; `tools check [--online] [--json]` and the `tools-report` document |
| `repo-inventory` | `harness inventory [--json] [--history REPO]` and the `inventory-report` document; the `repo-inventory` documents `harness update` records under `orgs/<org>/inventory/` |
| `inventory-tasks` | `harness inventory --tasks --json` and the `inventory-tasks` document |
| `harness-checkouts` | `harness checkouts [ROOT] [--json]` and the `checkout-report` document |
| `live-flow` | `lab live [DIR]... [--follow] [--json]` and the `live-flow` document; `lab observe` and `delivery-observation`; `[flow]` in `harness.toml` |

### Frozen baselines

`schemas/baseline/<version>/` holds the schemas each release published, as it published them. A test
reads every one against the current code and fails when a field was removed or retyped, a field became
required, a value stopped (or started) taking null, a value was taken from a closed set (a state, a
class, a verdict), or a variant of a choice (a step of a session, an allowance of a finding) went away
or changed in any of those ways.

Adding a property, a value or a variant is the change this contract allows, except a property added to
an object that a released version prints closed (`additionalProperties: false`): programs built against
that version, FORJEN's own included, refuse fields they do not know, so such an addition goes in a new
document (as `feature-list` did in 0.4.1). A file FORJEN reads (a pack, a profile) may take new fields:
an older FORJEN refusing them is expected. 0.4.0 is additive over 0.3.0, 0.4.1 over 0.4.0, 0.5.0 over 0.4.1,
0.6.0 over 0.5.0, 0.7.0 over 0.6.0, 0.7.1 over 0.7.0, 0.7.2 over 0.7.1, 0.8.0 over 0.7.2, 0.9.0 over 0.8.0, 0.10.0 over 0.9.0, 0.11.0 over 0.10.0, 0.11.1 over 0.11.0, 0.12.0 over 0.11.1, 0.13.0 over 0.12.0, 0.14.0 over 0.13.0, 0.14.1 over 0.14.0, 0.15.0 over 0.14.1 and 0.16.0 over 0.15.0 by that test; their schemas are frozen in
`schemas/baseline/<version>/`.

The lab's outputs first appear in 0.4.0. `lab opportunities --json` and `lab proposals --json` print a
document with `schema` (`lab-opportunities`, `lab-proposal-list`) and never a bare array: no released
version printed them otherwise.

The engine's documents (the run, run list, run detail, run explanation, engine snapshot, engine operation,
engine reservations and external run schemas) first appeared in the 0.2.0 release candidate, and no stable
release carried them: v0.1.0 has none of them. 0.2.0 is their first stable version, so `schema` stays 1
for all of them. A release candidate is not a compatibility baseline: what the candidate called `usage_mb`
(one figure, in no stated dimension) is not in 0.2.0, and a reader written for the candidate has to follow
the fields below.

What the documents carry about the engine, in 0.2.0:

- A resource is registered and measured in three dimensions, never one figure. `memory_mb`, `disk_mb` and
  `tmpfs_mb` are what it was registered to need; `used.memory_mb`, `used.disk_mb` and `used.tmpfs_mb` are
  what its adapter last measured, and a dimension that was not measured is absent, never zero.
- `capacity` of `engine-snapshot` has `resources_mb` (memory still claimed by resources, tmpfs included),
  `disk_promised_mb` and `tmpfs_promised_mb`. The snapshot also has `queue`: `dir`, `scope` (`machine`,
  `user` or `isolated`) and `foreign`, the runs (`pid`, `user`) of other FORJEN queues seen on the machine.
- A run's `usage` has `pressure_seconds`, the time the machine was under critical memory pressure while it
  ran, absent when there was none. The events `pressure` and `pressure-over` and the incidents
  `pressure-while-running` and `over-reservation` are in its record.

The output of an adapter's `usage` and `list` commands is a contract too: every figure names its dimension
(`memory N`, `disk N`, `tmpfs N`, in megabytes; `list` puts them after a tab, `name<TAB>disk=12`). A bare
number (the form of the candidate), an unknown or repeated dimension, or a figure that is not a whole
number is not read as a measurement, and what was last measured stays ([engine.md](engine.md#resources)).

Two line formats are also stable: the export of `forjen runs export` (one JSON object per run, with
its events, samples, resources and incidents) and the records of `forjen runs logs --json` (`ms`,
`stream`, `text`).

## Compatibility

- A reader refuses a document whose `schema` is greater than the one it was written for.
- Within a `schema`, fields are only added, and a reader ignores the ones it does not know. A field
  that is absent means "not known", never zero.
- Removing or changing the meaning of a field, a state, a class or an exit code raises `schema`, is a
  breaking change in the changelog, and ships with the previous version still readable where FORJEN
  itself is the reader (profiles, locks, the ledger).
- The states of a run, the classes of a failure and the exit codes below are part of the contract.
  New ones may appear: a consumer treats one it does not know as "not passed, reason unknown".

## Exit codes

| Command | Codes |
| --- | --- |
| `verify`, `check`, `mutate`, `certified`, `trust` | `0` pass · `1` fail · `126` could not judge |
| `run` | the command's own when it ran · `75` no room within the wait, or stopped to give way to memory pressure · `124` time limit · `125` rejected or lost · `126` could not start · `143` cancelled · `130` interrupted |
| `engine operate` | `0` done · `1` refused |
| `runs current` | `0` the run's identifier is printed · `1` the process belongs to no run |
| `runs sync`, `engine schedule status` | `0` done, or maintenance not late · `1` a machine did not answer, or maintenance is late |
| `--remote` with a command that does not travel | `126` |
| any | `2` wrong usage |

## Environment

Read by FORJEN:

| Variable | Meaning |
| --- | --- |
| `FORJEN_HOME` | Where the user's trust decisions, local packs and scratch copies live. It does not place the engine's queue |
| `FORJEN_ISOLATED_ENGINE` | `/abs/dir`: a queue apart from the machine's, said aloud on every run. Where the machine declares its queue it is refused unless the machine file says `isolation = "allow"` |
| `FORJEN_ENGINE_ROLE` | `workstation` or `ci`, over the configuration; ignored for the machine's queue |
| `FORJEN_SESSION`, `FORJEN_AGENT`, `FORJEN_TASK`, `FORJEN_PLAN`, `FORJEN_WORKFLOW`, `FORJEN_DEPLOY`, `FORJEN_WORKER` | Labels recorded on the run |
| `FORJEN_CACHE`, `FORJEN_CACHE_DIR`, `FORJEN_CACHE_MAX_MIB` | The analysis cache |
| `FORJEN_TODAY` | Fixes the date used for expiries |

Read from outside the environment: `/etc/forjen/engine.toml` (owned by root, not writable by group or
others, in a directory that is root's too; `authority = "/abs/dir"`, `isolation = "allow"|"deny"`) names
the queue of the machine, `/etc/forjen/config.toml` (same conditions) holds that queue's settings, and the
home of the user database places the queue of a user who has none declared. `HOME`, `XDG_STATE_HOME` and
`FORJEN_HOME` do not. See [engine.md](engine.md#one-queue-per-machine).

Set by FORJEN for a supervised command:

| Variable | Meaning |
| --- | --- |
| `FORJEN` | `1`: the command runs under the engine |
| `FORJEN_RUN_ID` | The run it belongs to |
| `FORJEN_WORKERS` | The width it was admitted with (also in every `worker_env` of its profile) |
| `FORJEN_ISOLATED_ENGINE` | Only when the run is in a queue apart: that queue's directory, so that what the command starts queues in the same place |

Set for an adapter: `FORJEN_RESOURCE_KIND`, `FORJEN_RESOURCE_NAME`, `FORJEN_RESOURCE_TOKEN`,
`FORJEN_RESOURCE_RUN`.

### The organizational harness

`harness` (`harness.toml`), `harness-discovery` and `harness-report` are new documents, each `schema = 1`.
Existing contracts change only by optional fields, so files written before this version parse in it. The
reverse does not hold: 0.4.1 refuses unknown fields in a profile's `[harness]` and in a fleet `[[repo]]`
(`forjen verify` fails with `unknown field org`; `fleet status` fails on `adopt` or `id`), so a file written
with the new fields needs this version or later. Pin every machine and CI that reads a committed
`forjen.toml` or `fleet.toml` to the version that wrote it. The new optional fields are:
`id`, `product`, `team` and `adopt` in a fleet `[[repo]]`; `org` in a profile's `[harness]`; `harness.lock`
keeps the shape of `lock`. `harness` and the profile refuse unknown keys. The identity `git:<sha>`, the
five classes (`forjen-owned`, `portable`, `repo-specific`, `adapter`, `secret-bearing`), the states
(`found`, `unable`; `current`, `drift`, `moved`, `unable`) and the conflict ids are part of the contract;
the text printed for people and the layout of `$FORJEN_HOME/orgs/` are not. See
[harness-spec-v1.md](harness-spec-v1.md).

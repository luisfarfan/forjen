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
| `run` | the command's own when it ran · `75` no room within the wait · `124` time limit · `125` rejected or lost · `126` could not start · `143` cancelled · `130` interrupted |
| `engine operate` | `0` done · `1` refused |
| any | `2` wrong usage |

## Environment

Read by FORJEN:

| Variable | Meaning |
| --- | --- |
| `FORJEN_HOME` | Where the machine's state lives |
| `FORJEN_ENGINE_ROLE` | `workstation` or `ci`, over the configuration |
| `FORJEN_SESSION`, `FORJEN_AGENT`, `FORJEN_TASK`, `FORJEN_PLAN`, `FORJEN_WORKFLOW`, `FORJEN_DEPLOY`, `FORJEN_WORKER` | Labels recorded on the run |
| `FORJEN_CACHE`, `FORJEN_CACHE_DIR`, `FORJEN_CACHE_MAX_MIB` | The analysis cache |
| `FORJEN_TODAY` | Fixes the date used for expiries |

Set by FORJEN for a supervised command:

| Variable | Meaning |
| --- | --- |
| `FORJEN` | `1`: the command runs under the engine |
| `FORJEN_RUN_ID` | The run it belongs to |
| `FORJEN_WORKERS` | The width it was admitted with (also in every `worker_env` of its profile) |
| `FORJEN_HOME` | The home of the engine that runs it |

Set for an adapter: `FORJEN_RESOURCE_KIND`, `FORJEN_RESOURCE_NAME`, `FORJEN_RESOURCE_TOKEN`,
`FORJEN_RESOURCE_RUN`.

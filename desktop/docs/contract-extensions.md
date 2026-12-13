# Contract extensions the desktop uses or waits for

The desktop consumes only FORJEN's public, versioned documents. Where a screen needs something they do
not carry, it shows a pending card naming the gap instead of working around it: no direct reads of the
ledger, no parsing of output that is not a contract, no logic copied from the core.

## Resolved in FORJEN 0.4.1 (additive)

0.4.1 adds to the 0.4.0 contracts without changing any of them: every new field is optional, every new
document has its own schema, and the frozen 0.4.0 baselines still pass (`schemas/baseline/0.4.0`).
`forjen schema --features` (`feature-list`, its own document: `schema-index` keeps its closed 0.4.0
shape) names the new behaviours, so the desktop asks for them only where they are offered and keeps its
0.4.0 path elsewhere. A remote may run an older or newer FORJEN than this machine: log positions are used
there when the records it sends carry them. The compatibility test now also refuses a field added to an
object a released version reads closed.

| # | Extension | Contract | 0.4.0 fallback in the desktop |
|---|---|---|---|
| 1 | a cursor for the run list | `runs list --cursor NEXT`; `run-list.next`; feature `runs-list-cursor` | "Load older" asks again with twice the limit |
| 2 | the remotes the queue declares | `engine-snapshot.remotes`; feature `snapshot-remotes` | remotes typed in Settings |
| 4 | `doctor --json` | `doctor-report` (`checks[{ok,text}]`, `problems`) | the `ok` / `!!` lines of `doctor`, read as checks |
| 9 | log positions | `log-record.seq`; `runs logs --after SEQ`; feature `runs-logs-after` | a reconnection reads from the beginning and skips the records already received |
| – | the packs of the machine | `pack list --json` → `pack-catalog` | Skills shows only what the lab report saw |
| – | drafting the opportunity shown | `lab propose N --expect OPPORTUNITY`; feature `lab-propose-expect` | the number is taken as it is: the confirmation says which list it refers to |
| – | the versions of a pack | `pack history NAME --json` → `pack-history` (`restorable`) | rollback is not offered |

FORJEN fixes found while integrating, in the same release: a log segment read while it was being
compressed could be read twice (records repeated, a gap count below zero); `pack list --json` listed only
the skills that `pack.toml` names, not every `skills/<name>/SKILL.md` of the pack.

## Read by the desktop from 0.4.0

`lab-opportunities` (per pack: `--pack` is required), the `perf-report` fields of temporary resources,
disk, cleanup and reuse (`temp_dirs`, `resource_disk_mb`, `resource_tmpfs_mb`, `min_host_disk_free_mb`,
`resources_pending`, `cleaned`, `cleanup_pending`, `reused_seconds_saved`) and its `correlated` table
(repository and branch across runs, agent sessions, REIN and CI), `engine-reservations`,
`resource-list`, `perf-experiment-result` (with `insufficient-evidence` shown as such), `fleet apply
--dry-run`, `lab proposals ID --json`. Runs posted by CI (`external-run`, `runs observe`) arrive in the
run list as observed runs: the desktop offers no queue action on them.

## Read by the desktop from 0.6.0

`flow-report` (`lab flow --json --since-days N`, Verification Flow), `velocity-report` (`lab velocity DIR
--json --since-days N`, Delivery) and `pipeline-map` (`pipeline discover DIR --json`, Pipelines), as the
contract's own closed types. Each is asked only when the binary lists its schema; an older one gets the
screen's "needs 0.6" badge and a banner saying so. The desktop passes no `--release-tags` (deployment
frequency is then absent, with FORJEN's reason) and no `--parallel` (no scenarios): both are a person's
choice that the screens do not offer yet.

## Read by the desktop for an organization

`harness-report` (`harness status|plan --json`, run in the harness root), `harness-discovery` (`harness
discover ROOT --json`), and, since 0.8.0, `bottleneck-report` (`lab bottlenecks --json --since-days N
[--experiments DIR]`) and `perf-experiment-list` (`lab experiments DIR --json`; exit 126 still carries the
list); since 0.8.0 `inventory-report` (`harness inventory ROOT --json`), and since 0.9.0 `inventory-tasks`
(`harness inventory ROOT --tasks --json`) and `checkout-report` (`harness checkouts ROOT --json`), each
read only when the person asks, with exit 126 still carrying the document. Each request is made with `FORJEN_ORG` in its own environment (`Request::InOrg`), never set for the
process. A FORJEN that does not list the schema, or answers `unrecognized subcommand`, gets "not available
with the installed FORJEN", never a failure. `harness plan` reads every repository (minutes) and
`harness discover` a whole workspace: both are asked only when the person asks.

## Read by the desktop for the live flow

`live-flow` (`lab live --follow DIR…`, one document per line and per change), since 0.13.0, listed by
`forjen schema`. Its types accept fields added later. A FORJEN without it gets "needs FORJEN 0.13".

## Still pending

| # | Extension | Today | Why it waits |
|---|---|---|---|
| 3 | a `retry` engine operation | retry is not offered; a machine failure is said | needs an engine decision on provenance and idempotency of a re-run |
| 5 | a list of past `lab experiment` results | the experiments compared in this session are shown | FORJEN keeps no record of experiments; the desktop does not keep one of its own |
| 6 | the evaluation fingerprint in `lab proposals ID --json` | the terminal prints it (`forjen lab proposals ID`) | a review is a person's act at a terminal; showing the fingerprint here would not make the desktop a reviewer, so it is low priority |
| 7 | tokens per run in the run document | tokens come only from the lab's report | the engine does not see an agent's tokens |
| 8 | coverage in the `verify` document | the coverage trend card is pending | coverage is not a FORJEN measure yet |
| 10 | a list of the organizations of this machine (`--json`) | the person names each organization and its harness root in Settings | Desktop never reads `$FORJEN_HOME/orgs/`; a CLI listing would be the proper source |

None is needed for the desktop to work; each is a generic, versioned addition for FORJEN to decide on.

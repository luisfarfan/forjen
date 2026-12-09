# Evidence

Measured on a MacBook Pro M5 (macOS 27), release build, on 2026-12-09:

- against FORJEN 0.4.1 built from this branch and the stable 0.4.0 installed on the machine;
- with the real queue of the machine (about 15.6k runs) and its two remotes, `legion` (Linux, 16 cores)
  and `proxima-ci` (`ci-vm`, 8 cores), both on 0.4.0;
- with synthetic queues of 100 000 and 1 000 000 runs (`forjen runs import` of generated exports, in
  an isolated engine: `FORJEN_ISOLATED_ENGINE`).

Heavy work went through `forjen run`, behind the test suites that were using the machine at the same time.

## The app (release, `forjen-desktop`, 21.4 MB)

Launched with `FORJEN_DESKTOP_REPORT_STARTUP=1`, a scratch `FORJEN_DESKTOP_HOME`, then left on Overview:

| Queue | First frame | RSS at 20 s / 80 s | CPU at rest, 60 s | Helper processes left running |
|---|---|---|---|---|
| real (15.6k runs, 2 remotes) | 282 ms (first launch after build) | 124 / 90 MB | 0.03 s | 0 |
| 100 000 synthetic | 111 ms | 114 / 103 MB | 0.04 s | 0 |
| 1 000 000 synthetic | 148 ms | 115 / 87 MB | 0.02 s | 0 |

Each read is a `forjen` process that ends with its answer: none outlives it. A followed log is the only
long-lived one, and only while a live run is open.

## Histories (`examples/certify.rs`, the path the Executions screen takes)

| Queue | First page | Whole history by cursor | Search / filter | Live merge | Memory |
|---|---|---|---|---|---|
| real M5, 0.4.1 | – | 15 600 runs, 8 pages, 0.62 s | – | – | 54 MB |
| real M5, 0.4.0 (no cursor) | 2 000 runs, 142 ms | by growing limit | – | – | 23 MB |
| 100 000 | 50 ms | 51 pages, 3.2 s, none repeated | 8 ms / 1.5 ms | 16 ms | 136 MB |
| 1 000 000 | 65 ms | 125 pages up to the cap of 250 000, 6.8 s, none repeated; the cursor of the rest kept | 18 ms / 3 ms | 23 ms | 315 MB |

FORJEN side: importing 1 000 000 runs took 168 s and 14 MB; the queue holds them in 577 MB. A page of
2 000 costs FORJEN 50–100 ms at any depth.

## Real data and remotes

- Overview, Executions, Machines, Projects, Code Quality, Skills, Governance, Skill Evolution and
  Performance Lab against the machine's own FORJEN home, read only.
- `engine snapshot` names the remotes `ci-vm` and `legion`; both answer (0.03–0.19 s). They run 0.4.0:
  their histories are read by growing limit, their logs from the beginning, until they run 0.4.1, and
  the desktop switches by itself when their answers carry cursors and positions.

## Tests

- core: 70 unit tests; 11 contract tests that run the real `forjen` in an isolated queue and
  `FORJEN_HOME`, required in CI against the stable 0.4.0 (checked out at `v0.4.0`) and run here against
  both 0.4.0 and 0.4.1.
- UI: 18 headless tests driving the whole window against recorded answers (every screen, confirmations,
  the acknowledgement of irreversible operations, resend under the same id, reconciliation, cursor
  pages, log resumption without loss or repeat, stale answers dropped).
- FORJEN core: the tests of what this branch adds (pack catalog, feature list, `lab propose --expect`,
  half-written log lines, the additivity of released contracts, closed objects included).
- `cargo clippy -D warnings`, `cargo fmt --check`, `forjen verify` of the repository.

## Independent review

A reviewer with no part in writing the integration read it against the requirements. What it found
and what was done:

| Severity | Finding | Done |
|---|---|---|
| medium | `features` added to `schema-index` broke strict 0.4.0 readers (closed object) | `schema --features` prints its own document; `schema-index` is back to its 0.4.0 shape; the compatibility test now refuses a field added to a closed printed object |
| medium | "Draft a proposal" could draft another opportunity: the list it numbers is rewritten by any later listing | `lab propose N --expect OPPORTUNITY` refuses if entry N changed; the desktop sends the opportunity it showed |
| medium | a transient failure reading a run's state ended its log follow | an unreadable state is one more bounded attempt, read again next tick |
| low | an operation on its way was listed as unanswered and offered for resend | only operations not in flight are offered |
| low | a half-written last log line could be delivered cut, its end lost | the reader keeps only finished lines; the half one arrives whole at the same position |
| low | remotes never used log positions | used when the remote's records carry them |
| low | a failure before any answer was later reported as "interrupted" | it is closed when said; queue operations stay open for reconciliation |
| low | two desktop instances could lose entries during compaction of the audit record | writing and compacting take a file lock; test with two writers |

The earlier review (the first version of the app) and its fixes are in the history of this file.

## Limitations

- Not signed or notarised; Windows is not packaged; Linux is built and tested in CI, not run on a
  Linux desktop.
- Remotes on 0.4.0 have no cursors or log positions: their histories are read by growing limit (bounded
  by the history limit of Settings), and a reconnecting follow skips what it already received.
- The Executions screen holds at most 250 000 runs; older ones are reached by filters or "Load older"
  after narrowing. The 1M figure is FORJEN's queue, not the window's memory.
- The ⌘K search ranks fuzzily and caps each group; the Executions filter is exact.
- Pending contracts (3, 5, 6, 7, 8) are listed in `contract-extensions.md`; their screens say what they
  cannot show instead of guessing it.
- A proposal is approved only by `forjen lab review`, which FORJEN accepts from a person at a terminal
  of their own, or with the fingerprint of the evaluation they read pinned; never from an agent or from
  the proposal's author. The desktop opens that terminal with the command ready and never approves on
  its own. The identity is the machine user and the terminal FORJEN sees, not a cryptographic signature.

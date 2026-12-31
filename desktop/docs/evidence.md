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

## PRISM UI 0.3.0 (before and after, gpui-pre and gpui-fast)

The same measurement (`FORJEN_DESKTOP_REPORT_STARTUP`, `ps` CPU time and RSS, `footprint`; screens,
scrolling and toggles driven by synthetic keys and scroll events) ran on three release binaries, one
after the other, with the real queue, a scratch `FORJEN_DESKTOP_HOME` and defaults (Liquid Glass, Balanced,
Live): *before* is `main` at 8a8ecf8 (GPUI Kit only), *pre* and *fast* are this branch on each
backend. Binary: 21.4 MB before, 21.8 MB pre, 23.9 MB fast.

| | before | PRISM, gpui-pre | PRISM, gpui-fast |
|---|---|---|---|
| First frame (3 launches) | 266 / 206 / 186 ms | 245 / 193 / 171 ms | 406 / 215 / 193 ms |
| RSS at 20 s / 80 s | 102 / 97 MB | 127 / 86 MB | 106 / 79 MB |
| Physical footprint at 20 s / 80 s | 198 / 199 MB | 89 / 83 MB | 244 / 161 MB |
| CPU at rest, Overview, 60 s | 0.16 s | 0.17 s | 0.96 s |
| CPU, Executions live (a run followed), 60 s | 0.35 s | 0.51 s | 0.99 s |
| CPU, 80 scroll steps over the Executions table | 8.1 s | 12.4 s | 18.7 s |
| 40 light/dark toggles: CPU, RSS before → after | 5.3 s, 108 → 109 MB | 6.9 s, 88 → 90 MB | 10.2 s, 104 → 102 MB |
| Helper processes left running | 0 | 0 | 0 |

What the numbers came to:

- **The animated meter.** A first run had the Overview at rest at 0.33 s per 20 s against 0.08 s. A
  `sample` of the process showed the display link drawing frames with nothing moving on screen:
  PRISM's `ProgressBar` animates every change of value, and the memory meters change a little on every
  3-second snapshot. `ui::meter` now draws the bar from tokens without animation (gap 11 in
  `prism-upstream.md`); at rest the Overview went back to 0.01–0.05 s per 20 s, like before.
- **Scrolling** is driven by synthetic scroll events whose delivery takes 37–60 s for 80 steps, and the
  CPU follows the wall time: about 0.26 s of CPU per second of scrolling in every variant (before,
  Liquid Glass, Performance policy, Professional), and with a manual cadence the PRISM build used
  9.3 s against 10.5 s before. The difference in the table is the time the events took, not the table.
- **Light/dark** recomputes PRISM's tokens and redraws native glass: 0.17 s per toggle against 0.13 s.
  It is a choice made by hand, and memory comes back to where it was.
- **Backend.** gpui-fast is worse on every measure here: six times the CPU at rest, twice with a live
  log, twice the physical footprint and 2 MB larger. **gpui-pre stays the default**; gpui-fast is
  built and linted in CI so either can be chosen again from evidence.

Liquid Glass sits on the sidebar, the toolbar capsule and floating surfaces only (Balanced: at most
8 per window); the cards, tables and logs are plain token surfaces in every look. The Performance
policy draws no native glass at all.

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

## Desktop 0.5.0: the four pillars (before and after)

Measured on 2026-12-10, on the same machine, against FORJEN 0.11.1, with the real queue (~21.7k runs, the
remotes `ci-vm` and `legion`) and a scratch `FORJEN_DESKTOP_HOME` with one organization (its harness of 20
repositories and its experiments folder) and two projects. Each binary was launched with
`FORJEN_DESKTOP_REPORT_STARTUP=1` and left on the Overview for 40 s; `ps` gave RSS and CPU time,
`footprint` the physical footprint, and the descendants of the process were sampled for 40 s. *before* is
`main` at 10c7952 (Desktop 0.4.0), *after* this branch; release builds, gpui-pre. Binary: 22.8 MB before,
23.1 MB after.

| | before (2 launches) | after, first build (2 launches) | after, still text (1 launch) | after, every screen done (2 launches) |
|---|---|---|---|---|
| First frame | 141 / 193 ms | 145 / 147 ms | 135 ms | 151 / 168 ms |
| RSS at 40 s | 132 / 133 MB | 136 / 135 MB | 138 MB | 134 / 135 MB |
| Physical footprint at 40 s | 192 / 103 MB | 212 / 211 MB | 196 MB | 193 / 193 MB |
| CPU time at 20 s / 40 s | 0.29 / 0.38 s; 0.26 / 0.31 s | 1.41 / 1.45 s; 1.94 / 1.98 s | 0.30 / 0.36 s | 0.29 / 0.38 s; 0.29 / 0.37 s |
| `forjen` processes started in 40 s | 9; 5 | 13; 15 | 13 | 9; 12 |

The first build's Overview drew a spinner in each block while its documents were read (a harness's status
takes ~6 s): each spinner animates every frame, and five at once cost ~1.5 s of CPU. The released build says
"Reading…" in still text: CPU back to the baseline. The extra processes are the Overview's new reads, each
once per organization chosen and ended with its answer (harness status ~6 s, bottlenecks and experiments
~0.2 s each, `certified` ~20 ms per repository, one at a time, at most 200); none outlives its answer, and a
read for an organization no longer chosen is stopped.

## Desktop 0.6.0: an engineering control plane (before and after)

Measured on 2026-12-11 on a MacBook Pro (M5, 18 cores, 48 GB, macOS 27.2), against FORJEN 0.12.0, with the
real queue and remotes (`ci-vm`, `legion`) and a scratch `FORJEN_DESKTOP_HOME` with the organization
`proxima` (a harness of 20 repositories). The machine was shared with other work throughout (load average
7–8), so the figures are compared pairwise, launched back to back. *before* is Desktop 0.5.1 as installed
(`/Applications/FORJEN.app`), *after* this branch; release builds, gpui-pre.

| | before (0.5.1) | after (0.6.0) |
|---|---|---|
| First frame, 3 launches (`FORJEN_DESKTOP_REPORT_STARTUP=1`) | 191 / 137 / 149 ms | 197 / 175 / 149 ms |
| CPU time over 60 s idle on the Overview, after 25 s | 0.26 s | 0.09 s |
| Physical footprint (`footprint`) | 90 MB | 106 MB |
| Idle wake-ups per second · energy impact (`top`) | 6 · 0.2 | 10 · 0.0 |
| Binary | 23.20 MB | 23.22 MB |

The footprint grows by 16 MB: the sidebar draws every screen (18 items instead of 5), and the Skills,
Performance and Bottlenecks tables hold their rows. Idle CPU is lower. No WebView, no new dependency.

Screen changes, as the 18 captures in light and dark show (taken with background accessibility actions,
the window never brought forward): the sidebar names every screen under its pillar, with Settings at its
foot; the toolbar holds the screen's title and area, the organization and search; machines appear once,
in the status bar, with one freshness rule. Repositories, Code quality, Delivery and Pipelines open the
repository with the most recent activity and say why, instead of asking for one. Skills, Performance and
Bottlenecks are tables (`ui::table`, composed from PRISM's tokens: `docs/prism-upstream.md` 15).

### Liquid Glass: why the sidebar looked grey

PRISM resolves glass correctly here: Settings → "What PRISM draws on this Mac" shows native Liquid Glass
(`NSGlassEffectView`) on the sidebar, the toolbar capsule and popovers, and *emulated translucency* for
glass over scrolling content, with PRISM's reason (`NeedsWindowComposition`). The grey comes from the GPUI
backend. gpui-pre draws the app in one Metal layer and places native views beneath it: a glass view there
samples only what is behind the window (the desktop), never the app's own content, so in a window capture
it is a flat panel. PRISM's own gallery on the same Mac, built with gpui-pre, shows the same grey sidebar
and capsule; built with gpui-fast (window composition), the sidebar is luminous and the toolbar refracts
the content scrolling beneath it.

gpui-fast was measured against gpui-pre with the same build of this branch (release, scratch home, same
Mac):

| | gpui-pre (default) | gpui-fast |
|---|---|---|
| First frame | 113–123 ms | 125–352 ms |
| CPU over 60 s idle | 0.00 s (0.20 s with live reading) | 0.46–0.54 s |
| Idle wake-ups per second | 2 | 184 |
| Energy impact (`top`) | 0.08 | 0.66 |
| Physical footprint | 209 MB | 170 MB |

gpui-fast keeps its display link running whenever the window is visible (`start_display_link` in
gpui-fast-macos 0.1.22), so an idle window wakes 184 times a second: an eightfold energy cost for a window
that is open all day. gpui-pre stays the default. The glass PRISM resolves is native and correct on both;
in-window refraction waits for a gpui-fast that pauses its display link when nothing changes, proposed
upstream. No glass is faked meanwhile.

### Data checked against FORJEN's documents

Each figure on screen was traced to the document it comes from. Fixed in the desktop:

- Skills summed one version of each skill (the lab report counts a skill per version): rein-audit showed
  6 sessions instead of 109. Versions are now added, and a skill is its name in its pack.
- The pack catalogue, its history and lint were read without the organization, so the organization's pack
  names were refused ("no pack named engineering"). They are read as it now; an organization's pack
  rollback and proposal drafting are shown as the person's terminal command, since a change is never made
  as an organization.
- Code quality showed PASS for a `selected`-scope verification, which the contract says is never a
  certification: PARTIAL now.
- Delivery showed "0 minutes" of gates per change where FORJEN wrote 0 for no recorded gate: "not on
  record", with the reason (`docs/engine-gaps.md` 13).
- Agents headlined 13.7B tokens of which 13.5B were cache reads: tokens without cache reads are the basis
  everywhere now, cache reads named apart. Its "verifications asked" sat beside the machine's runs of every
  organization (`lab analyze` does not filter runs: `docs/engine-gaps.md` 11), now labelled so.
- Verification Flow drew 0 sessions and 0 runs for changes nothing was joined to: "not joined". Its
  "commit" step is the starting commit, named so. Changes after Commit stay unjoined because the records
  predate REIN 3.2's `integrated` (0 of 101 archives carry it): no backfill.
- Runs shows the chosen organization's repositories by default, every organization on request; the
  Overview's 24 hours are labelled as the machine's, every organization, with the floor stated once.

Not fixed here, recorded as engine gaps: `certified --remote` refuses (exit 126) although its help offers it
(6, 7); the performance report names machines only by digest (9).

### Independent review

Two reviews ran on the change without the author's conclusions: code (correctness, races, ids, UI-thread
I/O, contracts) and UX with data honesty (from the captures). Code review: one important finding (drafting
a proposal from an organization's opportunity went out without the organization) and five minor ones
(UI-thread `stat` on every notification without an organization, a stale "opened for you" reason, Flow
joining sessions by the wrong step, same-named skills of two packs merged, the rollback command naming an
organization the catalogue was not read as); all fixed, with tests. The UX review re-scored the 36 captures
after each round of fixes: 5/10, 6/10, 7/10, 7/10. Its last findings, fixed after: a pointer to a Settings
entry the screen does not show, a rate's count read as its sample size, a per-session rate over a base
other than its headline's, Code quality's two contradicting lines, a saturated machine drawn neutral, and
paths clipped at the repository's name. Not reached: the 9/10 asked for. What holds it back is named in the
pull request: the Overview's figures are the machine's, the run history is a window, machines in the
performance report are digests, bottleneck rows are FORJEN's per kind and have no action of their own.

### Limitations

- In two of ten capture passes, a screen took 5–30 s to report its selection to the accessibility client
  while the machine was loaded (load average ~7.5). A 200 s sample of the main thread over two further
  passes found it idle (no app work); the delay was not reproduced and its cause is not established.
- The accessibility tree exposes controls, not text or tables (`docs/prism-upstream.md` 13).

## Where a run broke (2026-12-31)

`forjen-desktop-core::failure` over the 297 failed runs of one machine in two days whose logs were kept. The first
version, tried on 14 of them, left 169 of the 297 unread, most of them pytest's; with pytest's sections and esbuild's
errors, 45 are. Where pytest prints its summary, the count is the same in 96 of 97 (one names two errors alike, said
once). Ten Vitest runs were compared the same way: the same count in each.

Nothing is inferred: a log in another form (a script's own test report, a wrapper's refusal) shows its last lines and
says so. The class stays FORJEN's: emulators that found their port taken are recorded as `code`.

## Live board (2026-12-30)

| | |
|---|---|
| A real document of 437 nodes and 364 relations (21 repositories) | 4 pieces that need a person, 6 moving |
| Putting it together, debug build, one run | 2 ms, only when the document changes |
| The first document from FORJEN 0.13.0, load average ~10 | 8.0 s (5.0 s user, 16.1 s system): the time is the engine's |

Not measured: frames, energy. The figures below are of the graph it replaced.

## Live, the graph of 0.7.0 (2026-12-13)

MacBook Pro M5, 120 Hz, release build, gpui-pre, window of 1320 × 860, 20 real repositories of one
organization. `FORJEN_DESKTOP_REPORT_FRAMES=900` pans and zooms the picture for 900 frames and prints what each
took; the larger scenes are copies of the real document under other names.

| Document | Work of a frame p50 / p95 / p99 | Between frames p50 / p95 / p99 | RSS after |
|---|---|---|---|
| real: 255 nodes, 188 relations, at 120 Hz | 0.81 / 1.25 / 1.92 ms | 7.98 / 8.47 / 9.45 ms | 153 MB |
| ×4: 1020 nodes, 752 relations, at 120 Hz | 1.48 / 2.25 / 2.73 ms | 8.27 / 8.96 / 11.88 ms | 159 MB |
| ×16: 4080 nodes, 3008 relations, at 120 Hz (two launches) | 1.59 / 2.44 / 3.11 and 1.82 / 2.75 / 3.25 ms | 8.17 / 8.82 / 10.02 and 8.32 / 8.88 / 10.87 ms | 200–362 MB |
| ×16, when macOS gave the window 30 Hz | 3.58 / 5.86 / 6.64 ms | 33.33 / 33.68 / 33.81 ms | 200 MB |

*Work* is from the start of the view's render to the end of its painting, on the CPU; the GPU is not in it.
Nothing was selected. In about half the launches with the window behind others macOS asked for a frame every 33 ms
instead of 8.33: the build before the review and this one, launched in turn, were each given both. There the
processor runs slower and the work of a frame takes longer, still under 8.33 ms. The first two rows are of the
build before the review; the ×16 ones of this build.

| | |
|---|---|
| Scene and layout, 380 / 1900 / 7600 nodes, p95 | 0.33 / 1.66 / 7.48 ms, only when the document or the question changes |
| From FORJEN making a document to its being painted | 12–83 ms at 120 Hz, up to 187 ms at 30 Hz; the first document, 3.4 s after it began to read 20 repositories |
| From a write to FORJEN's document (`docs/evidence/live-flow.md` of the engine) | p95 507 ms: under 0.7 s in all |
| CPU with Live open and nothing moving, 20 s | 0.00–0.08 s in the desktop; FORJEN's own in the engine's figures |
| First frame, 3 launches in turn: installed 0.6.0, this build | 183 / 206 / 117 ms, 110 / 82 / 79 ms (the installed one is a signed bundle, this one is not) |
| RSS on the Overview after 40 s: installed 0.6.0, this build | 137 MB, 144 MB |

Not measured: GPU time, energy, the other backend (it builds and passes the lint).

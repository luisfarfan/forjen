<h1>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../brand/logo/forjen-horizontal-dark.svg">
  <img src="../brand/logo/forjen-horizontal.svg" alt="FORJEN" height="48">
</picture>
<br>Desktop
</h1>

The graphical control center of FORJEN: native (Rust, [PRISM UI](https://github.com/luisfarfan/prism-ui)
`=0.3.1` on [GPUI Kit](https://github.com/longbridge/gpui-kit) `=0.13.0`), local-first, no WebView, no
JavaScript, no server. It is optional: a workspace of its own, so the `forjen` CLI never builds a
graphical dependency.

PRISM UI is its only visual source: colours, type, geometry, elevation, icons, materials and motion.
Settings → Appearance chooses the look (Liquid Glass, Professional, Material Expressive, Minimal),
light, dark or the system's, PRISM's performance policy (Balanced, Performance, Visual Fidelity) and
the density; they are kept in the desktop's settings. On macOS 26 Liquid Glass is native glass on the
sidebar and the toolbar; tables, logs and cards never carry it. Visual work follows `AGENTS.md` here and
the `forjen-desktop-ui` skill; what PRISM lacks is listed in `docs/prism-upstream.md`.

It does not run anything itself and owns no data. Everything it shows, it read from the `forjen`
binary's versioned JSON documents; everything it changes, it asked `forjen` to change, after the person
confirmed it. It never opens FORJEN's ledger or SQLite.

## Build and run

```sh
cd desktop
cargo run --release -p forjen-desktop
```

It finds `forjen` in `FORJEN_DESKTOP_BIN`, Settings, `~/.local/bin`, `~/.cargo/bin`, `PATH`, then the usual
folders of a person's programs, which macOS leaves out of an app's `PATH`; what it runs gets that same list after
the `PATH` it was opened with (`crates/forjen-desktop-core/src/path.rs`). Remotes are the names `forjen --remote NAME` already knows (Settings → Remotes).
Its own files (settings, the log of operations) live in `FORJEN_DESKTOP_HOME`, else the platform's
application-data folder.

Linux needs the system libraries GPUI Kit lists for Ubuntu 24.04 (see `.github/workflows/desktop.yml`),
and gets PRISM's fallbacks (translucent or solid), not native glass.

The GPUI backend is `gpui-pre` (the published GPUI, default); `--no-default-features --features
gpui-fast` builds the other one PRISM supports. `docs/evidence.md` measures both.

`scripts/package.sh` builds and packages for the current platform into `dist/`: `FORJEN.app` and a
`.dmg` on macOS, a tarball with a `.desktop` entry on Linux. Neither is signed.

## Tests

```sh
cargo test --workspace                     # core, contract (needs a forjen binary), headless UI
FORJEN_DESKTOP_BIN=/path/to/forjen FORJEN_DESKTOP_CONTRACT=1 cargo test -p forjen-desktop-core --test contract
FORJEN_ISOLATED_ENGINE=/path/to/queue cargo run --release -p forjen-desktop-core --example certify -- /path/to/forjen
```

With `FORJEN_DESKTOP_CONTRACT=1` the contract tests fail instead of skipping, and require FORJEN 0.4.0 or
later; CI runs them against the `forjen` of the same commit and against 0.4.0 built from its tag.
`certify` reads a queue of any size the way the Executions screen does and prints the times and memory
(see docs/evidence.md).

- `forjen-desktop-core`: unit tests of every projection (health, alerts, day stats, projects, ops,
  cadence, audit, request argument lists) and **contract tests** that run the real `forjen` in a queue
  of their own and parse what it writes.
- `forjen-desktop`: **UI tests** with GPUI Kit's headless harness. The whole window is driven against
  answers recorded from a real `forjen` (`tests/fixtures`, anonymised); they render every screen,
  open a run, check that nothing is sent before the person confirms, and that a FORJEN that does not
  answer is said, not hidden.

## Screens

The menu starts with what a person opens every day, then where time goes, then the agents and what they
are taught. What is about one repository, or about all of them, opens from Repositories. The
organization chosen in the toolbar is the context of every organization screen: each of its requests
carries `FORJEN_ORG`, and an answer for another organization is dropped. `docs/coverage.md` maps every
capability to its document, screen and the decision it allows; `docs/engine-gaps.md` lists what the
engine does not offer yet.

| Menu | Screens | What a person decides there | Backed by |
|---|---|---|---|
| Overview | one | what needs a person, as one list with the most serious first (machines, conflicts, repositories behind the standard or that cannot be checked); how the last 24 hours' checks went; whether the current code is proven; where the checks' time goes; each opens its detail. No score | `engine snapshot`, `runs list`, `harness status`, `certified`, `lab bottlenecks` |
| Live | one | what is being worked on, how far each change has come and what it needs | `lab live --follow` |
| Runs | one | why a run failed; queue operations on it (confirmed, recorded, never on observed or another machine's runs) | `runs list/show/explain/logs`, `engine operate` |
| Repositories | the list, with Standard and Packs beside it; of each one, Code quality, CI/CD and Setup | which repositories need something and the command that settles it; whether their current code is proven; the tools and workspace of the harness; packs, versions, consumers, fleet; debt, hotspots, the gate and mutation testing; what CI declares; adopting FORJEN in stages and rolling back | `harness status/plan/discover/checkouts/inventory`, `tools check`, `certified`, `verify --static`, `verify`, `mutate`, `check`, `trust`, `init`, `rollback`, `pack list/history/rollback/lint`, `fleet status/apply`, `pipeline discover` |
| Machines | one | capacity, pause, reservations | `engine snapshot/operate/reservations` |
| Time and delivery | Where time goes · Delivery | which checks take the most time, what is wrong with each, where its fix stands and whether waiting for a turn is the problem; folded below: checks made again on the same code, each change from its plan to production (unknown, never 0, when the planner's checks were not recorded), this machine's runs by any grouping and by day, and every measure with its runs. Delivery: how long changes take to reach the main branch, how many land and how many are undone | `lab bottlenecks`, `lab experiments`, `lab flow`, `lab perf`, `lab analyze`, `lab velocity` |
| Agents and skills | Agents · Skills · Skill proposals · Experiments | agents, models, tokens; skills; drafting, evaluating and publishing skill proposals (review at a terminal); the improvement loop with `forjen-improve` and an agent a person invokes; experiments with their record and verdict | `lab analyze`, `lab propose/proposals/evaluate/publish`, `lab experiments` |
| Settings | one | binary, remotes, organizations, manifest, cadence, look; diagnostics; this session's operations | local settings, `doctor --json` |

What FORJEN does not offer yet is shown as such, on a dashed card naming what is missing; see
[docs/contract-extensions.md](docs/contract-extensions.md).

Texts are in English in the code and in Spanish in `forjen-desktop-core/src/i18n/es/`; a test fails when one has no
translation. The words used are in `docs/glossary.md`.

Keys: ⌘K search screens, projects, runs, packs, skills, proposals and machines, ⌘1–⌘9 the first nine of the menu, ⌘R read again, ⌘B sidebar, ⇧⌘L theme, ⌘, settings, Esc
closes the detail (Ctrl on Linux).

See [docs/architecture.md](docs/architecture.md) and [docs/evidence.md](docs/evidence.md).

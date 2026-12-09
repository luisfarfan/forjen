# FORJEN Desktop

The graphical control center of FORJEN: native (Rust, [GPUI Kit](https://github.com/longbridge/gpui-kit)
`=0.13.0`), local-first, no WebView, no JavaScript, no server. It is optional: a workspace of its own,
so the `forjen` CLI never builds a graphical dependency.

It does not run anything itself and owns no data. Everything it shows, it read from the `forjen`
binary's versioned JSON documents; everything it changes, it asked `forjen` to change, after the person
confirmed it. It never opens FORJEN's ledger or SQLite.

## Build and run

```sh
cd desktop
cargo run --release -p forjen-desktop
```

It finds `forjen` in `FORJEN_DESKTOP_BIN`, Settings, `PATH`, `~/.cargo/bin`, `~/.local/bin` or
`/opt/homebrew/bin`. Remotes are the names `forjen --remote NAME` already knows (Settings → Remotes).
Its own files (settings, the log of operations) live in `FORJEN_DESKTOP_HOME`, else the platform's
application-data folder.

Linux needs the system libraries GPUI Kit lists for Ubuntu 24.04 (see `.github/workflows/desktop.yml`).

`scripts/package.sh` builds and packages for the current platform into `dist/`: `FORJEN.app` and a
`.dmg` on macOS, a tarball with a `.desktop` entry on Linux. Neither is signed.

## Tests

```sh
cargo test --workspace                     # core, contract (needs a forjen binary), headless UI
FORJEN_DESKTOP_CONTRACT=1 cargo test ...   # fail, instead of skip, when no forjen binary is found
FORJEN_DESKTOP_LAB_BIN=/path/to/forjen-0.4 cargo test -p forjen-desktop-core --test contract
```

- `forjen-desktop-core`: unit tests of every projection (health, alerts, day stats, projects, ops,
  cadence, audit, request argument lists) and **contract tests** that run the real `forjen` in a queue
  of their own and parse what it writes.
- `forjen-desktop`: **UI tests** with GPUI Kit's headless harness. The whole window is driven against
  answers recorded from a real `forjen` (`tests/fixtures`, anonymised); they render every screen,
  open a run, check that nothing is sent before the person confirms, and that a FORJEN that does not
  answer is said, not hidden.

## Screens

| Area | What it shows | Backed by |
|---|---|---|
| Overview | health per machine, runs in the last 24 h, alerts (clickable), opportunities | `engine snapshot`, `runs list`, `lab analyze` (0.4) |
| Projects | projects found in the history plus added by hand; check, stack, adoption (`init` plan, local/versioned, rollback), approval | `check`, `verify --static`, `trust`, `init --dry-run`, `init`, `rollback` |
| Executions | virtualized table of all runs, filters, search, detail, explanation, live log, cancel/withdraw/suspend/continue/priority | `runs list/show/explain/logs --follow`, `engine operation` |
| Machines | CPU, memory, swap, disk, workers, capacity per profile, queue pause/resume, resources, foreign runs | `engine snapshot` (`--remote`) |
| Code Quality | static verdict, debt, hotspots, the quality gate, mutation testing, trend from the history | `verify --static`, `verify`, `mutate`, `runs list` |
| Agents | requesters from the history; models, tokens, tools from the lab | `runs list`, `lab analyze` (0.4) |
| Skills | catalogue, usage, problems | `lab analyze` (0.4) |
| Governance | fleet, pack lint, approvals, rule changes (a loosening is red) | `fleet status`, `pack lint`, `trust` (0.4) |
| Performance Lab | bottlenecks, critical paths, reused evidence, groups | `lab perf` (0.4) |
| Skill Evolution | proposals; evaluation, review and publication are handed to the terminal | `lab proposals` (0.4) |
| Settings | binary, remotes, manifest, cadence, theme; diagnostics (`forjen doctor`); this session's operations; unanswered operations | local settings, `doctor` |

What FORJEN does not offer yet is shown as such, on a dashed card naming what is missing; see
[docs/contract-extensions.md](docs/contract-extensions.md).

Keys: ⌘K search everything, ⌘1–⌘9 screens, ⌘R read again, ⌘B sidebar, ⇧⌘L theme, ⌘, settings, Esc
closes the detail (Ctrl on Linux).

See [docs/architecture.md](docs/architecture.md) and [docs/evidence.md](docs/evidence.md).

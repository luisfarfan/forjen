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

| Area | What it shows | Backed by |
|---|---|---|
| Overview | health per machine, runs in the last 24 h, alerts (clickable), opportunities | `engine snapshot`, `runs list`, `lab analyze` |
| Projects | projects found in the history, added by path or by folder; adoption in stages (read, shadow mode, approval, versioned) with previews; an improvement plan from the analysis; rollback | `check`, `verify --static`, `trust`, `init --dry-run`, `init`, `rollback` |
| Executions | virtualized table of all runs, paged by cursor, filters, search, detail, explanation, live log resumed by position, cancel/withdraw/suspend/continue/priority (never on observed runs or another machine's) | `runs list --cursor`, `runs show/explain`, `runs logs --follow --after`, `engine operate` |
| Machines | CPU, memory, swap, disk, workers, capacity per profile, queue pause/resume, temporary resources, reservations for other engines, the remotes the queue declares | `engine snapshot` (`--remote`), `engine reservations` |
| Code Quality | static verdict, debt, hotspots, the quality gate and mutation testing (confirmed and recorded), trend | `verify --static`, `verify`, `mutate`, `runs list` |
| Agents | requesters from the history; models, tokens, tools from the lab | `runs list`, `lab analyze` |
| Skills | the packs of the machine and their skills, use in the period, opportunities per pack, a proposal drafted from one | `pack list`, `lab analyze`, `lab opportunities`, `lab propose` |
| Governance | per pack: versions, consumers in the fleet, rollback to a version kept; fleet state, distribution preview and apply; pack lint, approvals, rule changes | `pack history`, `pack rollback`, `fleet status`, `fleet apply --dry-run`, `fleet apply`, `pack lint`, `trust` |
| Performance Lab | groups by any grouping ranked by waiting, running, failures or memory; too few runs marked; daily trend; temporary resources, cleanup, reuse; agents, REIN and CI correlated; critical paths; experiments with insufficient evidence said | `lab perf`, `lab analyze`, `lab experiment`, `runs list` |
| Skill Evolution | proposals with their changes; evaluate and publish after confirmation; the review handed to a person at a terminal; SkillLens and SkillOpt-Sleep through `lab extend` | `lab proposals`, `lab evaluate`, `lab publish` |
| Settings | binary, remotes, manifest, cadence, theme; diagnostics (`doctor`, features offered); this session's operations; unanswered, reconciled and interrupted operations | local settings, `doctor --json` |

What FORJEN does not offer yet is shown as such, on a dashed card naming what is missing; see
[docs/contract-extensions.md](docs/contract-extensions.md).

Keys: ⌘K search screens, projects, runs, packs, skills, proposals and machines, ⌘1–⌘9 screens, ⌘R read again, ⌘B sidebar, ⇧⌘L theme, ⌘, settings, Esc
closes the detail (Ctrl on Linux).

See [docs/architecture.md](docs/architecture.md) and [docs/evidence.md](docs/evidence.md).

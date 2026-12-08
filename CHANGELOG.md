# Changelog

All notable changes are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com)
and versions follow [Semantic Versioning](https://semver.org). Before 1.0, minor versions may change
behaviour; the `schema` number of each document is the compatibility contract.

## [Unreleased]

## [0.2.0-rc.1] - 2026-12-07

Release candidate. It completes the quality gate, replaces the queue of 0.1.0 with an execution engine
and adds a durable history of everything that ran. What is proven, and where, is in
[`docs/validation.md`](docs/validation.md).

### Changed (breaking)

- **Approving commands is a person's act.** `forjen trust --yes` is refused in a session an agent
  drives (`CLAUDECODE`, `CODEX_THREAD_ID`) and anywhere without a terminal. A pipeline presents the
  fingerprint a person pinned after reading the commands: `forjen trust --fingerprint <id>` (`forjen
  trust --json` shows it). Every approval, withdrawal and refused attempt is journaled.
- **An exception says when it was added and lasts at most 120 days.** `added` is required in
  `[[exceptions]]`, `expires` may be at most 120 days later, and an exception dated in the future
  applies to nothing. `forjen doctor` names the ones that expired, the ones that are dated ahead and
  the ones that end within 14 days.
- **The engine replaces the queue.** The crate `forjen-admission` is gone; `forjen-engine` takes its
  place. `[admission]` in the machine's `config.toml` is now `[engine]` (profiles, reservations, limits,
  retention, adapters; see [`docs/engine.md`](docs/engine.md)). The queue file of 0.1.0 held no history
  and is not read: start 0.2 with no run of 0.1.0 in progress. `forjen run --light` is `--profile light`.
- An imported or observed run must name runs by identifier; `runs observe` refuses the states of
  FORJEN's own queue.

### Added

- **The gate as a GitHub Action** (`action.yml`): installs a release checked against its published
  SHA-256, compares with the newest ancestor whose run of the same workflow passed (a push over a red
  run does not become the baseline), presents the pinned fingerprint and runs `verify`. With a coverage
  report it keeps it as an artifact and compares with the one the base's own run kept.
- A verification judged as of a given day (`FORJEN_TODAY`) says so and certifies nothing.
- `forjen check --coverage FILE` counts as debt the functions that are complex and untested (`crap`).
- **Packs carry skills and rules**: `skills/<name>/SKILL.md` and `rules/<name>.md` of a local pack are
  written where each agent reads them, and managed like the rest of the harness (plan first, owned by
  hash, updated and removed with the pack, kept once edited, every working tree with
  `update --worktrees`).
- **`dead-pointer`**: a change may not leave an instruction file an agent reads pointing to a file
  that is not in the repository (a new pointer, or a target the change removed or renamed).
- **`session-load`**: what an agent carries into every session of a repository (the instruction files
  of the root and what they import, the rules not tied to paths, the name and description of each
  skill) is measured by `forjen check`, and with `[rules.session-load] max = BYTES` in the profile a
  change may not make it larger once it is over. What is read on demand is not counted.
- **The execution engine** (`forjen run`, and every command of `verify` and `mutate` through it). One
  supervisor per run, no daemon; the command is the leader of its own process group. Admission is one
  queue per machine shared by every repository and worktree, decided from what is measured: CPU,
  available memory, swap, memory pressure, disk, the limits of the container or the cgroup the engine
  runs in, what running runs reserved and have not used yet, registered resources and what another
  engine of the machine declares. The answer is start, wait or reject: time alone never turns a wait
  into a start, a measurement that is missing rejects, and a kernel kill for memory closes admission
  for a cooldown. Profiles (interactive, heavy, light, any the machine declares) with reservations per
  worker, dynamic width, priorities with aging, exclusive groups, queue and run time limits, a watch
  for runs that make no progress, controlled retries of failures of the machine only, identical runs
  that wait for the first instead of repeating it, runs inside runs that share the room of their
  parent, pause and resume, cancellation of the whole process tree, and recovery of runs whose
  supervisor died or whose machine restarted, by process identity (pid and start time, boot).
- **Resources a run creates** (`forjen resource register|tempdir|release|list`, `forjen engine
  reconcile`): a generic contract of ownership by token, budget, release and reconciliation, with
  adapters as plain scripts outside the engine (`adapters/docker-container.sh`,
  `adapters/postgres-database.sh`). Nothing whose ownership cannot be proven is ever removed; what
  nobody registered is named with its size and left.
- **A durable history** (`forjen runs list|show|explain|logs|export|import|observe|cancel|prune`): a
  SQLite ledger per machine with the life of every run, its events, what it used, the machine it found
  and left, what ran beside it, and its diagnosis with the evidence behind each statement (an exit
  code 137 alone is a kill of unknown cause, never an out-of-memory). Logs live on disk beside it:
  compressed segments, capped per run and in total, rotated, with secrets redacted before they are
  written. History moves between machines as JSON lines; runs another system made enter as observed.
- **For panels and other engines** (`forjen engine snapshot|operate|pause|resume|reservations`): the
  state of the machine as one versioned document, operator requests with an audit trail, and what this
  engine holds for another engine of the same machine to count (`[engine.peers]`), so two engines never
  admit over the same room. Contracts: `run`, `run-report`, `engine-snapshot`, `operation`,
  `reservations`, `external-run`, `backtest-report` (see [`docs/contracts.md`](docs/contracts.md)).
- `forjen backtest [--last N]`: what the gate would have said about each of the last commits, read from
  git without touching the tree, with the rules that would have blocked most.
- `forjen check`: how each measure is spread over the code, the longest groups of repeated logic, the
  files that import each other in a circle, the files agent instructions point to that do not exist,
  and `--head REV` to read any commit of the history.
- In GitHub Actions, findings are annotations of the change and the verdict is the summary of the job.
- Astro components: the frontmatter and the scripts are analyzed at their own lines; markup counts for
  the size of the file. A language definition can declare embedded code (`[[embedded]]`).
- Guides by topic an agent reads on demand (`forjen guide architecture|design|testing|security|
  observability|regressions`), with a budget on what an agent always reads.
- The harness: one update at a time per repository (a lock), `forjen update --worktrees` to bring every
  worktree of a repository up to date.
- `forjen mutate` follows a helper into the file it was moved to: through imports, package indexes and
  re-exports, inside the same component, and under its own name when it was imported under another.
- 237 conformance cases (125 more), end-to-end tests of the engine with real processes, and evidence
  scripts that run in CI: a kernel memory kill isolated in a container, and a database server, a suite
  and a build sharing the machine under one admission.

- `forjen mutate`: selective mutation testing of the critical functions declared under `[mutation]`
  in `forjen.toml`. Source-level mutants (byte-range edits generated from the language pack's
  `[mutation]` operators: comparisons, arithmetic, boolean operators, negated conditions, constants,
  removed calls) run against each target's test command in a disposable copy of the working tree, under
  the same approval, admission and time limits as `verify`. `--base` limits it to the functions a change
  edits, the ones that left their path, and the helpers they call. Report: `mutation-report`
  schema.
- Four counted rules, ratcheted per file like `suppression` (the count may not grow, through renames and
  splits): `unannotated` (Python functions with a parameter that declares no type), `unused-import`
  (Python and TypeScript), `unused-variable` (Python and TypeScript) and `redefinition` (a function or
  class declared twice in one scope; Python). Each can be switched off with `rules.<name>.enabled`, and an
  exception for one needs `max`. Their readings are the lenient ones of the gate they come from, and
  they live in the language definitions (`[counts.*]`, `[references]`), so a pack can declare them for
  another language; Rust declares none. One deliberate difference: an unused variable in a nested
  function is reported once, not once per enclosing function as the reference does (a known bug of it).
  Names in findings are cut at 80 characters, like every entity name of FORJEN.
- Coverage ingestion: `forjen verify --coverage FILE [--base-coverage FILE] [--only-coverage]` reads a
  coverage.py JSON or an LCOV report (told from the first character, paths made relative to the
  repository root) and judges `crap` (`cc² (1 − coverage)³ + cc`, limit 30 for Python and TypeScript in
  the packs) and `diff-coverage` (one finding for the whole change; minimum 0.8 over at least 10 lines,
  advisory until a profile declares it). The profile may name the reports under `[coverage]`. With the
  base's own report, a function whose coverage fell is judged too. Entities now carry `body_line`, where
  a function's executable lines begin. Deliberate differences from the reference: the CRAP limit is that
  of each file's own language (the reference used the first changed file's for all); exceptions apply to
  `crap` (the reference never applied them); a report that cannot be read or is not coverage data makes
  the verdict unable to judge, exit 126 (the reference exited with its internal-error code, 2); a report
  that names no file of the repository is reported under "Not seen" instead of passing quietly; a report
  path is matched by directory components, so a sibling directory sharing a prefix with the repository is
  not mistaken for it.
- An analysis cache: what the analyzer finds in a file is kept under
  `${FORJEN_CACHE_DIR:-${XDG_CACHE_HOME:-~/.cache}/forjen}/analysis/v1/`, keyed by the language
  definition and the version of FORJEN, the facts of the path that change the result (the grammar an
  extension selects, whether the file is an `__init__.py`), the analyzer's limits and the bytes. Entries
  are written atomically, any problem with the cache is a miss, and a file that failed to analyze is not
  kept. It is bounded (512 MiB; oldest first by modification time, at most once per process). `--fresh`
  on `verify` and `check` bypasses reading it, `FORJEN_CACHE=off` disables it. Without a cache a
  verification of an unchanged repository is no faster; with a warm one it skips parsing.
- 75 conformance cases for the counted rules and 44 for coverage; a case may state the `value` a finding
  reports, and coverage cases carry their reports.

### Fixed

- A run waiting for a lock of another engine, or for an identical run, wrote an event and a line on the
  terminal at every look (five a second). It writes one per reason; and a run waiting for room says
  why on the terminal whatever the reason, once per reason.
- A time read back from the ledger could differ from the one written in its last digit.
- TypeScript: a non-null assertion before a comparison (`a && b()! >= 0`), which the grammar reads as
  `(a && b())! >= 0`, no longer opens a condition of its own in the cognitive complexity.
- Python: a comment between strings written one after another is a comment, not a line of code, and
  is read like any other comment (a suppression there counts).
- The engine, from an independent review before this candidate: a run identifier in an imported file
  could name a directory that the next retention sweep removed; a report of a waiting run from another
  system stood ahead of every real run for ever; every run inside a run was given all the workers of
  its parent; an adapter that could not look was read as "the resource is gone"; a run's memory measured
  after the machine could be counted as free twice; and an adapter removed by name what it had probed
  a moment before. Each has a test.
- TypeScript: a callback assigned to a property inside a function (`request.onsuccess = () => …`) is
  part of that function; `describe.each(cases)(…)` groups like `describe(…)`; `else for` nests a level
  deeper; a typed `this` is not an argument; a comment between a decorator and its class does not
  separate them. On three real TypeScript repositories this removed 25 metric differences and 100 of
  the 135 functions the reference did not report.

## [0.1.0] - 2026-12-07

First internal version.

### Added

- Static analysis over tree-sitter with languages as data: Python, TypeScript/JavaScript, Rust.
- The ratchet: `new`, `now-exceeds`, `grew`; lineage through renames, moves and splits; duplication;
  suppressions; import cycles and declared boundaries; scope-escape detection; dated exceptions.
- Policy governed by the base commit, with classified deltas and audited loosening.
- Protected settings and ratcheting of external linter reports (SARIF, ESLint JSON, Cargo JSON).
- Discovery of a project's commands for Python, Node, Rust and Go projects, including monorepos.
- `forjen verify`: evidence keyed by content, effectiveness by signature or canary, three-way verdict,
  certification of exact trees.
- Consent per machine before any repository command runs.
- The harness for Claude Code and Codex: plan, ownership by hash, atomic writes, journal, rollback,
  update, uninstall; versioned and local modes; worktrees.
- Resource admission for heavy commands: per-machine queue in SQLite, memory floor, recovery from dead
  owners, duplicate-run detection.
- Guides (start, improve, maintain), remedies per rule, local packs.
- Versioned JSON Schemas for every document.
- 112 conformance cases, end-to-end and adversarial test suites.
- `forjen measure`, and metrics calibrated function by function against a reference implementation
  over about 103,000 functions of real code.
- `forjen verify --head REV --profile FILE`: judging a past commit without checking it out.
- Local packs wired into discovery, remedies, guides, the lock and the doctor.
- Protected settings judge every captured value, ignore comments, understand pipeline and hook steps,
  read numbers with digit separators and have an `absent` direction; settings that loosen a tool may
  not appear in any configuration file.
- Import cycles and boundaries see every run-time import: one inside a function, a lazy `import()`, a
  `require()`. Only imports that exist for the type checker alone close no cycle.
- Python and TypeScript suppressions cover every way of switching an analyzer off: one mypy error
  code, a pyright report, branch coverage, an inline eslint configuration comment, in any letter case.

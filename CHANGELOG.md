# Changelog

All notable changes are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com)
and versions follow [Semantic Versioning](https://semver.org). Before 1.0, minor versions may change
behaviour; the `schema` number of each document is the compatibility contract.

## [Unreleased]

### Added

- `forjen mutate`: selective mutation testing of the critical functions declared under `[mutation]`
  in `forjen.toml`. Source-level mutants (byte-range edits generated from the language pack's
  `[mutation]` operators: comparisons, arithmetic, boolean operators, negated conditions, constants,
  removed calls) run against each target's test command in a disposable copy of the working tree, under
  the same approval, admission and time limits as `verify`. `--base` limits it to the functions a change
  edits, the ones that left their path, and same-file helpers they call. Report: `mutation-report`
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

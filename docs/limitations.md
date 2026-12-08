# Limitations and known gaps (0.2.0-rc.1)

Stated plainly, so that nobody has to discover them.

## Not proven in the field

- FORJEN has been run on its own repository and, in shadow, on a small number of real repositories. It
  has **no track record across teams**. Limits, messages and defaults will move with use.
- The Rust limits are initial values. The Python and TypeScript limits come from one codebase's
  experience; their numbers were compared function by function with a reference implementation
  ([decision 0002](decisions/0002-metrics-calibrated-against-a-reference.md)).
- Performance figures in the release notes are from one machine class.

## Platforms

- macOS and Linux. **Windows is not supported, and FORJEN does not build there**: the execution engine
  is made of POSIX process groups, sessions and signals.
- What each platform can and cannot measure is a table in [engine.md](engine.md#platforms). The short
  version: on macOS the CPU in use is taken from the load average, and there is no evidence of kills
  for memory.
- The disposable copy uses `cp -c` (APFS clones) on macOS and `cp --reflink=auto` on Linux. On a file
  system without copy-on-write, proving a command's effectiveness copies the working tree in full, once
  per change of the command, its tool or a lockfile.

## Analysis

- Structural analysis exists for Python, TypeScript/JavaScript and Rust. Other languages get command
  discovery, effectiveness and linter-finding ratchets only.
- Import resolution is syntactic: an `import()` or `require()` of a literal path is followed; computed
  paths, runtime path manipulation and bundler aliases beyond `[boundaries.aliases]` are not. Cycle detection is off for Rust (modules routinely reference
  each other inside a crate).
- Duplication compares normalized statement windows. It finds copied logic, not similar ideas.
- Files over 2 MiB, generated files and files that fail to parse within the limits are left out and
  listed under "Not seen".
- Coverage is read from a report you pass in (coverage.py JSON or LCOV); FORJEN never runs a test suite
  to get one. It judges only the lines a report lists: a file the report omits is not scored, and the
  base's report must come from the base's own run (FORJEN does not fetch it). A Python function whose
  first body statement is a decorated nested definition has its body start at the decorator. Branch
  coverage is not read. Change-risk scoring needs a report of the head at least; without one `crap` and
  `diff-coverage` are silent.
- No secret scanning of its own. Ratchet the findings of a scanner through `[[findings]]`.
- Unused names are read by text, not by scope (see [the counted rules](profile.md#counted-rules)): a
  Python import mentioned in any string counts as used, and a TypeScript name counts as used if any
  identifier of the file repeats it. A project that wants the strict reading ratchets its linter's
  findings through `[[findings]]`.
- `session-load` counts what the agents FORJEN knows load when a session starts (Claude Code, Codex,
  Gemini, Cursor, Copilot), read from the repository: instructions a person keeps outside it (a home
  directory, an organization's settings) are carried too and are not seen, and so is what an import
  brings from outside the repository. A rule counts as tied to some paths only under the key its own
  tool reads, and anything doubtful is counted as carried.
- `dead-pointer` knows a pointer by the file that holds it: renaming an instruction file that already
  pointed to nothing reports those pointers as new.
- In an Astro component the frontmatter and the scripts are analyzed; expressions inside the markup are
  not (the markup counts for the size of the file and for the names it uses). A script tag that shares
  its line with other markup is read as markup.
- Mutation testing exists only for declared critical functions (`forjen mutate`).
- A verification reads every measured file of the head, and every file the change differs in on the base;
  unchanged analyses come from the analysis cache ([commands.md](commands.md#the-analysis-cache)), so only
  the first run, or a run after FORJEN itself changed, parses everything. The cache is per user and per
  machine, is not shared between machines and is estimated, not measured, between scans: its size can
  briefly exceed the cap. On a repository of 5,000 Python files a cold run is about two seconds.

## Verification

- A canary proves that a command notices *one* planted failure. It does not prove coverage.
- Canary templates ship for pytest, ruff, mypy, cargo test, clippy, rustfmt and the common JavaScript
  tools. For any other command you declare the canary or the signature yourself.
- The disposable copy has no `.git`. A command that needs git history cannot be proven with a canary;
  give it a signature.
- `base = "run"` for linter findings measures the base in a copy of the working tree set back to the
  base's files; if dependencies changed between both, it falls back to judging by changed lines and says
  so.
- Evidence is local to a clone. There is no shared or remote evidence store.

## Mutation testing

- It costs one process per mutant (the project's test command, started again each time), so it is much
  slower than mutating in memory inside one test session. A function with 30 mutants and a 20 s test
  command takes about ten minutes; declare the narrowest test command that exercises the function.
- **Helpers are followed by name, not by type.** With `--base`, a changed function that a declared one
  calls is mutated too, within three calls: in its own file (a bare name, `self.f()`, `Class.f()` and
  the equivalents of each language) and in the other files of the repository its file imports (a bare
  `f()` defined there, `Class.f()` of a class defined there, `module.f()` of a file named `module`),
  through up to three files that only hand the name on (a package index, a re-export). With components
  declared, a file of another component is shared code and is not followed. A name imported under
  another name (`import x as y`, `import { f as g }`, `import * as m from './file'`) is followed under
  its own. What is not followed: a method called on an instance, a callback, anything a framework
  calls. A critical function that delegates that way must
  have the helper declared. Two imported files that define the same name are both followed.
- A changed function is found by the lines the change edits; a rename of the function counts as the
  function leaving its path.
- Mutants are text edits checked only for syntax (the file must parse as before). Equivalent mutants
  (that change nothing observable) survive and lower the score; so does everything the tests do not run.
- In compiled languages a mutant that does not compile (a changed literal that no longer fits its type)
  makes the test command fail and counts as killed: Rust scores are optimistic.
- Strings (including interpolations), annotations, decorators, parameter lists and default values are
  not mutated. Neither are the arguments of Rust macros.
- The test command runs in a copy without `.git`, with the same limits as the canary copy. Modification
  times of the mutated file are set into the future so that build caches see each mutant as new.
- Not classified as a policy change: removing a `[mutation]` target or lowering `min_score` is not
  reported as a loosening of the profile.

## Harness

- Agents: Claude Code and Codex. Their file formats were checked against the vendors' documentation in
  December 2026 and will drift; `forjen update` is how fixes arrive.
- In local mode the agent files are per working tree: each new worktree needs `forjen init --yes`.
- Hooks are help, not enforcement. See [threat-model.md](threat-model.md).

## Execution engine

The engine's own list is in [engine.md](engine.md#what-it-does-not-do). In short:

- It supervises; it does not sandbox. A command runs with the user's permissions.
- One queue per home. `FORJEN_HOME` pointed elsewhere is another queue whose reservations the first
  does not see (the machine's memory is still measured for real in both).
- A kill for memory is confirmed only with a readable kernel log that names a process of the run.
  Anything else is `killed-unknown`, with the counters that were read.
- The command line of a run is not stored, so the history cannot start a run again.
- Fairness between repositories is the order of asking and the priority given; there are no quotas.
- It has run on one workstation class and on hosted CI runners. Long soak under many agents has not
  happened yet.

## Distribution

- Pre-release: no package-manager formulas, no signed binaries. Release assets carry SHA-256 checksums.

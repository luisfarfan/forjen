# Commands

Every command accepts `-C DIR`. Exit codes are the contract:

| Code | Meaning |
| --- | --- |
| `0` | pass / done |
| `1` | the change made something worse, or a required check failed |
| `126` | FORJEN could not judge or could not act. Never a pass |

`forjen run` returns the exit code of the command it ran.

## `forjen check [--fresh] [--json]`

Reads the repository and reports: stacks, the commands it found (none is run), the kinds of
verification that are missing, code size per language, debt (what is over its limits today), hotspots
(over the limits *and* changing often), duplication, the state of the harness and what it could not
see. Works outside git. Always exits `0` unless it cannot read the directory. `--fresh` analyzes every
file again instead of reusing the analysis cache.

## `forjen init [--mode versioned|local] [--agents a,b] [--dry-run] [--yes]`

Writes a profile (if there is none) and the files each agent reads. Shows the plan first. Without a
terminal it needs `--yes`. Existing files are extended (a marked block, a hook entry), never replaced;
a file FORJEN does not own is kept and reported. See [harness.md](harness.md).

## `forjen verify [--base REV] [--head REV] [--only CHECK]… [--static] [--fresh] [--profile FILE] [--coverage FILE [--base-coverage FILE] [--only-coverage]] [--json]`

The verdict on the current change: uncommitted work if there is any, else `HEAD`, against the
merge-base with the integration branch.

- `--static`: quality and policy only. Runs none of the project's commands. Fast enough for a hook.
- `--only CHECK`: a partial run. Certifies nothing.
- `--fresh`: ignore remembered passes and certifications, and analyze every file again instead of reusing
  the analysis cache (what is found is still kept).
- `--head REV` (with `--static`): judge a commit from history instead of what is checked out. Nothing is
  checked out and nothing is written. This is how a past change is replayed, for instance to compare
  FORJEN with another gate before adopting it.
- `--profile FILE`: the profile to use where the repository has none of its own, instead of the one
  local mode keeps. A repository's own `forjen.toml` always wins.
- `--base REV`: compare with this commit.
- `--coverage FILE`: also judge `crap` and `diff-coverage` with this coverage report (coverage.py JSON,
  or LCOV; the format is told from the first character). Without a report coverage is not judged.
  Paths in the report are read relative to the repository root. A report that cannot be read or is not
  coverage data makes the verdict *unable to judge* (exit `126`), never a pass. A report that names no
  file FORJEN measures is reported under "Not seen". A run that was given a report is never answered from
  an earlier certification.
- `--base-coverage FILE`: the report the base's own run produced. With it, a function whose coverage fell
  from what the base measured is judged too, even if the change did not touch it.
- `--only-coverage`: judge only `crap` and `diff-coverage`, and run nothing of the project.
- The profile can name the reports once, under `[coverage]`; the flags take precedence
  ([profile.md](profile.md#coverage)).

A full pass on a clean commit is recorded as a certification of that commit's tree.

## `forjen mutate [--base REV] [--json]`

Selective mutation testing of the critical functions the profile declares under `[mutation]` (see
[profile.md](profile.md#mutation-testing)). For each function FORJEN breaks the code one small way at a
time, in a disposable copy of the working tree, and runs the target's `test` command: if it still
passes, the tests did not notice the break (the mutant *survived*).

- Without `--base`, every declared function is mutated. With `--base REV`, only the declared functions
  whose lines the change edits (uncommitted work included), plus the functions **of the same file** that
  a declared one calls directly or through up to three calls (`f()`, `self.f()`, `Class.f()`) and that
  the change edits. A declared function that `REV` had at its path and the head no longer has is a
  finding (`critical function … left …`): the declaration must move with the code.
- The commands are the repository's own, so `forjen mutate` refuses (exit `126`, nothing runs) until
  they are approved, like `verify`. The `test` of each target is part of what `forjen trust` shows and
  fingerprints.
- Every distinct `test` runs once without a mutant first (the baseline). If it fails, nothing can be
  judged: exit `126`. A mutant gets `10 × baseline + 5 s`; one that hangs or times out counts as killed.
  A mutant that makes the file stop parsing is skipped and not counted (`skipped` in the report).
- Each function is judged alone: its score (killed over mutants, three decimals) must not be below
  `min_score`. A declared function that has no mutant, or that the file does not have, fails too.
- Output: one line per survivor, `path:line: [mutation] <function>: the tests still pass with
  <description> (<operator>)`, a line per failed function, and a summary on stderr. `--json` prints the
  `mutation-report` document (`forjen schema mutation-report`). Exit `0` pass, `1` fail, `126` could not
  judge.

It costs one process per mutant, so it is a command for CI or for a change to critical code, not for
every save; it is not part of `verify`. Run it next to it:

```sh
forjen verify
forjen mutate --base origin/main
```

Operators (how the code is broken) are data in the `[mutation]` section of each language definition of
the core pack (`forjen schema language`). Mutants come in this order: the nodes of the function body in
document order, and on each node the operators in the order the definition lists them.

## `forjen certified [REV] [--json]`

Exit `0` if the tree of `REV` (default `HEAD`) has a certification on record, `1` if not. The same tree
reached through a rebase or a merge is the same certification.

## `forjen trust [--yes] [--fingerprint ID] [--revoke] [--json]`

Lists the commands the profile would run, with the fingerprint that identifies exactly those commands,
and records your approval for this repository on this machine. The approval ends when any command,
working directory or canary changes.

The approval is a person's, and who may give it depends on who asks:

| Who runs it | `forjen trust` | `--yes` | `--fingerprint ID` |
| --- | --- | --- | --- |
| A person at a terminal | asks, and takes the answer | approves | approves if `ID` is the fingerprint shown |
| A script or a pipeline (no terminal) | refused | refused | approves if `ID` is the fingerprint shown |
| An agent (Claude Code, Codex) | refused | refused | refused |

- In a pipeline, a person reads the commands once and writes the fingerprint into the pipeline's
  definition. When a command changes, the fingerprint no longer matches and the job stops until a person
  reads the new commands and updates it, in a change that goes through review like any other.
- An agent is recognised by the marker it sets in its environment. A person who works through an agent
  approves in a terminal of their own.
- `--json` alone approves nothing: it prints the state (`approval` schema: fingerprint, whether it is
  approved, how and when, the commands) and exits 0 when approved, 1 when not.
- Every approval, withdrawal and refused attempt is appended to `approvals.jsonl` in FORJEN's home, with
  who asked and how. See the [threat model](threat-model.md) for what this does and does not prevent.

## `forjen measure FILE… [--json]`

The numbers behind a finding: every function and class FORJEN sees in the files, with its code lines,
complexities, nesting and parameters. Nothing is judged. Useful to see why a limit was crossed and to
compare FORJEN with another tool.

## `forjen explain [RULE]` · `forjen guide start|improve|maintain`

The remedy for a rule; the guide for a kind of work. Both come from the packs.

## `forjen update [--dry-run] [--yes]` · `forjen rollback` · `forjen uninstall [--purge] [--dry-run] [--yes]`

`update` brings managed files to the content of the installed version, keeping edited ones.
`rollback` undoes the last change FORJEN made to this working tree; a file changed since is left alone.
`uninstall` removes what the lock lists and nothing else; `forjen.toml` is yours and stays. `--purge`
also removes the local-mode profile and the evidence kept for the repository.

## `forjen run [--light] [--label NAME] -- COMMAND…`

Runs a command with its output on your terminal, after waiting for a slot if it is heavy (the default).
Waiting longer than the configured limit ends with `126` and the command not run.

## `forjen doctor`

Checks git, history depth, the integration branch, the profile, consent, the programs the checks need,
the harness version, and the machine: cores, memory, slots, what is running or waiting. Exit `1` if
something needs attention.

## `forjen pack list|show NAME|save NAME|add DIR`

See [harness.md](harness.md#packs).

## `forjen schema [NAME]`

Prints a JSON Schema: `profile`, `lock`, `verify-report`, `check-report`, `mutation-report`,
`certification`, `language`, `stack`, `pack`.

## Machine configuration

`$FORJEN_HOME/config.toml` (default `~/.local/state/forjen/config.toml`), optional:

```toml
[admission]
enabled = true
heavy_slots = 2        # default: min(cores / 4, memory / 8 GiB), at least 1
min_free_mb = 2048     # a heavy command starts only with this much memory available
max_wait_secs = 1800
```

`FORJEN_TODAY=YYYY-MM-DD` fixes the date used for expiries, for reproducible runs.

## The analysis cache

`verify` and `check` keep what the analyzer found in each file under
`${FORJEN_CACHE_DIR:-${XDG_CACHE_HOME:-~/.cache}/forjen}/analysis/v1/`, so that the next run does not
parse the same bytes again. An entry is keyed by the language definition (with the version of FORJEN),
what in the path changes the result (the grammar an extension selects, `__init__.py`), the limits the
analyzer ran with and the file's bytes, so a hit is exactly what analyzing would give: nothing is trusted
by file name or date. Entries are written atomically; any trouble with the cache (a corrupt entry, a
read-only or full disk, no home directory) is a miss, never an error. A file that could not be analyzed
is not kept.

- `--fresh` ignores what is kept (and writes what it finds).
- `FORJEN_CACHE=off` neither reads nor writes it.
- The directory is bounded: 512 MiB by default (`FORJEN_CACHE_MAX_MIB` changes it). Past the cap the
  oldest entries, by modification time (a hit refreshes it), are removed, at most once per process and
  only after a run that added entries; a size estimate kept next to them says when the directory needs
  to be scanned at all. Deleting the directory is always safe.

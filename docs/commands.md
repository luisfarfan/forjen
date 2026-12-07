# Commands

Every command accepts `-C DIR`. Exit codes are the contract:

| Code | Meaning |
| --- | --- |
| `0` | pass / done |
| `1` | the change made something worse, or a required check failed |
| `126` | FORJEN could not judge or could not act. Never a pass |

`forjen run` returns the exit code of the command it ran.

## `forjen check [--json]`

Reads the repository and reports: stacks, the commands it found (none is run), the kinds of
verification that are missing, code size per language, debt (what is over its limits today), hotspots
(over the limits *and* changing often), duplication, the state of the harness and what it could not
see. Works outside git. Always exits `0` unless it cannot read the directory.

## `forjen init [--mode versioned|local] [--agents a,b] [--dry-run] [--yes]`

Writes a profile (if there is none) and the files each agent reads. Shows the plan first. Without a
terminal it needs `--yes`. Existing files are extended (a marked block, a hook entry), never replaced;
a file FORJEN does not own is kept and reported. See [harness.md](harness.md).

## `forjen verify [--base REV] [--head REV] [--only CHECK]… [--static] [--fresh] [--profile FILE] [--json]`

The verdict on the current change: uncommitted work if there is any, else `HEAD`, against the
merge-base with the integration branch.

- `--static`: quality and policy only. Runs none of the project's commands. Fast enough for a hook.
- `--only CHECK`: a partial run. Certifies nothing.
- `--fresh`: ignore remembered passes and certifications.
- `--head REV` (with `--static`): judge a commit from history instead of what is checked out. Nothing is
  checked out and nothing is written. This is how a past change is replayed, for instance to compare
  FORJEN with another gate before adopting it.
- `--profile FILE`: the profile to use where the repository has none of its own, instead of the one
  local mode keeps. A repository's own `forjen.toml` always wins.
- `--base REV`: compare with this commit.

A full pass on a clean commit is recorded as a certification of that commit's tree.

## `forjen certified [REV] [--json]`

Exit `0` if the tree of `REV` (default `HEAD`) has a certification on record, `1` if not. The same tree
reached through a rebase or a merge is the same certification.

## `forjen trust [--yes] [--revoke]`

Lists the commands the profile would run and records your approval for this repository on this
machine. The approval ends when any command, working directory or canary changes.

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

Prints a JSON Schema: `profile`, `lock`, `verify-report`, `check-report`, `certification`, `language`,
`stack`, `pack`.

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

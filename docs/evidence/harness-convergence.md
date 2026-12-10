# Harness convergence evidence

Can an organization keep its harness up to date with `forjen harness update` alone, with no update script
of its own? This was measured on synthetic organizations, and the read path on one adopter's real fleet.
Synthetic fixtures name no real company, path or content.

## Reproduce

```sh
cargo build --release -p forjen-cli
sh scripts/evidence/harness/convergence.sh "$PWD/target/release/forjen" "$(mktemp -d)/run" 20
```

The output directory must be new or empty: the script deletes nothing, and refuses one that holds files.

The script sets up two organizations, `acme` and `globex`, on one machine, each with 20 repositories.
Every repository's fleet entry has `adopt = "local"` and tags that differ between repositories. The pack
has one skill and two rules, one of them only for `python`. On macOS every command runs under
`sandbox-exec` with the network denied and every write outside the output directory denied, so the
isolation is enforced: a write elsewhere would fail the command and be reported.

For each scenario the script reports:

- the exit code and the wall time;
- the files written and the files removed under the workspaces and `FORJEN_HOME`, not counting git
  objects and lock files;
- the lock files touched;
- the `git` and `forjen` processes started.

## Measured

One run on an Apple-silicon Mac, release build of 0.10.0, 20 repositories per organization, with other
work on the machine:

| scenario | exit | s | files written | files removed | locks | processes |
|---|---|---|---|---|---|---|
| first adoption of the whole fleet | 0 | 2.44 | 394 | 0 | 42 | 267 |
| rerun with nothing to do (`Nothing to do.`) | 0 | 1.38 | 0 | 0 | 0 | 183 |
| `--dry-run` with nothing to do | 0 | 1.40 | 0 | 0 | 0 | 183 |
| `harness plan` | 0 | 1.26 | 0 | 0 | 0 | 163 |
| `harness validate` | 0 | 0.85 | 0 | 0 | 0 | 103 |
| one skill changed (new pack version) | 0 | 3.31 | 109 | 0 | 20 | 407 |
| rerun after it | 0 | 1.56 | 0 | 0 | 0 | 183 |
| one repository's tags changed in `fleet.toml` | 0 | 2.63 | 7 | 0 | 1 | 292 |
| new worktree: `forjen update` inside it | 0 | 0.13 | 14 | 0 | 1 | 10 |
| new worktree: rerun | 0 | 0.11 | 0 | 0 | 0 | 8 |
| one repository lags (a file FORJEN wrote is gone) | 0 | 2.63 | 2 | 0 | 1 | 302 |
| old checkout of the pack source (0.1.0 under 0.1.1) | 1 | 1.64 | 0 | 0 | 0 | 191 |
| second organization, first adoption | 0 | 2.55 | 394 | 0 | 42 | 267 |
| second organization, rerun | 0 | 1.61 | 0 | 0 | 0 | 183 |
| first organization, rerun after the second | 0 | 1.71 | 0 | 0 | 0 | 191 |

No write or connection was refused by the sandbox in the run. A write outside the output directory and a
connection were each checked to fail under the same sandbox profile (`Operation not permitted`, `Could
not resolve host`).

The isolation checks also passed:

- Each organization's packs are under `orgs/<org>/`, and nothing is in the global namespace.
- No profile of one organization names the other.
- `git status` is clean in all 40 repositories.

The old checkout is refused with `is 0.1.0, the installed acme is 0.1.1: not installed; to go back use
forjen pack rollback acme`. Nothing is downgraded.

## On an adopter's real fleet

This fleet has 20 repositories, about 2,100 source files of skills, rules and commands, and about 70
worktrees. Both sides below were measured read-only on 2026-12-10, on the same machine:

| path | s | processes | remote hosts reached |
|---|---|---|---|
| the adopter's own update script, check mode | 88.9 | 3,060 (2,847 git, 206 python, 4 sh, 2 ssh, 1 orb) | 2 |
| its pack and fleet step alone, check mode | 11.0 | 431 | 0 |
| `forjen harness plan` | 6.6 | 162 | 0 (network denied) |
| `forjen harness update --worktrees --dry-run` | 13.8 | 326 | 0 (network denied) |

Only `git`, `python3`, `sh`, `ssh`, `orb` and `forjen` were counted, through shims on `PATH`.
The adopter's script does more than distribute the harness: it installs tools, writes hooks and MCP
settings, and maintains CI hosts. Those parts are not part of an ordinary update, and FORJEN does not take
them over (see `PRODUCT_CONSTITUTION.md`, "What FORJEN is not").

## Defects found and fixed on the way

- An adopted repository disagreed with its own fleet entry on every run after the adoption. `init` adds
  `core` to the profile, and the entry did not list it.
- A tag change in `fleet.toml` left a locally adopted repository to a person forever.
- Two rounds of independent review of the fix found four more defects, all reproduced and fixed:
  - a dry run that passed where the run would fail;
  - a person's edit of the profile being overwritten;
  - the pack check skipped while another pack was being installed;
  - a worktree left ahead of a restored profile.
- Hardening before release, each reproduced by a test that failed first:
  - an older checkout of the harness (a stale working tree of it) took a restated profile back; the record
    now names the harness commit, and git's history decides;
  - a run that waited for the packs' turn put an older pack over the newer one another run had installed,
    and a pack source changed after the plan was installed unseen; the planned files are now judged again
    under the turn and installed exactly;
  - a run stopped between writing the profile and its record left it to a person; the record now names
    both texts while a restate is under way;
  - a profile a person edited while the update waited was recorded as FORJEN's;
  - `consumers = ["*"]` was accepted and distributed nothing; it is refused, naming `_all`;
  - this script deleted its output directory, whatever it was given.
- A third independent review found the older-checkout guard bypassed by a copy without git history, by a
  checkout moved during the run, and by a claim racing a newer run; all three reproduced and fixed.

Each defect has a test in `crates/forjen-cli/tests/harness_update.rs`.

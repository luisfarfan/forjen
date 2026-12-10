# Harness convergence evidence

Can an organization keep its harness up to date with `forjen harness update` alone, with no update script
of its own? This was measured on synthetic organizations, and the read path on one adopter's real fleet.
Synthetic fixtures name no real company, path or content.

## Reproduce

```sh
cargo build --release -p forjen-cli
sh scripts/evidence/harness/convergence.sh "$PWD/target/release/forjen" target/harness-convergence 20
```

The script sets up two organizations, `acme` and `globex`, on one machine, each with 20 repositories.
Every repository's fleet entry has `adopt = "local"` and tags that differ between repositories. The pack
has one skill and two rules, one of them only for `python`. On macOS every command runs under
`sandbox-exec` with the network denied.

For each scenario the script reports:

- the exit code and the wall time;
- the files written under the workspaces and `FORJEN_HOME`, not counting git objects and lock files;
- the lock files touched;
- the `git` and `forjen` processes started.

## Measured

One run on an Apple-silicon Mac, release build, 20 repositories per organization, with other work on
the machine:

| scenario | exit | s | files written | locks | processes |
|---|---|---|---|---|---|
| first adoption of the whole fleet | 0 | 2.43 | 394 | 42 | 265 |
| rerun with nothing to do (`Nothing to do.`) | 0 | 1.30 | 0 | 0 | 183 |
| `--dry-run` with nothing to do | 0 | 1.24 | 0 | 0 | 183 |
| `harness plan` | 0 | 1.13 | 0 | 0 | 163 |
| `harness validate` | 0 | 0.69 | 0 | 0 | 103 |
| one skill changed (new pack version) | 0 | 3.00 | 109 | 20 | 405 |
| rerun after it | 0 | 1.36 | 0 | 0 | 183 |
| one repository's tags changed in `fleet.toml` | 0 | 2.39 | 7 | 1 | 290 |
| new worktree: `forjen update` inside it | 0 | 0.12 | 14 | 1 | 10 |
| new worktree: rerun | 0 | 0.09 | 0 | 0 | 8 |
| one repository lags (a file FORJEN wrote is gone) | 0 | 2.93 | 2 | 1 | 300 |
| old checkout of the pack source (0.1.0 under 0.1.1) | 1 | 1.80 | 0 | 0 | 191 |
| second organization, first adoption | 0 | 2.54 | 394 | 42 | 265 |
| second organization, rerun | 0 | 1.43 | 0 | 0 | 183 |
| first organization, rerun after the second | 0 | 1.42 | 0 | 0 | 191 |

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

Each defect has a test in `crates/forjen-cli/tests/harness_update.rs`.

# Evidence

FORJEN separates four things that are usually collapsed into "the tests pass".

| State | Meaning | How it is reached |
| --- | --- | --- |
| `detected` / `proposed` | A command was found by reading the repository | `forjen check`, `forjen init` |
| `runnable` | The command starts on this machine | it ran |
| `effective` | The command checks something | a canary was caught, or a signature shows work |
| `passed` | It ran to exit 0 on this content, and it is effective | `forjen verify` |
| `failed` | It ran and did not pass | exit code ≠ 0, or the time limit |
| `insufficient` | It exited 0 and nothing shows that it checks anything | no signature, canary or acceptance |
| `unable` | It could not run | missing tool, not approved, no room within the wait |
| `absent` | The project has no command of that kind | reported; that part is not verified |
| `skipped` | Not part of this run | `--static`, `--only` |

## The key of a pass

A pass is stored under the hash of:

- the command, its working directory, time limit, signature, canary and acceptance;
- the operating system and architecture;
- the hashes of the values of the variables listed in `env` (never the values);
- the content ids of the lockfiles and toolchain files discovery found;
- the version the tool reports, asked the way the project launches it;
- the content id of **every file the check may depend on**: all files when `paths` is empty; otherwise
  the files matching `paths`, plus every file at the repository root (except Markdown) and the lockfiles.

Same key, same proof: the pass is reused and reported as such. Anything else runs again. Failures are
never cached. A check with `deterministic = false` always runs.

The rule when in doubt is to cover more: a check without `paths` depends on everything.

## Effectiveness

A canary is planted in a **disposable copy** of the working tree (copy-on-write where the file system
has it, without `.git`), the same command runs there, and it must fail mentioning the canary. The result
is remembered until the command, its tool, or a lockfile changes. The repository itself is never
modified.

A command that passes with a failure planted is reported as `insufficient` with the reason. So is a run
that fails in the copy for an unrelated reason: FORJEN does not guess.

## Certification

When the verdict is `pass`, the run was full, and the head is a clean commit, FORJEN records:

```json
{ "schema": 1, "tree": "<tree id>", "commit": "<commit>", "base": "<base>", "checks": […],
  "forjen": "0.1.0", "certified_at": "…" }
```

keyed by the **tree id**. `forjen certified REV` answers from it, and `forjen verify` on the same tree
and base returns it without running anything. A partial run, a dirty tree, an `unable` or a quarantined
failure never produce one silently: a quarantined check is listed with its status inside the record.

## Where it is kept

Under `<git common dir>/forjen/`: shared by every worktree of a clone, outside every working tree, never
committed. It is a cache of proofs, not a source of truth: deleting it costs time, not correctness.
CI should not trust evidence produced elsewhere; it should run `forjen verify` itself.

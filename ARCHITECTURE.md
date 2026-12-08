# Architecture

One workspace, one binary, no server.

```
            ┌──────────────────────────────────────────────────────────────┐
            │ forjen-cli   (binary `forjen`)                               │
            │   commands · verification · evidence store · consent         │
            │   harness materializer · packs · fleet · lab store · render  │
            └───────┬───────────────────────┬──────────────────────┬───────┘
                    │                       │                      │
        ┌───────────▼──────────┐ ┌──────────▼───────────┐ ┌────────▼─────────┐
        │ forjen-static        │ │ forjen-engine        │ │ packs (data)     │
        │  analyzer · ratchet  │ │  admission · queue   │ │  languages,      │
        │  diff · graph        │ │  supervision · runs  │ │  stacks, guides, │
        │  discovery · policy  │ │  ledger · logs       │ │  remediation     │
        └───────────┬──────────┘ └──────────┬───────────┘ └────────┬─────────┘
                    │                       │                      │
                    └───────────┬───────────┘      embedded in forjen-static
                    ┌───────────▼──────────┐
                    │ forjen-contract      │
                    │  types, schemas,     │
                    │  exit codes          │
                    └──────────────────────┘
```

`forjen-lab` stands beside `forjen-static`: pure functions over what the CLI read (transcripts, runs,
packs, suites), on top of `forjen-contract`. It neither reads files nor starts processes; the CLI keeps
its store and runs its extensions through the engine.

## The crates and what each may do

| Crate | Purpose | May | May not |
| --- | --- | --- | --- |
| `forjen-contract` | Every document FORJEN reads or writes (profile, lock, reports, evidence, packs) and the execution contract | define types, validate a profile | touch the file system, a process or the network |
| `forjen-static` | Everything that can be decided by reading: analysis, the ratchet, discovery, policy deltas | read files under a root, call `git` read-only | execute repository code, write files, use the network |
| `forjen-engine` | Running commands on a shared machine: admission, the queue, supervision, the history of runs, their logs and the resources they leave ([docs/engine.md](docs/engine.md)) | keep a ledger and logs per machine, measure the machine, start and stop the processes of its own runs, call the adapters the machine's owner configured | know what a project is, read a profile, stop or remove anything it cannot prove a run of its own created |
| `forjen-lab` | What agents did and what to change in their skills: collectors of transcripts, findings, opportunities, the evaluation of candidates, the formats of extensions ([docs/lab.md](docs/lab.md)) | compute over strings and contract types | read or write files, start processes, call a model |
| `forjen-cli` | The commands; the only crate that runs the project's commands and writes into a repository | run approved commands, write planned files atomically | run a command nobody approved, write outside the plan |

The split is an engineering boundary, **not a security boundary**: the crates share one process and one
address space. The guarantees below come from tests and from narrow, auditable choke points, not from
the crate graph. See [docs/threat-model.md](docs/threat-model.md).

### Choke points

- **Processes in the static crate:** only `vcs.rs`, only `git`, only read-only subcommands, always with
  `core.fsmonitor`, `core.hooksPath`, `diff.external` and the pager neutralized.
- **Paths:** every repository-relative path goes through `safe::resolve`, which refuses `..`, absolute
  paths and any symbolic link along the way.
- **Running project commands:** only through `forjen-engine`'s supervisor, one per run, in a process
  group of its own, with a time limit, a redacted log and a recorded end. `forjen-cli::engine` is the
  only caller for a project's checks.
- **Writing into a repository:** only `forjen-cli::materialize`, from a plan, atomically, journaled.

## How a verdict is made

```
git (read-only) ──► two trees of text ──► analyzer ──► entities, windows, imports
                                            │
base profile ──► policy ────────────────────┼──► ratchet ──► findings (new / now-exceeds / grew)
head profile ──► policy deltas ─────────────┘
protected settings, linter reports ─────────────► findings
declared checks ──► consent ──► evidence key ──► reuse │ run (admission) ──► effectiveness
                                                                    │
                              verdict: fail > unable > pass ◄───────┘──► certification (exact tree)
```

1. **Base.** The merge-base of `HEAD` with the integration branch (declared, or the remote's default).
   A shallow clone or an unknown base is `unable`, never a guess. A repository without history is
   compared with the empty tree.
2. **Policy.** The profile of the *base* is the one applied. The head's profile is used only when the
   base has none (first adoption). Differences between both are classified mechanically as tightening,
   loosening or neutral.
3. **Analysis.** Each file is parsed with tree-sitter under hard limits (size, depth, time). A language
   is a TOML definition naming node kinds for each role; the analyzer has no per-language code.
4. **Diff.** FORJEN computes its own tree diff (renames by content similarity, edited lines), so the
   verdict does not depend on the user's git diff settings.
5. **Ratchet.** Entities are matched across the change by rename origin, structural hash, class
   membership and name. Each metric is compared with its origin: `new` (did not exist and is over),
   `now-exceeds` (was within the limit), `grew` (was over and got worse). Splits are judged as a group.
6. **Checks.** Each declared command gets an evidence key: the command, its environment, the lockfiles,
   the tool version and the content ids of every file it may depend on. A pass with the same key is
   reused. Otherwise it runs, through admission if it is heavy.
7. **Effectiveness.** A pass counts only with a signature in the output, a canary caught in a disposable
   copy, or an explicit `accept_exit_code` with a reason.
8. **Verdict.** A failure outranks "unable", which outranks a pass. A full pass on a clean commit is
   recorded against the commit's tree id.

## Where state lives

| What | Where | Shared by |
| --- | --- | --- |
| Profile (versioned mode) | `forjen.toml` in the repository | everyone, through git |
| Profile (local mode) | `<git common dir>/forjen/forjen.toml` | the worktrees of one clone |
| What FORJEN owns in a working tree | `forjen.lock` | that working tree |
| Evidence, effectiveness, certifications, journals | `<git common dir>/forjen/` | the worktrees of one clone |
| Consent, local packs, scratch copies | `$FORJEN_HOME` (default `~/.local/state/forjen`) | the user on that machine |
| The queue: ledger, logs, temporary directories and engine settings | decided per machine, not by `$FORJEN_HOME`: see [docs/engine.md](docs/engine.md#one-queue-per-machine) | every user of the machine, or one user |

Nothing is stored inside tracked files except what `init` plans and shows. There is no hosted service
and no telemetry.

## Contracts

Every document carries `schema`. A binary refuses a document with a newer schema than it knows. The
JSON Schemas in `schemas/` are generated from the types and guarded by a drift test. Consumers
(orchestrators, CI) should read the JSON reports and the exit codes, never the text output: see
[docs/integration.md](docs/integration.md).

## Decisions worth knowing

- **Rust, one binary.** Start-up cost matters for hooks; a tool that guards a repository should not need
  the repository's own runtime to be healthy.
- **Languages as data.** Adding a language is a definition plus conformance cases, validated against its
  grammar at load time.
- **No baseline file.** The base commit is the baseline. Nothing to regenerate, nothing to tamper with.
- **No single score.** A score invites compensation; findings do not trade against each other.
- **Evidence by content, not by path selection.** "Which tests does this change need" is answered by
  hashing what each check depends on. When in doubt the key covers everything.
- **No daemon.** Admission is a SQLite file and polling; a dead process's slot is reclaimed by the next
  one that looks.
- **Minimal generated content.** Agent files point at the binary. The logic and the guides are in the
  binary, versioned with it.

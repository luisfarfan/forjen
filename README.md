<h1 align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/logo/forjen-horizontal-dark.svg">
  <img src="brand/logo/forjen-horizontal.svg" alt="FORJEN" height="72">
</picture>
</h1>

**Forge better software, engineering discipline for the age of AI.**

FORJEN is a single native command-line tool that keeps a codebase from getting worse while people and
AI agents change it quickly. It judges *the change*, not the repository: existing debt never blocks,
making anything worse does. It runs the project's own checks, believes them only once they have been
seen to catch a planted failure, and certifies the exact tree that passed.

> The CLI verifies. The agent investigates. The repository remembers.

```console
$ forjen verify
forjen verify: FAIL
  worktree against base 4f1c2a9d1 · 2 code file(s) changed · full run
  - 1 finding(s) the change introduced

Findings this change introduced:
  x src/billing/invoice.py:88  Invoice.total  cyclomatic 17 (limit 15), was 14 and within the limit

Checks:
  ok   test               passed (proven earlier on this same content)
  ok   lint               passed in 0.4s — a planted failure was caught

How to fix:

  cyclomatic
    Too many independent paths: every `if`, loop, `case`, `catch` and boolean operator adds one, …
    Fix: return early for the cases that end the function (guard clauses); replace a chain of …
```

Status: **0.6.0, before 1.0.** The engine and the CLI are implemented and tested (see
[What is proven](#what-is-proven)). Use in real projects is just starting; nothing here claims field
maturity it does not have.

## Why

Linters judge files. Reviews judge intent. Neither answers the question that matters when an agent
hands you a change at 2 a.m.: *did this make the codebase worse, and did the checks that say "no"
actually check anything?*

- **A ratchet with lineage.** Each function and class is compared with what it was where the branch
  started. Code that was already over a limit may stay as it is; it may not grow. Code that is moved,
  renamed or split keeps its history, so restructuring is not punished as "new code" and a regression
  cannot hide inside a move.
- **A change cannot loosen its own rules.** The policy of the base branch governs. Raising a limit,
  adding an exclusion or making a check optional is reported, and accepted only in a change of its own
  that says who decided and why.
- **Checks that are seen to check.** Exit code 0 is not evidence. A command's pass counts once it has
  failed on a planted mistake (in a disposable copy) or shown work done in its output. Otherwise the
  result is `insufficient`, never `passed`.
- **Run once per content.** A pass is remembered by the hash of everything the command depends on.
  The same content is never verified twice; a changed lockfile, tool or command invalidates it.
- **Three outcomes, never two.** `0` pass, `1` the change made something worse, `126` could not be
  judged. "Could not judge" is never presented as a pass.
- **A harness that can be removed.** `forjen init` writes a small, explicit set of files for Claude
  Code and Codex. Every file is planned before it is written, owned by hash, kept if you edit it, and
  removed exactly by `forjen uninstall`. `forjen rollback` undoes the last change.
- **Heavy work takes turns.** Several agents in several worktrees do not start their test suites at
  once: `forjen verify` and `forjen run` queue heavy commands per machine, with no daemon.
- **Skills that improve under review.** Packs give each repository the skills, rules and commands its
  tags call for, keep their versions and go back in one command. `forjen lab` reads what agents did
  from their own transcripts (numbers and command shapes, never what was said), says where the work
  loses time, and proposes changes to skills that a person approves before they are published. No
  model is called unless you declare one.

## Ways in

| You are… | Run | It guides you to… |
| --- | --- | --- |
| **Starting** a project or a new area | `forjen guide start` | a formatter, a linter, types, a first test and boundaries, in that order |
| **Improving** existing code | `forjen guide improve` | hotspots first, pinned behaviour, moves separate from changes |
| **Maintaining** a project | `forjen guide maintain` | dependency updates, flaky checks, changing a rule in the open |
| **Evolving** an organization's skills | `forjen guide evolve` | the lab's cycle: evidence, a candidate, suites kept apart, a person's approval |

The guides are thin on purpose. They ship inside the binary, so they always match the rules the
installed version enforces.

## Install

FORJEN is one binary with no runtime to install beside it (no Python, no Node). It needs `git` on the
`PATH`. The Linux release assets are linked against the system's C library and need glibc 2.39 or later
(Ubuntu 24.04, Debian 13); on an older system, build from a checkout.

```sh
# Homebrew (macOS on Apple Silicon)
brew install luisfarfan/tools/forjen
brew install --cask luisfarfan/tools/forjen-desktop    # FORJEN Desktop, optional

# standalone: the latest release, verified against its SHA256SUMS (and its attestation, when `gh` is
# installed), into ~/.local/lib/forjen/<version>/forjen, linked from ~/.local/bin/forjen
curl -fsSL https://raw.githubusercontent.com/luisfarfan/forjen/main/scripts/install.sh | sh

# the same from a checkout, pinned to a release, and to the exact SHA-256 of its archive
scripts/install.sh v0.6.0
FORJEN_SHA256=<sha256 of the archive for your platform> scripts/install.sh v0.6.0

# from a checkout (Rust toolchain pinned in rust-toolchain.toml)
cargo install --locked --path crates/forjen-cli
```

The installer needs `curl`, `tar` and `sha256sum` or `shasum`. In GitHub Actions the same pin is the
`sha256` input of `action.yml` ([docs/integration.md](docs/integration.md)).

Keeping FORJEN itself up to date is apart from the files it manages in a repository:

```sh
forjen self check       # is a newer release out, and how is this one installed (cached for an hour)
forjen self update      # Homebrew/cargo: prints their command (--yes runs it); standalone: download,
                        # verify, try, link. Refused while the engine has runs open
forjen self rollback    # back to the version `self update` (or install.sh) replaced
forjen doctor           # what this machine lacks, including how FORJEN is installed
forjen tools check      # the tools this harness requires ([tools.<name>] in forjen.toml); --online
forjen update           # then: the files FORJEN manages in this repository (harness: forjen harness update)
```

macOS and Linux are supported. Windows is not yet: see [docs/limitations.md](docs/limitations.md).

## Quick start

```sh
forjen check            # read-only diagnosis: stacks, commands, debt, hotspots. Runs nothing.
forjen init --dry-run   # the exact files it would write
forjen init             # write them (a profile, and the files each agent reads)
forjen trust            # read and approve the commands the profile declares, once per machine
forjen verify           # judge the current change
```

`forjen init --mode local` installs without committing anything: the profile lives beside the
repository's git data, shared by all its worktrees, and the agent files are excluded locally.

## Commands

| Command | What it does |
| --- | --- |
| `forjen check` | Describes a repository without running anything of it |
| `forjen init` / `update` / `rollback` / `uninstall` | The life cycle of what FORJEN writes in a repository |
| `forjen verify` | The verdict on the current change (`--static`, `--only`, `--fresh`, `--base`, `--json`) |
| `forjen mutate` | Breaks the declared critical functions one small way at a time and checks their tests notice (`--base`, `--json`) |
| `forjen certified [REV]` | Whether a commit's exact tree has a full pass on record |
| `forjen trust` | Shows the commands a profile would run, and records your approval |
| `forjen explain [RULE]` | What a rule protects and how to fix a finding of it |
| `forjen guide NAME` | A guide for a kind of work (`start`, `improve`, `maintain`) or a topic (`architecture`, `design`, `testing`, `security`, `observability`, `regressions`) |
| `forjen backtest` | What the static gate would have said about each of the last commits |
| `forjen run -- CMD` | Runs a command under the engine: admitted when the machine has room, supervised, recorded |
| `forjen runs …` | The history: list, show, explain, logs, export, import, observe, cancel, prune, sync, current. `--remote MACHINE` asks another machine |
| `forjen engine …` | The machine: status, snapshot, profiles, reconcile, pause, resume, maintain, schedule |
| `forjen resource …` | What a run creates outside its processes, so that it is released with it |
| `forjen doctor` | What this machine and this repository are missing, and how FORJEN is installed |
| `forjen self check\|update\|rollback` | The FORJEN binary itself: a newer release, updating it, going back |
| `forjen tools check` | The tools the harness requires (`[tools.<name>]`): present and recent enough (`--online`, `--json`) |
| `forjen pack list\|show\|save\|add` | Local packs of reusable knowledge |
| `forjen schema [NAME]` | The JSON Schema of each document FORJEN reads or writes |

Reference: [docs/commands.md](docs/commands.md) · [docs/profile.md](docs/profile.md) ·
[docs/evidence.md](docs/evidence.md) · [docs/harness.md](docs/harness.md) ·
[docs/harness-spec-v1.md](docs/harness-spec-v1.md) · [docs/first-organizational-harness.md](docs/first-organizational-harness.md) ·
[docs/engine.md](docs/engine.md) · [docs/lab.md](docs/lab.md) · [docs/contracts.md](docs/contracts.md) ·
[docs/integration.md](docs/integration.md) · [docs/validation.md](docs/validation.md).

## What it measures

Function, class and file size; cyclomatic and cognitive complexity; nesting; parameters; duplicated
logic; new suppressions, untyped parameters, unused imports and variables and redefinitions; change risk (complexity against coverage, from a report you pass in); import cycles; declared architectural boundaries; protected settings; and
the *new* findings of any linter that can write SARIF, ESLint JSON or Cargo JSON. There is no single
score: each finding names one thing, where it is, what it was before and how to fix it.

Languages with structural analysis: **Python**, **TypeScript/JavaScript** (including JSX/TSX and the
code of Astro components) and **Rust**. Languages are data (a TOML definition over a tree-sitter grammar), not code. For every other
stack FORJEN still discovers and proves the project's commands and ratchets linter findings.

FORJEN does not reimplement linters, compilers or test runners. It orchestrates the ones the project
already has and holds them to account.

## What is proven

| Claim | Evidence in this repository |
| --- | --- |
| The ratchet's semantics | 237 conformance cases in [`conformance/`](conformance/README.md), each traceable to the reference behaviour it was specified from |
| The analyzer, per language | unit and integration tests in `crates/forjen-static` |
| The CLI end to end | `crates/forjen-cli/tests/cli.rs`: real repositories, real git, the built binary |
| Hostile repositories | `crates/forjen-cli/tests/adversarial.rs`: hostile git config, links, traversal, forged locks, oversized input |
| The execution engine | `crates/forjen-engine`: admission as a pure function, and real processes that compete, hang, die, are cancelled and leave things behind. On Linux, in containers: under a real memory limit and a real kernel kill (run by the pipeline), and with two real users sharing one queue (`scripts/evidence/shared-queue.sh`, run by hand; [docs/validation.md](docs/validation.md) says what has been run) |
| Packs, fleets and the lab | `crates/forjen-cli/tests/cli.rs` and `tests/lab.rs` (distribution, versions, a fleet, a proposal from transcripts to publication, an extension); `crates/forjen-lab` (collectors against fixtures of each agent's format, findings, statistics, evaluation); a pilot over real transcripts ([docs/decisions/0003](docs/decisions/0003-continuous-improvement-lab.md)) |
| The contracts | versioned JSON Schemas in [`schemas/`](schemas), with a drift test |
| FORJEN on itself | this repository is verified by its own `forjen.toml` |

What is **not** proven yet is listed in [docs/limitations.md](docs/limitations.md): field use at scale,
Windows, coverage ingestion, and effectiveness canaries for tools outside the core pack.

## Security

FORJEN reads untrusted repositories. `check` and `verify --static` execute nothing of the repository,
and the commands of a profile run only after a person approves exactly those commands on that machine.
See [SECURITY.md](SECURITY.md) and the [threat model](docs/threat-model.md), including what FORJEN does
not defend against.

## License

Apache-2.0. See [LICENSE](LICENSE), [PROVENANCE.md](PROVENANCE.md) and
[THIRD_PARTY.md](THIRD_PARTY.md).

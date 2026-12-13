<div align="center">

<h1>
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/logo/forjen-horizontal-dark.svg">
  <img src="brand/logo/forjen-horizontal.svg" alt="FORJEN" height="76">
</picture>
</h1>

### Engineering discipline for the age of AI.

FORJEN judges what a change does to your codebase, proves that your checks really check,<br>
and certifies the exact tree that passed. One native binary. No server, no telemetry.

[![Release](https://img.shields.io/github/v/release/luisfarfan/forjen?filter=v*&label=release&color=5E5CE6)](https://github.com/luisfarfan/forjen/releases)
[![CI](https://github.com/luisfarfan/forjen/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/luisfarfan/forjen/actions/workflows/ci.yml)
[![License](https://img.shields.io/github/license/luisfarfan/forjen?color=5E5CE6)](LICENSE)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux-5E5CE6)

[**Install**](#install) · [**Quick start**](#quick-start) · [**How it works**](#how-it-works) · [**Desktop**](#forjen-desktop) · [**Docs**](#documentation) · [**Releases**](https://github.com/luisfarfan/forjen/releases)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/overview-dark.webp">
  <img src="docs/assets/readme/overview-light.webp" alt="FORJEN Desktop, Overview: the state of certification, runs and machines for a synthetic organization of eight repositories" width="100%">
</picture>

<sub>FORJEN Desktop 0.6.0, and 0.7.0 for Live. Every Desktop capture on this page shows a synthetic organization, “acme”; Machines shows the Mac the demo ran on.</sub>

</div>

## An agent hands you a change. Did it make the codebase worse?

Linters judge files. Reviews judge intent. Neither says whether *this change* left the code worse than it
found it, or whether the checks that answered "fine" checked anything at all. FORJEN does, in one command:

```console
$ forjen verify
forjen verify: FAIL
  worktree against base 233e39566 · 1 code file(s) changed · full run
  - 1 finding(s) the change introduced

Findings this change introduced:
  x src/pricing.py:4  apply_pricing  cyclomatic 19 (limit 15), was 2 and within the limit

Checks:
  ok   test               passed in 0.3s — output shows 84 unit(s) of work

How to fix:

  cyclomatic
    Too many independent paths: every `if`, loop, `case`, `catch` and boolean operator adds one, …
    Fix: return early for the cases that end the function (guard clauses); replace a chain of …
```

The tests passed. The change still fails, because the function went from 2 paths to 19, and the report says how
to fix it. An agent reads that and repairs its own work before a person sees it.

## What you get

| | |
| --- | --- |
| **Gates that know your debt** | A ratchet compares each function with what it was on the base branch, through moves, renames and splits. Old debt never blocks you. Making it worse does. |
| **Checks that prove they check** | Exit code 0 is not evidence. A pass counts once the command has caught a planted failure, or shown the work it did. |
| **The exact tree, certified** | A full pass is recorded against the hash of the tree. `forjen certified HEAD` answers with evidence, not memory. |
| **Nothing verified twice** | A proof is reused only for the same content, command, tool and lockfile. Change any of them and it runs again. |
| **Agents that take turns** | Ten worktrees do not start ten test suites. Heavy commands queue per machine, supervised and recorded, with no daemon. |
| **One standard, many repositories** | Profiles, packs and skills travel to a whole fleet. Your edits are kept, and every change can be rolled back. |
| **A standard that learns** | `forjen lab` finds where verification time goes and compares experiments. Skill changes are proposed, then approved by a person. |

It also covers import cycles and architectural boundaries, duplicated logic, weakened suppressions, change risk
from your coverage report, and [mutation tests](docs/commands.md) for the functions you call critical. There is
no single quality score: each finding names one thing, where it is, what it was, and how to fix it.

## How it works

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/certification-dark.svg">
  <img src="docs/assets/readme/certification-light.svg" alt="Certification cycle: a change passes through the ratchet and the proven checks into forjen verify, which ends in pass (exit 0), worse (exit 1) or not judged (exit 126)" width="100%">
</picture>

**A change cannot loosen its own rules.** The base branch's policy governs. Raising a limit or adding an exclusion
is reported, and belongs in a change of its own that says who decided and why.

### From a change to evidence, and back to the standard

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/engineering-flow-dark.svg">
  <img src="docs/assets/readme/engineering-flow-light.svg" alt="Engineering flow: the Foundation sets the standard, people and agents change code, Efficiency queues the work, Assurance certifies it, and Evolution turns the evidence into changes a person reviews" width="100%">
</picture>

## Works with your agents

`forjen init` writes a small set of files for **Claude Code** and **Codex**: the rule that only exit 0 means
"done", skills for starting, improving and maintaining code, and hooks. Each file is shown before it is written,
kept if you edit it, and removed exactly by `forjen uninstall`.

FORJEN runs no agent and calls no model. Agents investigate and write; FORJEN measures and certifies what they
did. If you plan work with **REIN**, `forjen lab ingest --source rein` reads its gate records to show what
verification cost, task by task. REIN is a separate tool, and FORJEN does not need it.

## FORJEN Desktop

The engineering control plane: a native app (Rust, [PRISM UI](https://github.com/luisfarfan/prism-ui), no WebView)
over the same CLI. It owns no data. It shows what `forjen` reports, and asks `forjen` to act once you confirm.

<picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/live-dark.webp"><img src="docs/assets/readme/live-light.webp" alt="Live: sessions, agents, working trees, candidates, checks, branches, releases and what is served, for each repository of a synthetic organization" width="100%"></picture>

<sub><b>Live.</b> What is being developed now, as it happens: who works where, and how far each change has got.</sub>

<table>
<tr>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/certification-view-dark.webp"><img src="docs/assets/readme/certification-view-light.webp" alt="Certification: which repositories have a certified tree"></picture><br><sub><b>Certification.</b> Which exact trees have a pass on record.</sub></td>
<td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/flow-dark.webp"><img src="docs/assets/readme/flow-light.webp" alt="Engineering Flow: gates and changes with their cost"></picture><br><sub><b>Engineering Flow.</b> What each check cost, and why it ran.</sub></td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/runs-dark.webp"><img src="docs/assets/readme/runs-light.webp" alt="Runs: the history of supervised runs"></picture><br><sub><b>Runs.</b> What ran, how it ended, what it used and printed.</sub></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/machines-dark.webp"><img src="docs/assets/readme/machines-light.webp" alt="Machines: capacity and queue of the machine"></picture><br><sub><b>Machines.</b> Capacity, queue and health.</sub></td>
</tr>
<tr>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/performance-dark.webp"><img src="docs/assets/readme/performance-light.webp" alt="Performance: waiting and run time by check"></picture><br><sub><b>Performance.</b> Where each check's time goes: waiting or running.</sub></td>
<td><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/readme/experiments-dark.webp"><img src="docs/assets/readme/experiments-light.webp" alt="Experiments: one running and one adopted, with runs before and after"></picture><br><sub><b>Experiments.</b> What was tried, what it changed, who decided.</sub></td>
</tr>
</table>

## Install

```sh
# Homebrew, macOS on Apple silicon
brew install luisfarfan/tools/forjen
brew install --cask luisfarfan/tools/forjen-desktop   # the desktop app, optional
```

```sh
# macOS or Linux: the latest release, checked against its SHA256SUMS, into ~/.local
curl -fsSL https://raw.githubusercontent.com/luisfarfan/forjen/main/scripts/install.sh | sh
```

```sh
# from source, with the toolchain pinned in rust-toolchain.toml
cargo install --locked --path crates/forjen-cli
```

You need `git`. No Python, no Node. The Homebrew tap can trail the
[latest releases](https://github.com/luisfarfan/forjen/releases), so its Desktop may be older than the one shown here; the
script always takes the newest CLI.
Pin a version or a checksum, or use the GitHub Action: [docs/integration.md](docs/integration.md). Later,
`forjen self update` and `forjen self rollback` move the binary forward and back.

## Quick start

In any git repository:

```sh
forjen check            # read-only: stacks, commands, debt, hotspots. Runs nothing of yours
forjen init --dry-run   # the exact files it would write
forjen init             # write them
forjen trust            # read and approve the commands your profile runs, once per machine
forjen verify           # judge the current change
```

`forjen init --mode local` keeps everything out of your commits. From there, pick a guide. They ship inside the
binary and match the rules it enforces:

| You are… | Run |
| --- | --- |
| starting a project | `forjen guide start` |
| changing existing code | `forjen guide improve` |
| keeping a project healthy | `forjen guide maintain` |
| evolving your organization's skills | `forjen guide evolve` |

## What has been measured

Three kinds of evidence, kept apart on purpose.

| Kind | Result | Source |
| --- | --- | --- |
| **Operational** | First adopter, read on 2026-12-09: 1,571 gates and 116 shipped changes ingested; 9,413 supervised runs (210.9 h) and 2,485 CI runs (76.3 h) | [engineering flow](docs/evidence/engineering-flow.md) |
| **Operational** | Counting each gate once cut that adopter's reported planner verification from 43.9 h to 25.0 h: the rest was double counting, not work saved | [engineering flow](docs/evidence/engineering-flow.md) |
| **Laboratory** | A synthetic fleet of 20 repositories adopts the harness in 2.44 s; running it again takes 1.38 s and writes 0 files | [harness convergence](docs/evidence/harness-convergence.md) |
| **Laboratory** | 237 conformance cases fix the ratchet's semantics | [conformance](conformance/README.md) |
| **Estimate** | Ten changes at once: 54.1 min of verification certifying each one, 21.6 min certifying the integrated result, or 39.6 min if that fails once and must be split. Computed from medians, **never run** | [engineering flow](docs/evidence/engineering-flow.md#ten-changes-at-once-an-estimate---parallel-10) |

## Status

**Before 1.0, with one organization as its first adopter.** The CLI and the Desktop are released separately. Contracts are
versioned; limits and defaults will still move with use.

| | Available | Not yet |
| --- | --- | --- |
| **CLI** | macOS on Apple silicon; Linux x86_64 and arm64 (glibc 2.39 or later, older from source) | Windows |
| **Desktop** | macOS on Apple silicon, ad-hoc build without notarization | Linux builds in CI, with no published package |
| **Structural analysis** | Python, TypeScript/JavaScript, Rust | Other languages get command discovery, proven checks and linter ratchets |

There is no track record across teams yet. [docs/limitations.md](docs/limitations.md) lists every known gap.

## Documentation

| | |
| --- | --- |
| **Use it** | [Commands](docs/commands.md) · [Profile](docs/profile.md) · [CI and integration](docs/integration.md) · [Limitations](docs/limitations.md) |
| **Scale it** | [Harness](docs/harness.md) · [Your first organizational harness](docs/first-organizational-harness.md) · [Engine](docs/engine.md) · [Lab](docs/lab.md) · [Engineering flow](docs/engineering-flow.md) |
| **Check it** | [What counts as evidence](docs/evidence.md) · [Validation](docs/validation.md) · [Contracts](docs/contracts.md) · [Decisions](docs/decisions) · [Desktop](desktop/README.md) |

## Contributing and security

[CONTRIBUTING.md](CONTRIBUTING.md) explains how changes are made, and [the constitution](PRODUCT_CONSTITUTION.md) what
belongs in FORJEN. This repository is verified by its own `forjen.toml`.

`forjen check` and `forjen verify --static` run nothing of the repository they read; a profile's commands run only
after a person approves exactly those commands on that machine. Report a vulnerability through
[SECURITY.md](SECURITY.md); the [threat model](docs/threat-model.md) says what FORJEN does not defend against.

## Related projects

[PRISM UI](https://github.com/luisfarfan/prism-ui) draws FORJEN Desktop. [AEGIS](https://github.com/luisfarfan/aegis)
gives agents access to APIs without the keys. [MOTIVE](https://github.com/luisfarfan/motive) is a native production
studio for macOS. Each stands alone.

## License

[Apache-2.0](LICENSE). See [PROVENANCE.md](PROVENANCE.md) and [THIRD_PARTY.md](THIRD_PARTY.md).

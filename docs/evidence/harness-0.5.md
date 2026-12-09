# Harness certification evidence

The organizational harness (`forjen harness …`) is certified on synthetic organizations only: every
fixture is built in a temporary directory and names no real company, path or content.

## Reproduce

```sh
sh scripts/evidence/harness/certify.sh
```

From a clean checkout this builds `forjen`, runs the scenarios, builds a synthetic workspace of 200
repositories (`REPOS` changes the size), times the commands over it and writes
`target/harness-evidence/evidence.md`. The build runs `cargo build`, which may fetch crates unless the build is offline or vendored; the scenarios
and timings fetch nothing, read no secret and run no script of any repository. `FORJEN=<binary>` skips the build; `SKIP_SCENARIOS=1` skips the scenarios.

## Scenarios

`cargo test -p forjen-cli --locked --test harness_certify` runs, through the binary: a single repository;
a multi-project workspace (nested repositories, product and team kept); a multi-stack company (Rust,
Python, TypeScript as `node`, Go); a legacy migration (adapters, repository-specific files and secrets
never copied, sources unwritten, a conflict resolved by a person); two organizations on one machine
(separate namespaces, a disagreeing organization judged 126); policy conflicts; a renamed repository;
worktrees; partial failure and convergence; rollback of the root and of a repository; preservation of
existing files; the GitHub and GitLab integrations (opt-in, read-only, no secret); no commit, push or
script run; a workspace of many repositories in a stable order; the bytes an agent loads; and the script
itself.

## Measured

One run on an Apple-silicon Mac, debug build, 200 repositories (milliseconds):

| step | ms |
|---|---|
| harness discover | 5468 |
| harness import | 4647 |
| harness plan | 21771 |
| harness update (200 adoptions, each a `forjen init`) | 34614 |

Measured with other work on the machine. On a workspace of 60 synthetic repositories with the machine
otherwise idle, `harness plan` took 3.28 s before the review fixes and 2.41 s after them: asking git for
the top level and the common directory in one call (`Repo::discover`) and computing each repository's
identity once per command took git invocations from 601 to 361.

Bytes an agent loads before the person types anything: the instruction file it starts with (Claude Code
reads `CLAUDE.md` and its `@AGENTS.md` import; Codex reads `AGENTS.md`) plus the front matter of each
listed skill. A skill's body is read only when it is used.

| from | claude | codex |
|---|---|---|
| harness root | 230 | 230 |
| managed repository | 2193 | 2067 |

`plan` is about 110 ms per repository under load, dominated by per-repository planning and its git calls.

Timings depend on the machine and are evidence of scale, not a limit. CI runs the harness tests and
this script on Linux and macOS.

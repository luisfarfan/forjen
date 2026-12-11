# The harness: what FORJEN writes in a repository

`forjen init` writes the minimum each agent needs to find the tool. The logic and the guides stay in the
binary.

| File | What | For |
| --- | --- | --- |
| `forjen.toml` | the profile (created once, then yours) | everyone |
| `forjen.lock` | what FORJEN owns here, with hashes | FORJEN |
| `AGENTS.md` | one marked block with the working rules | Codex, Claude Code, others |
| `CLAUDE.md` | one marked block importing `@AGENTS.md`, unless the file already imports it | Claude Code |
| `.claude/skills/forjen-{start,improve,maintain}/SKILL.md` | three thin skills that call `forjen guide …` | Claude Code |
| `.claude/settings.json` | two hook entries: `SessionStart`, `Stop` | Claude Code |
| `.agents/skills/forjen-{start,improve,maintain}/SKILL.md` | the same three skills | Codex |
| `.codex/hooks.json` | two hook entries | Codex |

The `SessionStart` hook prints two lines of context. The `Stop` hook runs `forjen verify --static`
(nothing of the project is executed) and, if the change introduced findings, asks the agent to fix them
once; it never loops and never fails the agent. Set `hooks = false` under `[harness]` to leave them out.

## Ownership

- **Plan before change.** Every command that writes shows what it will create, update, adopt, remove or
  keep. `--dry-run` stops there.
- **By hash.** A file, a block or a hook entry is FORJEN's only while its content is what FORJEN wrote.
  If you edit it, it is yours: `update` and `uninstall` keep it and say so.
- **Never over your work.** A file that exists and is not in the lock is not touched. A block is added
  to your `AGENTS.md`; the rest of the file is not read as policy and not rewritten.
- **Atomic.** Each file is written to a temporary sibling and renamed.
- **No links.** A path that passes through a symbolic link is refused.
- **Journaled.** What a change replaced is kept under the repository's git data. `forjen rollback`
  restores it, leaving alone any file that changed since.

## Modes

**Versioned** (default): the profile and the agent files are committed. The policy is reviewed like
code and a change cannot loosen it unnoticed.

**Local**: nothing in the repository's history changes.

- The profile is `<git common dir>/forjen/forjen.toml`: one per clone, shared by all its worktrees,
  outside all of them.
- Agent files are created only where no tracked file would change, and listed in `.git/info/exclude`.
- Hooks go to `.claude/settings.local.json`.
- Run `forjen update --yes` in a new worktree to place the agent files there, or
  `forjen update --worktrees --yes` from any of them to do it in all.

Local mode is for trying FORJEN on a repository you do not own the conventions of, or beside an existing
harness. Its policy is not reviewed by anyone but you.

## Packs

A pack is a directory of **data**: language definitions, stack definitions (how to recognize a project
and its usual commands), remediation texts, guides, and the skills and rules a team wants the agents of
its repositories to have. Nothing in a pack is executed.

- `core` is embedded in the binary. Its provenance is in `pack.toml`.
- Local packs live in `$FORJEN_HOME/packs/`. `FORJEN_HOME` (by default `$XDG_STATE_HOME/forjen`, else
  `.local/state/forjen` in the home directory) is the user's own state outside any repository: what
  `forjen trust` approved (`approvals.jsonl`), local packs and the scratch copies a verification makes.
  It no longer places the engine's queue (ledger, logs and settings): where that is does not depend
  on the environment, see [engine.md](engine.md#one-queue-per-machine).
- `forjen pack add DIR` validates and copies a pack into it;
  `forjen pack save NAME` writes one from the commands the current repository declares, so that the
  next project of the same kind starts from them.
- A local pack may hold `pack.toml`, `remediation.toml`, `stacks/*.toml`, `guides/*.md`,
  `skills/<name>/SKILL.md` with the files beside it (`skills/<name>/references/api.md`, up to three
  levels, no hidden files), `rules/<name>.md` and `commands/<name>.md`. Any other file is refused. A file
  of a skill is written beside its `SKILL.md`; FORJEN never runs it.
- A skill's files are text, with two exceptions a pack states plainly. **Images** (PNG, JPEG, GIF,
  WebP, recognized by their first bytes and an extension that agrees) under `skills/<name>/assets/`,
  written byte for byte. **Scripts** the skill's instructions tell an agent to run, listed in
  `pack.toml` (`executables = ["skills/impeccable/scripts/impeccable"]`), text that starts with `#!`,
  written with mode 0755. An executable file the pack does not declare, a declared one without `#!`, an
  image outside `assets/` or whose bytes are not the image its name says, and any other binary are
  refused by name. FORJEN still never runs any of them; a script runs when an agent or a person runs it.
- **No credential crosses a pack.** `pack add`, `update` (also from `fleet apply`) and `lab publish`
  read every text file of a pack for a value in the shape of a credential and refuse it by file and line,
  never showing the value; `pack lint` is not needed for that. In code files (`.js`, `.ts`, `.py`, `.rs`
  and the like, and declared scripts) an unquoted value is an expression, not a secret.
- A skill of a pack is written where each agent of the profile reads skills
  (`.claude/skills/<name>/`, `.agents/skills/<name>/`), a rule in `.claude/rules/` and a command in
  `.claude/commands/`, the only such directories an agent has. Rules are written once, also where Codex
  is the only agent, and when an agent that reads no rules of its own is installed, FORJEN's block in
  `AGENTS.md` sends it to `.claude/rules/` (one whose front matter names `paths` applies to those paths).
  They are managed
  like every other file of the harness: shown in the plan before they are written, owned by hash,
  brought up to date by `forjen update` (in every working tree with `--worktrees`), removed when the
  pack no longer holds them and by `forjen uninstall`, and kept as yours once you edit them. A skill
  has to open with a front matter that gives its `name` and `description`; a file with characters a
  reviewer cannot see is refused; names beginning with `forjen-` are the tool's; two packs cannot hold
  the same name. A repository takes the packs its profile lists, and from each pack what
  the pack's entries give it (below).
- Rules are read in every session unless their front matter ties them to paths: `session-load`
  measures what that costs (`forjen check`) and can hold its growth.
- Saved packs carry commands and their proofs only: no limits, exceptions, paths or environment. They
  stay on the machine; there is no registry.
- A command proposed by a pack is still only a proposal: it needs review, consent and its proof.

### Who receives what

By default every repository that lists a pack receives all of it. A pack can say otherwise, item by
item, and say who answers for it:

```toml
name = "engineering"
version = "2.4.0"
license = "LicenseRef-private"
owner = "platform"

[budgets]                       # what one repository may carry in every session
rules_bytes = 20000
description_chars = 15000

[skills.release]
consumers = ["backend", "billing-api"]   # tags, repository names or ids, matched exactly; ["_all"] for every repository
requires = ["python"]           # a receiver without it is an error, never a silent skip
excludes = ["legacy"]           # a receiver with it is an error too
agents = ["claude"]             # default: every agent of the profile
status = "active"               # active | under-review (kept, not distributed) | retired
owner = "release-team"
decision = "D47"

[rules.backend-56-errors]
consumers = ["backend"]
```

A repository's tags are in its profile (`[harness] tags = ["backend", "python"]`); its name is the
directory that holds its git data, the same from every worktree. An entry must name something the pack
holds (a retired one may have left). `forjen pack lint DIR|NAME [--repo R] [--tags a,b] [--strict]
[--json]` judges a pack as one repository would receive it: the form of each skill, pointers into a
skill's own files that the pack lacks, what looks like a secret, the budgets, near-duplicate
descriptions, and the files it would receive (`selected`).

### Versions and fleets

A pack that changes takes a new version: `pack add` refuses other contents under the same version, and
`pack save` counts its patch up. The version it replaces is kept on the machine:
`forjen pack history NAME` lists them and `forjen pack rollback NAME [--to VERSION]` brings one back.
Repositories follow with `forjen update`.

- **A version never changes.** A kept version is written apart, renamed into place and made read-only,
  with the digest of its contents. It is checked before it is reused or brought back: a copy that changed
  after it was kept is refused, and `history` says it is damaged. A version number once given to some
  contents is never given to others, even after the pack moved on.
- **A replacement is whole or nothing.** The new contents are written beside the pack and renamed into
  place; a replacement stopped between its two renames is finished or undone the next time the pack is
  read.
- **One writer at a time.** `pack add`, `save` and `rollback` take turns across processes (the
  machine-wide lock of packs), and `fleet apply` updates each repository in that repository's own turn,
  the one `forjen update` takes.
- **Nothing is left out in silence.** A pack is read file by file, and what cannot be read (a link, a
  special file, a path that is not allowed, a file over 2 MiB, one that is not UTF-8 text, an executable)
  is refused with every such file named. Only `.git` and `.DS_Store` are passed over.

`fleet.toml` names the repositories a team distributes to:

```toml
schema = 1

[[repo]]
path = "../billing-api"          # relative to the manifest
tags = ["backend", "python"]     # what its profile should say; absent: not checked
packs = ["core", "engineering"]
```

`forjen fleet status [--manifest FILE] [--json]` says where each one stands: `current`, `drift` (files to
write or remove, a pack of another version than this machine's, a profile that says other tags or packs
than the fleet) or `unable`, with the files a person changed. Exit `0`, `1` or `126`.
`forjen fleet apply [--worktrees] [--dry-run] [--yes]` updates those that only lag behind; a repository
whose profile disagrees is left to a person, since its profile is its policy. `core` is FORJEN's own pack,
which every profile holds: a fleet entry that does not list it agrees with a profile that does.

`forjen harness update` is the one exception: for an entry with `adopt = "local"` the fleet is where a
person declares the repository's tags and packs, and its profile is the local copy FORJEN wrote outside
the repository (`<git common dir>/forjen/forjen.toml`) when it adopted it. There `update` restates the
profile's `tags` and `packs` lines that differ from the fleet's, under the repository's turn and only if
the file is still what was planned on, then brings the repository up to date; if that fails, the profile
is put back and its working trees are brought back in step with it. Every other line stays; a list written over several lines is left to a person. `--dry-run`
says `profile <path>: tags [...] -> [...]` and writes nothing.

Only the profile FORJEN last wrote is restated: `update` records its hash beside it
(`<git common dir>/forjen/profile.sha256`) when it adopts the repository or restates the profile, with the
commit of the harness root's checkout it followed (`fleet <commit>`) when the harness root is a git
repository. While a restate is under way the record names both texts, so a run stopped at any point leaves
a profile that is still FORJEN's and the next run converges. A checkout of the harness that does not
contain the recorded commit (an older working tree of it, a branch apart from it, or a copy without its
history) does not restate or record the profile: the plan says `left` and names the commit; git decides it,
FORJEN keeps no version of its own. `fleet.toml` is read once when the run begins, and the commit only when a
guard needs it (a run with nothing to do asks git nothing about the harness); under each repository's turn
both are checked again, so a checkout or a `fleet.toml` that changes during the run changes nothing. A
shallow checkout is told to `git fetch --unshallow`; if the harness's history was rewritten and the
recorded commit is gone, removing the record hands the profile back to be recorded once it agrees. One a person edited since is left to them and said; one a person changes while the update waits
for the repository's turn is not recorded as FORJEN's. A local profile FORJEN did not last write (other tooling
adopted it, or a person edited it) is recorded on the first run where it agrees with its entry
(`profile <path>: recorded`), so a person hands it back to the fleet by making it agree.
`forjen uninstall --purge` removes the record with the profile.
A pack the fleet names that this machine does not hold and this update does not install leaves the
profile as it is, and the plan says so. A profile the repository holds (`forjen.toml`) is a person's and is
still left. To go back, revert the fleet entry and rerun `update`.

To use one, name it: `forjen init --pack NAME` (recorded under `[harness] packs` and, with its hash, in
the lock). From then on its stacks take part in discovery, and its remedies and guides are what
`forjen explain` and `forjen guide` print first. `forjen doctor` says when a local pack is no longer the
one the lock recorded. Local packs cannot add languages: a language needs a grammar compiled into the
binary.

## An organization's harness

Above one repository sits the organization: the repositories that share engineering knowledge, and the
knowledge. `forjen harness init` writes its files (`harness.toml`, `fleet.toml`, the organization's pack,
`harness.lock`); `discover`, `import`, `resolve`, `validate`, `plan`, `status` and `update` find the
repositories, move the portable knowledge into the pack and distribute it. It reuses what this page
describes (the profile, packs, fleets, ownership by hash, the journal) and adds three documents and a
namespace for each organization's state under `$FORJEN_HOME/orgs/<org>/`.

- [harness-spec-v1.md](harness-spec-v1.md) is the specification: levels, files, identity, classes,
  conflicts, namespaces, lifecycle.
- [first-organizational-harness.md](first-organizational-harness.md) walks a newcomer from `init` to a
  first `update`.
- [evidence/harness-0.5.md](evidence/harness-0.5.md) is how it was certified, on synthetic organizations.

A machine need not hold every repository of the fleet. A fleet entry with nothing at its `path`, and whose
`id` no repository under the workspace roots has, is reported `absent <path>` (`not on this machine`) by
`plan`, `status` and `validate`, and `skip <path>` by `update`, and fails none of them; nothing is created
for it and its path in `fleet.toml` is left as it is. What `fleet.toml` says of it (its packs) is still
validated. A directory at that path with another identity, a path that cannot be read, a workspace root
that cannot be read, or several candidates for one `id` still fail: those are a mistake to fix, not a
machine without the repository.

`[policy] hooks = false` in `harness.toml` says no repository of the organization installs FORJEN's agent
hooks: the profiles `update` adopts are written with `hooks = false`, and `validate` reports a profile with
hooks on as a `policy:<repo>:hooks` conflict. A profile that already exists is not rewritten; its owner
changes it, or a person resolves the conflict.

### Every checkout of a repository

`forjen harness checkouts [ROOT] [--json]` lists, for each repository `discover` finds under ROOT, every
checkout `git worktree list` knows, inside ROOT or not (agents' and
tools' worktrees usually live elsewhere): the branch, or the detached head; how many paths hold
uncommitted work (`git status`, untracked included; absent when it could not be read); `missing` when git
still lists a directory that is gone; whether its `forjen.lock` has the main checkout's bytes (`same`),
other bytes (`differs`: another FORJEN or pack wrote it, or a person edited it), neither has one
(`absent`), or one side cannot be compared (`unknown`); the `rein ship` change whose worktree it is, from
the ship states (`.rein/ship/*.json`) of the repositories under ROOT; and how many runs this machine's
ledger saw start in it in the last 30 days, and when the last was. Only git runs, read-only (no index
lock), a few repositories at a time; nothing is created, moved, cleaned or removed. Orca's worktrees are
git worktrees and are found the same way; Orca's own records are not read (it publishes no contract
FORJEN could read).

### What each repository is made of: the inventory

`forjen harness inventory [ROOT] [--json]` reads each repository `discover` finds under ROOT and says
what it is made of, from its own files and the stacks of the core pack and the organization's packs:

- `stacks` with the markers that revealed them; `package_managers` from the lockfiles a stack's
  `[[runner]] when` names (`pnpm`, `yarn`, `bun`, `uv`, `poetry`, `pdm`; `npm` from the fallback runner;
  the stack's name when its runner names no launcher, as for `rust`); `workspaces` as package.json
  `workspaces`, `pnpm-workspace.yaml`, Cargo's `[workspace] members` and `[tool.uv.workspace] members`
  declare them, globs as written;
- `tasks` as `forjen pipeline discover` reads them (mise, make, just, package.json scripts), each with
  how it is started (`invocation`), the stack `tools` its commands run, the tasks, scripts and the
  repository's own executables it calls (`refs`, `bin:<name>` for one `[project.scripts]` or package.json
  `bin` builds) and the programs nothing accounts for (`unknown`). `--tasks --json` prints, in its own
  document (`inventory-tasks`, joined by repository path and task runner and name), what each task is
  (`shape`: `shell`, `alias`, `wrapper`, `command`, `pipeline`), whether a program it runs is known only
  when it runs (`dynamic`: `"$engine"`, `eval`), the programs a manifest of the repository declares
  (`declared`) and each suite's `identity`: `inventory-report` keeps the shape 0.8.0 published, which its
  readers read closed;
- `suites`: every task that runs a tool some stack runs as a `test` command (or that a `[[tool]]` says is
  a test runner, `kind = "test"`), and every stack `test` command whose conditions hold and whose tools no
  task runs already. A repository has as many as it declares (unit, end-to-end, contract…). A suite is
  never inferred from a task's name. Each has an `identity` (in `inventory-tasks`): its directory and test commands, without the
  words that only change how a run is shown or watched (`--headed`, `--ui`, `--reporter`, `-v`), with its
  configuration, projects, filters and environment. Suites with one identity are variants of one suite
  (`test:e2e`, `test:e2e:headed`), and the text lists them as one;
- `ci` (systems, each pipeline file with its sha256, verifying and deploying jobs, unknown references),
  `services` (the root's compose files and the CI jobs' `services`) and `policies` (`forjen.toml`,
  `forjen.lock`, `harness.toml`, `CODEOWNERS`);
- `sources`: every file read, with its sha256, and the `digest` of the whole document. One tree gives
  one document, byte for byte.

**How a command is read.** Commands are split as the shell splits them, without running or expanding
anything: quotes and escapes keep their text together (`grep -E 'a|b'` is one command), comments and
here-document bodies are not commands, `$(…)` and backquotes are commands of their own, `sh -c '…'` is
read through, a case arm's pattern (`web)`) is not a command, and a word that holds an expansion keeps its
`$`, so a program known only at run time is never taken for a name. A make recipe has its variables read
as values first (`$(PYTHON)`), `$(shell …)` as a command. Launchers (`npx`, `pnpm exec`, `uv run` and its
options, `env`, `nohup`) are dropped; a wrapper that starts a command after `--` (`forjen run … -- <cmd>`,
an execution script given as a variable: `python3 "$engine" run -- <cmd>`) is read as `<cmd>`. The shell's
grammar and builtins, the base system's utilities (POSIX, coreutils, `curl`, `openssl`…), a version or help
probe (`cargo --version`) and a module of Python's standard library (`python -m unittest`) are never tools.

**Native First.** A program no stack recognizes is `declared` when a manifest of the repository declares
it: package.json dependencies (every section, every member), pyproject.toml (`[project]` dependencies,
optional dependencies, dependency groups, uv's and Poetry's), `requirements*.txt`, mise.toml `[tools]` and
`.tool-versions`. An executable the repository builds is a reference, and `python -m <module>` of the
repository or of a declared dependency is declared. A stack complements the manifests: it says what kind
of command a tool runs, and it is the remedy only for what no manifest can say (a program installed on the
machine, or one whose name differs from its package's: `ng` of `@angular/cli`). Whether a tool is
installed on this machine is not the inventory's question: the same tree gives the same inventory on every
machine (`forjen tools check` asks about the machine).

A task or suite is `resolved` when every tool it runs is one a stack recognizes or a manifest declares,
`unknown` when not, and `discovered` when there is nothing to resolve. An unknown tool is named with its
remedy: declare it where the repository declares its tools, or a stack in the organization's pack
(`packs/<org>/stacks/<name>.toml`) with a `[[tool]]` that matches it, and a `[[command]]` of its kind (or the
tool's own `kind = "test"`, which proposes no check) when it is a test runner. The remedy's pattern names
the subcommand it saw (`\bkustomize\s+build\b`): a tool takes the kind of every stack command its pattern
matches, so `\bcargo\b` would make every `cargo` a test runner. Nothing is guessed from a framework or a
name. A script that is not a task of the file (`pnpm build` of a workspace member) is a reference, not an
unknown tool.

**Observed, not certified.** `verified` is said when this machine's ledger holds a passed run in the
entry's own directory, on the commit the repository is at now, with nothing uncommitted then and nothing
uncommitted now, whose command is the entry's invocation or text (the ledger keeps a digest of each command
line, and the join compares digests). The text says "passed here on this commit": an exit 0 that was
observed, not a certification (`forjen verify` certifies: effectiveness and the exact tree). It is never
recorded, because it changes with every run.

A repository is read up to 20 000 files, five directories down, each directory in name order: past that
the inventory says `truncated` (and the text, `partial`), and what it found is the same on every machine.

The command reads only. It says, per repository, whether the inventory is `new`, `changed` or
`unchanged` against the last version recorded, or `unrecorded` without an organization or an identity.
`--history REPO` (a path or a `git:` identity) lists the recorded versions. Exit `0`, or `126` when a
repository could not be judged.

`forjen harness update` records: for each fleet repository it found, the `repo-inventory` document under
`$FORJEN_HOME/orgs/<org>/inventory/<identity>/<digest>.json` and a line `{digest, at, forjen}` in
`history.jsonl` there, only when the digest differs from the last line, under the store's own lock (every
checkout of the harness root shares it). Its plan shows
`inventory  record  <repo> (new|changed)`; with nothing changed it records nothing and says `Nothing to do.`. The
repository's files are the source of truth: removing the directory and running `update` again rebuilds
the latest document byte for byte.

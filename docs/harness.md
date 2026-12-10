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
consumers = ["backend", "billing-api"]   # tags or repository names; default ["_all"]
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
whose profile disagrees is left to a person, since its profile is its policy.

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

### What each repository is made of: the inventory

`forjen harness inventory [ROOT] [--json]` reads each repository `discover` finds under ROOT and says
what it is made of, from its own files and the stacks of the core pack and the organization's packs:

- `stacks` with the markers that revealed them; `package_managers` from the lockfiles a stack's
  `[[runner]] when` names (`pnpm`, `yarn`, `bun`, `uv`, `poetry`, `pdm`; `npm` from the fallback runner;
  the stack's name when its runner names no launcher, as for `rust`); `workspaces` as package.json
  `workspaces`, `pnpm-workspace.yaml`, Cargo's `[workspace] members` and `[tool.uv.workspace] members`
  declare them, globs as written;
- `tasks` as `forjen pipeline discover` reads them (mise, make, just, package.json scripts), each with
  how it is started (`invocation`), the stack `tools` its commands run, the tasks and scripts it calls
  (`refs`) and the commands no stack recognizes (`unknown`); launchers (`npx`, `pnpm exec`, `uv run`,
  `python -m`…) are dropped first, and the package managers' own commands and the shell's are nothing to
  resolve;
- `suites`: every task that runs a tool some stack runs as a `test` command, and every stack `test`
  command whose conditions hold and whose tools no task runs already. A repository has as many as it
  declares (unit, end-to-end, contract…). A suite is never inferred from a task's name;
- `ci` (systems, each pipeline file with its sha256, verifying and deploying jobs, unknown references),
  `services` (the root's compose files and the CI jobs' `services`) and `policies` (`forjen.toml`,
  `forjen.lock`, `harness.toml`, `CODEOWNERS`);
- `sources`: every file read, with its sha256, and the `digest` of the whole document. One tree gives
  one document, byte for byte.

A task or suite is `resolved` when every tool it runs is one a stack declares, `unknown` when not, and
`discovered` when there is nothing to resolve. An unknown tool is named with its remedy: a stack in the
organization's pack (`packs/<org>/stacks/<name>.toml`) with a `[[tool]]` that matches it, and a
`[[command]]` of its kind when it is a test runner. The remedy's pattern names the subcommand it saw
(`\bcargo\s+build\b`): a tool takes the kind of every stack command its pattern matches, so `\bcargo\b`
would make every `cargo` a test runner. No other configuration exists for it, and nothing is guessed from
a framework or a name. A command run through `forjen run [options] -- <command>` is read as `<command>`;
a script that is not a task of the file (`pnpm build` of a workspace member) is a reference, not an
unknown tool. `verified` is said when this machine's ledger holds a passed run in the entry's own
directory, on the commit the repository is at now with nothing uncommitted, whose command is the entry's
invocation or text (the ledger keeps a digest of each command line, and the join compares digests); it is
never recorded, because it changes with every run.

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

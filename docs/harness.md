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
  `skills/<name>/SKILL.md` and `rules/<name>.md`. Any other file is refused.
- A skill of a pack is written where each agent of the profile reads skills
  (`.claude/skills/<name>/SKILL.md`, `.agents/skills/<name>/SKILL.md`) and a rule in `.claude/rules/`,
  the only such directory an agent has: send other agents to a rule from `AGENTS.md`. They are managed
  like every other file of the harness: shown in the plan before they are written, owned by hash,
  brought up to date by `forjen update` (in every working tree with `--worktrees`), removed when the
  pack no longer holds them and by `forjen uninstall`, and kept as yours once you edit them. A skill
  has to open with a front matter that gives its `name` and `description`; a file with characters a
  reviewer cannot see is refused; names beginning with `forjen-` are the tool's; two packs cannot hold
  the same name. A repository takes the packs its profile lists: which repositories get which
  knowledge is decided by listing packs, not by a registry.
- Rules are read in every session unless their front matter ties them to paths: `session-load`
  measures what that costs (`forjen check`) and can hold its growth.
- Saved packs carry commands and their proofs only: no limits, exceptions, paths or environment. They
  stay on the machine; there is no registry.
- A command proposed by a pack is still only a proposal: it needs review, consent and its proof.

To use one, name it: `forjen init --pack NAME` (recorded under `[harness] packs` and, with its hash, in
the lock). From then on its stacks take part in discovery, and its remedies and guides are what
`forjen explain` and `forjen guide` print first. `forjen doctor` says when a local pack is no longer the
one the lock recorded. Local packs cannot add languages: a language needs a grammar compiled into the
binary.

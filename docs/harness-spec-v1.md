# Organizational harness, specification v1

What an organization's harness is, file by file, and what each `forjen harness` command may do with it.
The format of every document is in [contracts.md](contracts.md); the way to start is the
[guide](first-organizational-harness.md). All examples are synthetic.

FORJEN installs a harness in one repository and distributes packs to a list of repositories. This
specification names what sits above both, and adds only what they cannot be: three documents
(`harness`, `harness-discovery`, `harness-report`) and a namespace for the state of each organization.
`fleet.toml` stays the list of repositories, `pack.toml` the pack, `forjen.toml` the repository's policy.

## Three levels

| Level | What it is | Where its files are |
| --- | --- | --- |
| **Repository** | one git repository with its own policy and agent files | `forjen.toml`, `forjen.lock`, `AGENTS.md`, `CLAUDE.md`, `.claude/`, `.agents/`, `.codex/` ([harness.md](harness.md)) |
| **Workspace** | a directory that holds many repositories, on one machine | no file of its own: `forjen harness discover ROOT` reads it and writes nothing |
| **Organization** | the repositories that share engineering knowledge, and the knowledge | the harness root: a directory, usually a repository of its own |

A workspace is only where repositories happen to be. The organization is what is written down: which
repositories belong to it (`fleet.toml`) and what its agents should know (the pack).

## The files of an organizational harness

`forjen harness init DIR --org NAME` writes them. A file that is already there is kept, never overwritten.

| File | Written by | What |
| --- | --- | --- |
| `harness.toml` | `init`; a person; `resolve` | the organization: `org`, `[integrations]`, `[policy]`, `[[resolution]]` |
| `fleet.toml` | `init`; `import`; `update` (a moved path) | the repositories: `[[repo]] path`, `id`, `product`, `team`, `adopt`, `tags` |
| `packs/<org>/pack.toml` | `init`; a person | the organization's pack: its name is the organization's |
| `packs/<org>/skills/<n>/SKILL.md`, `rules/<n>.md`, `commands/<n>.md` | `import`; a person | the shared knowledge; `consumers` in the pack says which repositories get each item |
| `README.md` | `init` | what the directory is |
| `harness.lock` | `init`, `import`, `update` | what FORJEN wrote here, with a hash of each file and `template = 1` |
| integration files (opt-in) | `init --with` | see below |

### `harness.toml`

```toml
schema = 1
org = "acme"                  # [a-z0-9-]{1,40}; names a directory under $FORJEN_HOME/orgs/

[integrations]                # each is opt-in and false unless written
github = true
gitlab = false
claude = true
codex  = false
rein   = false

[policy]                      # what every profile of the fleet must agree with
mode   = "versioned"          # the only mode a profile may use
agents = ["claude", "codex"]  # the only agents a profile may list
packs  = ["acme"]             # packs every profile must list
hooks  = false                # no profile may install FORJEN's agent hooks; adopted profiles say hooks = false

[[resolution]]
conflict = "skill:review"     # the stable id of the conflict
choose   = "take=billing"     # take=<repo>, skip or rename=<name>
reason   = "billing's review is the maintained one"
```

An unknown key is refused. A conflict decided twice is refused.

### `fleet.toml`

The list FORJEN already had, with four optional fields in each `[[repo]]` (`schema` stays 1):

| Field | Meaning |
| --- | --- |
| `id` | the repository's identity, `git:<sha>`; what finds it after a move |
| `product`, `team` | labels kept for whoever reads the fleet; FORJEN does not interpret them |
| `adopt` | `"local"` or `"versioned"`: the mode in which `update` may run `forjen init` there. Without it a repository is never adopted |

A profile gains one optional field, `org` in `[harness]`, which names the organization that repository
belongs to.

### Integrations

Opt-in, written only in the harness root, never containing a secret, never editing a CI file a person owns:

| Key | File | What it does |
| --- | --- | --- |
| `github` | `.github/workflows/forjen-harness.yml` | runs `forjen harness validate` with read-only permissions |
| `gitlab` | `.gitlab-ci.yml` | the same job for GitLab CI |
| `claude` | `.claude/skills/forjen-harness/SKILL.md` | a thin skill that calls `forjen guide harness` |
| `codex` | `.agents/skills/forjen-harness/SKILL.md` | the same skill for Codex |
| `rein` | `flow.config.json` | a REIN gate whose certifier is `forjen verify` |

The workflow pins a FORJEN release (`FORJEN_VERSION`) and the SHA-256 of its archive (`FORJEN_SHA256`, filled in by
a person; empty, the job fails). It downloads that archive directly and runs no downloaded script. It needs a
release that has `forjen harness` (not 0.4.1). The person reviews and changes the pins.

## Identity

A repository's identity is `git:<root commit sha>`: the parentless commit reachable from `HEAD`; when
there are several, the smallest sha. It is the same from every clone, every linked worktree and every
folder name, so a rename or a move does not change it.

- A repository without commits has no identity. Discovery reports it `unable` and never guesses one.
- Two repositories with one identity are the same project twice: the conflict `identity:<id>`.
- Identity is computed by running git (`rev-parse`, `rev-list`), not read as text. The runs are hardened:
  hooks and the file-system monitor are off, there is no lazy fetch of missing objects, no prompt and no
  optional lock. It is not a secret and not a proof of origin: someone who rewrites history changes it.
- Forks and copies that share history share an identity; `resolve` offers only `take=<repo>` or `skip`
  for the conflict.
- A repository's identity can change after an unrelated history is merged into it: the smallest root sha
  may become another one. Re-import, and review what moved.
- The harness root must be the top level of its git repository; a root in a subdirectory is refused.
- A repository whose profile names an organization is handled by `fleet` and `lab` only when that
  organization is the active one.
- Consumers written by `import` are each repository's identity (`git:<sha>`) and its folder name: the
  identity keeps delivery through a rename, the name through a shallow clone, which has no identity.
- In local mode a tracked file is never adopted.

## Classes

Discovery gives every agent file exactly one class:

| Class | What | May move into the organization's pack |
| --- | --- | --- |
| `forjen-owned` | written by FORJEN (in the repository's lock, or under a `forjen-` name) | no: FORJEN rewrites it |
| `portable` | a skill, rule or command that holds no credential and names no path of its own repository | **yes, the only class that can** |
| `repo-specific` | instruction files and items that describe this repository (`AGENTS.md`, a rule whose `paths` names its files) | no |
| `adapter` | hooks, MCP and settings files, scripts and executables | never imported: they run code |
| `secret-bearing` | a file that holds a credential-shaped value | refused by path and line; the value is never shown |

Classification reads text and never runs a file. A symbolic link is not a file here.

## Conflicts

A conflict has a stable id, and only a `[[resolution]]` in `harness.toml` decides it:

| Id | Raised when |
| --- | --- |
| `skill:<n>`, `rule:<n>`, `command:<n>` | two repositories hold one name with different content |
| `identity:<id>` | two repositories have the same identity |
| `policy:<repo>:<what>` | a repository's profile contradicts `[policy]`: `what` is `mode`, `agents`, `packs` or `hooks` |
| `policy:<repo>:org` | a repository's profile names no organization; no decision settles it (`resolve` refuses it): add `org = "<org>"` under `[harness]` in its `forjen.toml` |

An unresolved conflict blocks only the item it names. `forjen harness resolve ID CHOICE` records the
decision (`take=<repo>`, `skip`, `rename=<name>`); `import` then completes it. A policy conflict is
never "fixed": the profile stays the repository's, and a person decides.

## Namespaces

The active organization comes from, in order, `FORJEN_ORG`, the current repository's profile
`[harness] org`, and the harness root's `harness.toml`. Sources that name different organizations are
**exit 126**: nothing is read or written.

| State | No organization | Organization `acme` |
| --- | --- | --- |
| local packs, pack history | `$FORJEN_HOME/packs/` | `$FORJEN_HOME/orgs/acme/packs/` |
| approvals (`forjen trust`) and their journal | `$FORJEN_HOME/trust.json`, `approvals.jsonl` | `$FORJEN_HOME/orgs/acme/trust.json`, `approvals.jsonl` |
| lab data | `$FORJEN_HOME/lab/` | `$FORJEN_HOME/orgs/acme/lab/` |
| repository inventories (`repo-inventory`) | none: not recorded | `$FORJEN_HOME/orgs/acme/inventory/` |

With no organization set, the paths are those of 0.4.1, unchanged. Nothing is read from or copied to
another namespace implicitly. This keeps two organizations' packs, approvals and lab data apart on one
machine; it is not a security boundary against the user of that machine.

**Moving an existing global lab into an organization.** A machine's lab in the global namespace holds the
sessions of every repository it has seen, the organization's and others'. Importing it whole would put
other repositories' sessions into the organization's namespace. Select by repository instead: for each
repository of the fleet, `forjen lab export --repo NAME --out NAME.jsonl`, then, with the organization active,
`FORJEN_ORG=acme forjen lab import NAME.jsonl`. The global lab is left as it is.

## The lifecycle

```
init ─▶ discover ─▶ import ─▶ (resolve) ─▶ validate ─▶ plan ─▶ update ─▶ status
```

| Command | Writes | What it does |
| --- | --- | --- |
| `forjen harness init DIR --org NAME` | the harness root | scaffolds the files above. `--with` adds integrations; `--dry-run`, `--yes` |
| `forjen harness discover ROOT` | nothing | the repositories under ROOT: identity, technologies, agent files and class, conflicts. Exit 0, 1 for a conflict, 126 when a repository could not be judged |
| `forjen harness checkouts [ROOT]` | nothing | every checkout git lists of each repository under ROOT (inside ROOT or not): branch or detached head, uncommitted paths, a directory git lists that is gone, its `forjen.lock` against the main checkout's, the `rein ship` change that owns it, the runs this machine saw in it in 30 days (`checkout-report`). It runs only git, read-only and without locks, and never creates, moves, cleans or removes a worktree. Exit 0, 126 when a repository could not be judged |
| `forjen harness inventory [ROOT]` | nothing | what each repository under ROOT is made of: stacks, package managers, workspaces, tasks and their tools, test suites, CI, services, policy files, each with its sources and their sha256; `resolved`, `unknown` (with its remedy) or `discovered`, `verified` from this machine's ledger; `new`, `changed` or `unchanged` against the last recorded version. `--history REPO` lists the versions; `--tasks --json` prints how each task was read (`inventory-tasks`: shape, dynamic, declared programs, suite identities). Exit 0, 126 when a repository could not be judged |
| `forjen harness import ROOT` | the harness root | adds each repository to `fleet.toml` and copies the `portable` items into the pack. The repositories are not written to |
| `forjen harness resolve ID CHOICE` | `harness.toml` | records a decision about a conflict, with `--reason` |
| `forjen harness validate` | nothing | whether the harness agrees with itself. Exit 1 for an unresolved conflict, a profile that contradicts `[policy]`, a pack item two packs give, a requires/excludes the tags contradict, a pack outside the organization's namespace or a credential in a pack; 126 when `harness.toml` cannot be read |
| `forjen harness plan` | nothing | each fleet repository and what `update` would change; a repository not at its path is looked for by `id` and reported `moved`; one with nothing at its path and no `id` found under the workspace roots is reported `absent` (`not on this machine`) and fails nothing, while a directory there with another identity, or several candidates, still does. Exit 0 current, 1 a change, 126 not judged |
| `forjen harness status` | nothing | the repositories by state and the conflicts waiting for a decision |
| `forjen harness update` | root and repositories | composes what exists: refresh of the templates `harness.lock` records (it creates none: that is `init`), `forjen pack add` of the organization's packs into its namespace (never one older than the installed version, nor one with the installed version and other contents), `forjen init` for a fleet entry with `adopt` and no profile, `forjen fleet apply` for repositories that lag, the new path of a moved repository in `fleet.toml`, and each found repository's inventory in the organization's namespace when its digest changed |

Each repository is updated in its own turn: one that fails is reported and the others go on (exit 1), and
a rerun converges. A pack source in `packs/` that is older than the installed pack of that name, or has the
same version and other contents, is not installed: it is reported as `kept` and counts as a part that was not
brought up to date (exit 1), and the repositories keep the installed pack. Going back is
`forjen pack rollback NAME`; a changed pack needs a new version. `update` never commits, pushes or fetches, and runs no script. `--worktrees` reaches
every working tree of each repository.

### Writes

Every write reuses the planner of `forjen init`: plan first, `--dry-run` stops there, `--yes` applies,
ownership is by hash, each file is written atomically and the change is journaled. In the harness root
the record of ownership is `harness.lock`. A file a person edited, or one that exists and is not owned,
is kept and reported. `update` refreshes only the template files `harness.lock` records, so a root `init`
never ran in (for instance one whose pack is built elsewhere and installed with `forjen pack add`) gets no
`packs/<org>/` scaffold and no `harness.lock` from it. `forjen rollback` in the harness root, or in a repository, undoes the last change.

### Discovery

Discovery reads and never runs: no script, hook, build or network. It does not follow symbolic links,
groups linked worktrees under their repository, reads to a bounded depth and number of directories, and
sorts its output, so the same tree gives the same bytes.

## What this version does not do

See [limitations.md](limitations.md#organizational-harness): no clone, fetch or push; no hosted service,
daemon or registry; macOS and Linux only (Windows through WSL2); a harness is distributed only to
repositories on this machine.

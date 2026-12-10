# Your first organizational harness

From an empty directory to a first `forjen harness update`, for repositories you are starting and for
repositories that already have agent files. The reference is [harness-spec-v1.md](harness-spec-v1.md).
Names here (`acme`, `billing`, `web`) are examples.

Every command that writes accepts `--dry-run`: read the plan before you apply it with `--yes`. Nothing
here clones, fetches, commits or pushes, and nothing runs a script of your repositories.

## 0. Before you start

- FORJEN installed, and your repositories checked out under one directory (`~/work`, below). FORJEN does
  not clone them.
- Each repository has at least one commit. One without commits has no identity and is reported `unable`.
- Choose the organization's name: 1 to 40 characters of `a-z`, `0-9` and `-`.

## 1. Create the harness (`init`)

```sh
forjen harness init ~/work/acme-harness --org acme --dry-run
forjen harness init ~/work/acme-harness --org acme --yes
cd ~/work/acme-harness
git init && git add . && git commit -m "Start the harness"   # your own commit: FORJEN never commits
```

This writes `harness.toml`, `fleet.toml`, `packs/acme/pack.toml`, `README.md` and `harness.lock`. Add
`--with github,claude` (or `gitlab`, `codex`, `rein`) for the opt-in files; see the notes below.

## 2a. A new set of repositories

You create the repositories, then list them.

1. Make each repository (`git init`, a first commit).
2. Find them and their identities:

   ```sh
   forjen harness discover ~/work
   ```

   Each repository is shown with its `git:<sha>` identity, its technologies and its agent files. Exit 0
   means all were read and nothing clashes.
3. Add them to the fleet:

   ```sh
   forjen harness import ~/work --dry-run
   forjen harness import ~/work --yes
   ```

4. Open `fleet.toml` and give each repository it should adopt an `adopt`: `"versioned"` (the profile and
   agent files are committed there) or `"local"` (nothing in its history changes). Without `adopt`,
   `update` never runs `forjen init` in that repository.
5. Write what every agent should know in `packs/acme/skills/<name>/SKILL.md` (or `rules/`, `commands/`)
   and say which repositories get it under `[skills.<name>]` in `pack.toml`.

## 2b. An existing set of repositories, with agent files of their own

`discover` classifies every agent file: `portable` skills, rules and commands can move into the
organization's pack; `adapter` files (hooks, MCP, settings, scripts), `repo-specific` files and
`secret-bearing` files never do.

```sh
forjen harness discover ~/work          # read-only; look at the classes and the conflicts
forjen harness import ~/work --dry-run  # what would be copied, and from which repositories
forjen harness import ~/work --yes
```

The repositories are not written to. If two of them hold a skill of one name with different content, the
item is left out and the conflict has an id:

```sh
forjen harness resolve skill:review take=billing --reason "billing's is maintained"
forjen harness import ~/work --yes       # completes what the decision unblocked
```

`take=<repo>`, `skip` and `rename=<name>` are the choices. A conflict blocks only the item it names. Two
clones of one project (`identity:<id>`) are decided the same way, or by removing one clone.

A file FORJEN refuses as `secret-bearing` is reported by path and line, never by value: remove the
credential from that repository and rotate it.

## 3. Check it (`validate`, `status`)

```sh
forjen harness validate
forjen harness status
```

`validate` exits 0 only when the harness agrees with itself. Fix what it names in the file it names;
do not delete a `[policy]` to get a pass.

## 4. See what would change (`plan`) and apply it (`update`)

```sh
forjen harness plan                # each repository: current, drift, moved or unable
forjen harness update --dry-run
forjen harness update --yes
```

`update` refreshes the template files `init` wrote in the harness root (it does not create new ones), installs the organization's pack into its namespace unless the source is older than the installed version or reuses its version for other contents (that is reported and exits 1; go back with `forjen pack rollback`), runs
`forjen init` in each fleet entry with an `adopt` that has no profile yet, and brings repositories that
lag behind up to date. A repository that fails is reported and the others go on (exit 1): fix it and
run `update` again; a rerun converges. Your own edits to a file FORJEN wrote are kept and reported. To
undo, run `forjen rollback` in the harness root or in the repository.

If a repository was moved or renamed, `plan` finds it by `id` and reports `moved`; `update` rewrites its
path in `fleet.toml`. Use `--root DIR` for a directory it was moved to that the fleet does not mention.

Review and commit what changed in each repository yourself.

## Two organizations on one machine

The organization is `FORJEN_ORG`, else the repository's `[harness] org`, else the harness root's. Its
packs, approvals and lab data live in `$FORJEN_HOME/orgs/<org>/`, apart from every other organization's.
Two sources naming different organizations stop the command with exit 126 rather than choose.

To bring the sessions of an existing global lab into an organization, export them by repository and import
them with the organization active, once for each repository of the fleet (the global lab is left as it is):

```sh
forjen lab export --repo web --out web.jsonl
FORJEN_ORG=acme forjen lab import web.jsonl
```

## Notes by host

**GitHub.** `--with github` writes `.github/workflows/forjen-harness.yml`: it runs
`forjen harness validate` with `contents: read` and no secret. It needs a FORJEN release that has `forjen harness` (the release after 0.4.1; 0.4.1 has no
`harness validate`). It downloads the release archive for `FORJEN_VERSION` and checks it against
`FORJEN_SHA256`, which you fill in from that release's `.sha256` file: while it is empty the job fails.
Review the release and change the pin yourself. The job runs `forjen harness validate --harness-only`: it validates the
harness repository (manifest, packs, fleet ids, conflicts), not the others, so it passes in a checkout that
holds the harness root alone.

**GitLab.** `--with gitlab` writes `.gitlab-ci.yml` with the same job. If you already have a
`.gitlab-ci.yml`, FORJEN keeps yours and reports it: add the job by hand. The job uses no token; fill in its `FORJEN_VERSION`, `FORJEN_SHA256` and pin `FORJEN_IMAGE` to a digest.

**WSL2.** Windows itself is not supported; use a WSL2 distribution and keep both the harness and the
repositories in the Linux file system (`~/work`), not under `/mnt/c`: git and file hashing are far
slower there, and file modes and symbolic links do not behave as on Linux. Run `forjen` and `git` from
the same side of that boundary. Paths in `fleet.toml` are relative to the file and use `/`.

## When something is not what you expect

- `forjen harness discover ROOT` exit 126: a repository could not be judged (no commits, unreadable).
  It is named with the reason.
- Exit 1 from `plan`: a change or a move is waiting; it is not a failure.
- `forjen explain` and `forjen guide harness` print the rules and the guide that ship with your FORJEN.

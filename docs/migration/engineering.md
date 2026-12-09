# Moving an engineering repository's harness tools to FORJEN

This is the plan for PROXIMA Engineering, written so that it applies to any repository that distributes
skills and rules to others with scripts of its own. It moves **responsibilities**, not code: each Python
tool is replaced by a FORJEN command that already does the job for every repository, and Engineering
keeps what is its own.

> **Gate.** Nothing here starts before the current adoption (phase 4) is closed. Until then, no profile,
> lock, hook or installed version of a consumer changes. Every step below is reversible on its own and
> is checked before the next one starts.

## What moves, and where to

| Engineering today | FORJEN | Notes |
| --- | --- | --- |
| `policy/capabilities.json`, kinds `skill`, `rules`, `command` (`capabilities.py`) | A pack's source directory: `pack.toml` entries `[skills.<name>]`, `[rules.<name>]`, `[commands.<name>]` | `consumers` → `consumers`; `requires_tags` → `requires`; `excludes_tags` → `excludes`; `status` (`active`, `under-review`, `retired`) the same; `owner`, `decision` the same. A contradiction is an error in both. |
| `budgets` (`rules_bytes_per_session`, `skill_description_chars_per_session`) | `[budgets] rules_bytes`, `description_chars` | Judged per repository by `forjen pack lint --repo R --tags …` and by `lab evaluate`. |
| `skills/<tag>/<name>/` | `skills/<name>/` with the files beside `SKILL.md` | Skill names are unique across the tag folders today; the tag moves into the entry's `consumers`. |
| `rules/<tag>/<file>.md` | `rules/<tag>-<file>.md` (`rules/all-10-branching.md` for `_all`) with `[rules.<tag>-<file>] consumers = ["<tag>"]` | The tag folder's `excludes_tags` goes on each of its rules. |
| `commands/<name>.md` | `commands/<name>.md` | Written to `.claude/commands/`. |
| `catalog.txt` (`repo:tags`) | `fleet.toml` (`[[repo]] path, tags, packs`) and each repository's `[harness] tags` | The profile decides in its repository; the fleet reports where a profile disagrees. |
| `harness-sync.py` with `harness_lock.py`, `harness_projection.py`, `harness-fingerprint.sh`, `sync-skills.sh`, `sync-rules.sh` | `forjen init` / `update [--worktrees]` (plan, ownership by hash, `forjen.lock`, journal, `forjen rollback`), `forjen fleet status` (`--check` of every repository) and `fleet apply` | A file a person edited is kept and reported, as harness-sync does. |
| Pack versions and going back | `forjen pack history` / `forjen pack rollback [--to V]` | A pack cannot change under the same version. |
| `harness-lint.py` | `forjen pack lint` (name equals directory, description length, pointers into a skill's own files, secrets, budgets for a repository's tags, near duplicates) | `AGENTS.md` size and the load of a session stay with `forjen check` (`session-load`). |
| `log-skill-use.py` (hook) | Not needed: `forjen lab ingest` reads the agents' transcripts | During the transition its log is read with `--skill-log ~/.local/state/proxima/skill-usage.jsonl`. |
| `skill-usage.py`, `agent-usage.py`, `bench/agent-sessions.py` | `forjen lab analyze` | Models, tokens, skills, sessions, with findings marked measured or association. |
| `ci-runs.py`, `forjen_github_runs.py` | `forjen runs observe` (already in 0.3) | CI runs in the ledger reach `lab analyze` with the local runs. |
| `bench-lab.py`, `bench/ab.py` | `forjen lab evaluate --answers DIR` | Paired comparison, bootstrap interval (4000, seed 7), sign test, as the bench does. |
| `bench-capabilities.py` | Suites: `trigger` cases (which description an agent picks) and `document` cases | Kept outside the pack: `forjen lab suite FILE --pack engineering`. |
| `execution_*.py`, `heavy-slot.py`, `heavy_verbs.py`, `legacy_engine_bridge.py` | The engine (`forjen run`, `runs`, `resource`, `engine maintain`) | Moved in the first extraction; what is left is adoption glue that phase 4 closes. |

## What stays in Engineering

- **Policy and knowledge**: `DECISIONS.md`, the texts of skills, rules and commands (now in the pack's
  source directory), the suites of cases, `policy/*.json` that FORJEN does not read (quality, tracking,
  integration queue), the fleet manifest.
- **Configuration**: the profiles of its own repository, the pinned FORJEN version, the machine's engine
  settings.
- **Adapters**: hooks that run code, MCP servers and their installers, plugins, tools, workflows, the
  integration queue, Linear, browser and observability tooling. FORJEN packs carry data and never run
  anything; those capabilities keep their entries in `capabilities.json` (kinds `hook`, `mcp`, `tool`,
  `plugin`, `workflow`) and their own installers.
- **The registry's own metadata**: `validation`, `notes`, `previous_source`, `generator`, `match`, and
  the two `placement: local` entries stay in `capabilities.json`, which keeps describing everything
  Engineering owns; for skills, rules and commands it points to the pack. Three fields move into the
  pack's entries because FORJEN acts on them: `origin` (a `vendored` or `third-party` skill is never
  rewritten or merged by the lab, only retired), `used_by` (an item an active item uses is not retired)
  and `critical` (never proposed for retirement, and never retired).

## Checked against Engineering's registry

The table above was checked by converting Engineering's registry, read only, at commit `db1ed340`, with
a throwaway converter that applies it, and running FORJEN on the result. Nothing in Engineering was
changed. What was found:

- **146 capabilities.** 92 skill entries become 90 skills (two retired entries share a name with
  another, and one name is both retired and active: the active one is kept), 16 rule folders become 25
  rule files, and 1 command. 34 entries are adapters and stay with Engineering: 15 hooks, 9 MCP servers,
  7 tools, 2 plugins, 1 workflow.
- **`forjen pack add` refuses the pack and names every file it refuses**, which is what a pack is
  for: it carries data, read and shown to an agent, and nothing hidden or run.
  - `design-taste-frontend`: 151 images (`jpg`, `png`, `webp`). A pack carries text.
  - `impeccable`: one executable file. A pack never runs anything.
  - `break-ui`: a zero-width joiner inside an emoji (`CATALOG.md`, line 26).
  - `improve-animations`: four zero-width spaces before code fences (`PLAN-TEMPLATE.md`).
  These four stay with Engineering's installer, or a person removes what FORJEN refuses (for the last
  two the characters carry no meaning). Relaxing the check for invisible characters is not offered: it
  is the protection against instructions a reviewer cannot see. That decision is a person's, recorded in
  `DECISIONS.md`.
- **Without those four, the pack is added: 181 files.** `forjen pack lint` passes for each of the 21
  repositories of `catalog.txt` with their tags. The budgets hold: the most rules a repository receives is
  19,998 of 20,000 bytes (`proxima-admin`, at the limit), the most descriptions 13,525 of 15,000
  characters.
- **The lint was calibrated on it.** Two checks reported what was not wrong: a pointer to `scripts/x`
  in a skill that has no `scripts/` of its own is the repository's, not a missing file of the skill
  (more than 40 per repository before); and prose that names a secret (`token: lib/tokens.css`,
  `Authorization: Bearer $TOKEN`) is now a warning. After the independent review a doubt became a
  credential (only a value that plainly refers to something else is prose); rechecked on the same
  registry, no line is an error, and twelve warnings per repository remain, each a reference or a sentence.

What the converter must do, as checked: skip retired items' files (a retired entry has none), keep the
active entry when names repeat, expand each rule folder into `rules/<tag>-<file>.md` with the folder's
`consumers` and `excludes` on each rule, carry `origin`, `used_by` and `critical`, and leave every kind
but `skill`, `rules` and `command` in the registry.

## Steps

Each step names how it is checked and how it is undone.

### 0. Prerequisites

- Phase 4 closed. FORJEN 0.4.0 (the release that contains this change), installed on the machines and
  **pinned in CI first**. FORJEN 0.3.0 refuses a profile with `[harness] tags` and a pack with entries it
  does not know: raising the pin before any profile gains tags is what keeps CI from failing.
- A person decides, in `DECISIONS.md`, what happens to the four skills FORJEN refuses (above).
- Undo: lower the pin. Nothing else has changed yet.

### 1. The pack, in shadow

- In a branch of Engineering, build `packs/engineering/` from the registry (a converter owned by
  Engineering, applying the table above; run once, then the pack is maintained by hand). Retired entries
  stay as `status = "retired"` without files; `under-review` ones keep their files and are not
  distributed.
- Check: `forjen pack lint packs/engineering --repo <r> --tags <tags> --strict` for every line of
  `catalog.txt`, and for each repository the files `forjen pack lint --json` selects (`selected`) are the
  files `harness-sync.py` projects for it. No difference is accepted; each one is a mistake in the converter or
  in the registry.
- Undo: delete the branch.

### 2. The lab, observing

- `forjen lab ingest --skill-log ~/.local/state/proxima/skill-usage.jsonl` and `forjen lab analyze` on the
  machines where agents work. Suites for the skills that matter most, from `bench-capabilities.py`'s
  cases.
- Nothing is proposed or published in this step; the reports are compared with `skill-usage.py` and
  `agent-usage.py` for the same window.
- Undo: delete `$FORJEN_HOME/lab/`. Nothing else was written.

### 3. One repository

- `forjen pack add packs/engineering`; in one low-risk repository, `[harness] packs = ["core",
  "engineering"]` and its `tags`; `harness-sync.py` stops managing that repository; `forjen update
  --worktrees`. Files with the same content are adopted by hash, not rewritten.
- Check: `forjen fleet status` says `current` for it; its agents list the same skills and rules as
  before; `forjen verify` passes.
- Undo: `forjen rollback` in the repository (the journal of the update), remove `engineering` from its
  profile and its tags, and let `harness-sync.py` manage it again. The files are the same, so nothing
  moves.

### 4. The fleet

- `fleet.toml` from `catalog.txt`; repositories move in small groups; `forjen fleet status` runs in
  Engineering's CI (exit `1` on drift, `126` when a repository cannot be read).
- A change to a skill is a new version of the pack: `forjen pack add`, then `forjen fleet apply`. Each
  version is kept read-only and checked before it is reused; a version number is never given to other
  contents, and a pack is replaced whole or not at all. `fleet apply` updates each repository in its own
  turn (the lock `forjen update` takes there), so two machines or agents updating one repository wait for
  each other.
- Undo: `forjen pack rollback engineering [--to V]`, then `forjen fleet apply`; per repository as in
  step 3.

### 5. Proposals

- `forjen lab opportunities --pack engineering`, `propose`, `evaluate`, `review` by a person, `publish
  --to packs/engineering`, and the change goes through review in Engineering like any other commit
  before `pack add`.
- A skill created this way goes only to the repositories named with `--consumers`, never to every
  repository; retiring one leaves its entry as `retired`, so the fleet removes it from each repository
  on the next `fleet apply`.
- Optional: SkillOpt-Sleep as the `modify` extension, with `max_tokens = 0` and the `handoff` backend: it
  calls no model, writes its prompts, and `forjen lab extend … --resume DIR` goes on once someone has
  answered them.
- Undo: revert the commit in Engineering, or `forjen pack rollback`.

### 6. Retiring the scripts

- After four weeks of step 4 with no drift and no difference between the lab's reports and the scripts':
  remove `harness-sync.py`, `harness-lint.py`, the distribution parts of `capabilities.py`,
  `skill-usage.py`, `agent-usage.py`, `bench-lab.py`, and the `log-skill-use.py` hook (a hook change is
  itself distributed and undone like a pack version).
- Undo: restore them from git; the pack and the profiles do not depend on them.

## Rolling back the binary

A FORJEN older than this change reads none of the new fields. To go back to it: remove `[harness] tags`
from the profiles (the fleet manifest names every repository that has them), put back a pack without distribution entries
(`forjen pack rollback`), then lower the pin. The lab's store is ignored by older versions.

## Pending, on Engineering's side

- The converter from `capabilities.json` and the tag folders to `packs/engineering/` (step 1), following
  the rules checked above.
- The decision on the four skills FORJEN refuses.
- Suites written from `bench-capabilities.py`'s cases, reviewed by a person (step 2).
- Removing the scripts (step 6), and the decision record for each step in `DECISIONS.md`.

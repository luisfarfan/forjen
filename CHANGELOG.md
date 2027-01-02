# Changelog

All notable changes are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com)
and versions follow [Semantic Versioning](https://semver.org). Before 1.0, minor versions may change
behaviour; the `schema` number of each document is the compatibility contract.

## [Unreleased]

### Changed

- **FORJEN Desktop 0.13.0: *Where time goes* replaces *Verification*, *Performance* and *Bottlenecks*.** One screen names the
  checks that take the most time, what is wrong with each in a word, where its fix stands and the one thing to do next,
  then how long each usually takes and how long its slow runs take. Waiting for a turn speaks up when it is as big as
  the biggest checks or at least half of what its own check ran, and gives both figures. What the three screens showed
  is folded below, in the same plain words, and read when opened; comparing one experiment file is in *Experiments*.
  The Overview says the same sentences, and search still finds the screen by the old names.
- **FORJEN Desktop 0.13.0: *Delivery* says its measures in plain words**: time to reach the main branch, changes landed,
  changes undone; "half under 10 hours, nine in ten under 32" instead of p50 and p90.
- **FORJEN Desktop 0.13.0: the briefs of *Skills* prove a change is needed before writing it.** The agent first checks the
  command that answers the cases; it shows the cases with the minimum of calls, so that one answer reviews them and
  sets the limit; then it answers them with today's text, and stops if they already pass. Those answers are the
  evaluation's baseline, so they are asked once. The brief also says how to write a question that does not give the
  answer away and a check that wording alone does not decide, and that `lab suite` replaces the cases a skill had.

### Fixed

- **FORJEN Desktop 0.13.1: another machine is read when macOS opens the app.** An app opened from the Dock, Finder or at login
  gets only the system's folders in its `PATH`, so FORJEN did not find the program that reaches the machine and the
  app said the machine did not answer. What the app runs now also looks in the usual folders of a person's programs
  (`~/.local/bin`, `~/.cargo/bin`, `~/.orbstack/bin`, Homebrew's, `/usr/local/bin`), after the ones it was given.
- **FORJEN Desktop 0.13.1: a machine that could not be read is no longer said not to answer.** Overview and *Machines* say
  that FORJEN could not read it and show FORJEN's own sentence, and *Machines* says where the command that reaches it
  is written.
- **FORJEN Desktop 0.13.1: the links of Overview's cards stay inside their card.** In Spanish, in the narrowest window, the one of
  *Where time goes* ran past the edge, and repeated the card's title. Both cards now say *See all*, the title wraps when
  there is no room, and the visual suite fails on any control drawn past the edge of its card.
- **FORJEN Desktop 0.12.1: the briefs of *Skills* say where to evaluate.** `lab evaluate` counts the descriptions each
  repository of the fleet receives, and finds the fleet in the harness above the folder it runs in; from another
  one it counts the whole pack and `budget` may fail for nothing. The brief names the organization's harness (or how
  to recognise it) and says that such a failure is no reason to shorten a skill.
- **FORJEN Desktop 0.12.1: long titles wrap in their card.** The summary of a proposal ran past the edge of the window and took
  the state, the kind and the ID with it. So did a finding of the lab, a change, a pipeline and an experiment.
- **FORJEN Desktop 0.12.1: *Skill proposals* judges and reviews from the harness.** The commands to evaluate, review and publish an
  organization's proposal go to its harness first, and *Open a terminal* opens it there: from another folder the
  evaluation counted the whole pack, and FORJEN refused the review of one made in the harness. Where Settings names no
  harness, the screen says which folder to use; evaluating with no organization says what "no fleet found" means.
- **FORJEN Desktop 0.12.1: two proposals of the same day are told apart.** A card showed the first ten characters of the ID, which are
  the date; it shows the date and the ending.

## [0.16.0] - 2027-01-01

### Changed

- **`lab evaluate` judges a proposal by what it changes.** Replayed cases need answers only for the skills the
  proposal changes (all those of a consolidation), not for every suite of the pack: an answer is given from its
  skill's text and the request alone, so the others cannot change. A document case that already fails today in a
  skill the proposal does not touch is said in the detail and no longer blocks. Everything else is as strict:
  requests (`trigger`) are still judged over the whole pack, and a skill without cases of its own no longer
  passes on the answers of another.
- **`lab evaluate` and new skills.** The cases kept for a skill the pack does not have (still a proposal, or retired)
  are said in the detail and no longer block every other proposal. In exchange, a proposal that creates a skill needs at least one replayed
  case of it: without one it cannot be judged (exit `126`), where form, text and requests used to be enough.
- **FORJEN Desktop 0.12.0: the briefs of *Skills* say how to prove a skill.** Test cases come before the text and a person
  reviews them; evaluating needs answers with and without the change, and a limit of calls agreed first; what cannot
  be judged is PARTIAL, and equal answers are no evidence of an improvement. They say who should receive a new
  skill, and ask which version counts when there are several. Choosing a candidate and writing it are two steps.

### Added

- **FORJEN Desktop 0.11.0: from what repeats to a skill.** *Skills* lists the opportunities in one card, two lines each: the
  steps that repeat, whether it is a new skill or a change to one, and in how many sessions, in which repositories
  and when it was last seen. Changes to a skill go first, then the most seen; five are shown and the rest on
  request. A button copies a complete brief for an agent: what was seen, the sessions to read, the exact commands and where to stop. There
  is one for each opportunity, one to improve any skill of a pack, and one to look for what a person asks again and
  again, which FORJEN does not keep. The desktop starts no agent, and approving stays with a person.

### Fixed

- **FORJEN Desktop 0.11.0**: *Skill proposals* reads the proposals of the organization chosen; it read this machine's, so an
  organization's never appeared. Its review commands are whole (`--approve` or `--reject`, with `--reason`): the one
  it gave before was refused. A new skill is no longer offered a draft that FORJEN refuses for lack of `--consumers`.
- **FORJEN Desktop 0.11.0**: a window that was closed comes back when the app is opened again. Closing it leaves
  the app running, as on any Mac, but opening it from the Dock or Finder showed nothing until it was quit.

## [0.15.0] - 2026-12-31

### Added

- **FORJEN Desktop 0.10.0**: the desktop speaks Spanish as well as English. *Settings › Language* follows
  the system or fixes one, and changes the window at once. What FORJEN itself prints (reasons, rule and check
  names, log lines, commands) stays as it is written.

### Changed

- **`lab live --follow` says something in under two seconds where it took eleven** (21 repositories, 149 working
  trees). Each repository's history is read once instead of asking git about each pair of commits, working trees
  are read side by side whatever repository they are of, and the first document no longer waits for what is
  uncommitted to be counted: until then `uncommitted` is `counting`, `certified` is left out where it depends on
  it, and the next document has both. Without `--follow` the one document has every count, as before. The schema does
  not change. In Desktop, Live says what is still being counted, and a first reading left before it ends is there
  on coming back. See [the evidence](docs/evidence/live-flow.md).
- **FORJEN Desktop 0.10.0**: Repositories answers which repositories need something and what. It joins
  Harness, Repositories, Packs & fleet, Certification, Code quality and Pipelines: the list first, the one
  chosen beside it with the command that settles what it needs, and its code, CI and setup as pages of it. The
  menu goes from 19 entries to 14, and its order no longer needs FORJEN's pillars to be known.
- **FORJEN Desktop 0.9.0** (released apart on `desktop-v0.9.0`; no change to FORJEN or to what the desktop
  sends): a run that failed opens on where it broke: the tests, the refused code
  or the last error its own tools name in its log, the lines around each, and a text to hand an agent. The rest
  is under *Technical details*. Logs are drawn without the codes that colour a terminal. In Live, what several
  sessions do alike (a branch of one name in several repositories, a repository only looked into) is one card.

## [0.14.1] - 2026-12-31

### Fixed

- **A command whose reader left was aborted.** `forjen runs list | head -1` ended by a signal (134, and a
  crash report on macOS), and `forjen run` with its own output closed could stop supervising. What is left
  to print is now dropped, on standard output and standard error: the command finishes, a run is recorded to
  its end, and the exit code is the one it would have had. See [commands](docs/commands.md).

- **In a queue several users share, one could move the log of another's run away.** Logs were kept in
  `logs/<2 hex>/`, and whoever needed such a directory first owned it and could rename what others kept in
  it. A shared queue now keeps each log directly in `logs/`, which is root's. The administrator has nothing
  to do: older logs are still read and retention removes them. FORJEN 0.14.0 and earlier on the same queue do
  not show the new logs, and what their retention leaves behind is removed by a newer one, once expired or
  older than the history. A user's own queue is unchanged. See [the engine](docs/engine.md).

## [0.14.0] - 2026-12-31

### Fixed

- **The lab kept some arguments inside the shape of a command**: a directory (`git add src`), a container
  (`docker exec NAME`), a branch, a repository after `git -C`, a script's own name, words of a message read
  as a program. A word is now kept only when it is a known program, one of its subcommands or a common word
  for a task; the rest is left out, and a program FORJEN does not know, an organization's own included, is
  `(script)`. What was kept before is cleaned when read, and in the file by the next `lab ingest` or
  `lab import`, with no session lost (`gates.jsonl`: `lab ingest --source rein`).
  `lab propose` refuses an entry of an older list that names what is no longer kept: list them again.

- **A check that could not be proven shows what the run with the planted failure printed.** When that run
  failed for another reason, `forjen verify` showed the end of the run that had passed, and nothing said what
  had failed.

### Changed

- **`lab opportunities` lists sequences worth a skill.** A `create` needs two steps that say what the work was:
  `git add`, `git commit`, `python3`, `cut` or a check are in any session and no longer fill the list. One
  procedure is listed once, not once per order or length, and what the limit of ten leaves out is counted (on
  stderr with `--json`; the document is unchanged).

- **FORJEN Desktop 0.8.0** (released apart on `desktop-v0.8.0`), redrawn on PRISM UI 0.5.0; no change to FORJEN
  or to what the desktop sends. A screen's name is said once, in the toolbar. Overview opens with what needs a person, as one list.
  Figures are a row on the page, pairs of label and value read together, and only what asks for something has
  colour. The organization, whose runs, the machine and the grouping of Performance are menus; the filters of Runs
  are segmented controls; the list of runs takes the whole window. A run opens on why it ended so. **Live** shows
  pieces of work instead of a graph of every node: what needs a person, what moves, what was left halfway and what
  was merged, each with its steps per repository and its story (`desktop/docs/live-board.md`). The marks of a run
  that waits or was stopped, which drew nothing in the application, are drawn. Counts are said as a person does
  ("1 run", "3 runs") and moments to the minute. A test draws every screen in each look and size and fails on cut, overlapping, unnamed or unreadable
  content.

## [0.13.0] - 2026-12-13

### Added

- **Live engineering flow.** `forjen lab live [DIR]... [--follow]` prints `live-flow`: the sessions of
  Claude Code and Codex and the agents they started, working trees and what was committed in each,
  candidates and their queue, verifications, and how far each change is integrated, released, deployed and
  served, joined by exact identifiers and read from records that exist anyway (no hook, no service, no
  model, no network). `forjen lab observe` keeps what a provider said (`delivery-observation`);
  `adapters/github-deliveries.sh`, `gitlab-deliveries.sh` and `served-revision.sh` write it. `[flow]` in
  `harness.toml` says what an organization's refs mean; **an older FORJEN refuses a `harness.toml` that has
  it**. Feature `live-flow`; decision `docs/decisions/0004-live-engineering-flow.md`.

- **FORJEN Desktop 0.7.0** (released apart on `desktop-v0.7.0`; needs FORJEN 0.13 for it): **Live**, under
  Engineering Flow, draws the live flow as a graph, a time line and a list for the organization, a repository or
  a session, with the path of what is selected and the evidence behind it. Drawn natively, no new dependency;
  replaced later by the live board, `desktop/docs/live-board.md`.

- **FORJEN Desktop 0.6.0** (released apart on `desktop-v0.6.0`), no change to FORJEN: an engineering
  control plane. The sidebar names all 18 screens under their pillars; the toolbar holds the screen, the
  organization and search; machines show once, in the status bar. Repositories, Code quality, Delivery and
  Pipelines open the repository with the most recent activity and say why. Skills, Performance and
  Bottlenecks are tables; Runs shows the organization's repositories, every organization on request;
  Certification copies each repository's `forjen trust` and `forjen verify` commands. Figures were traced to FORJEN's
  documents and fixed where they misled: skill use adds every version, packs are read as the organization,
  a selected-scope pass is PARTIAL, no recorded gate is "not on record" rather than 0, tokens are counted
  without cache reads, machine-wide figures say so. Settings shows what PRISM draws on the Mac and why the
  glass looks as it does: gpui-pre stays the backend (gpui-fast refracts in-window content but wakes 184
  times a second when idle; `desktop/docs/evidence.md`). PRISM UI 0.3.1.

### Changed

- **FORJEN Desktop 0.5.2** (released apart on `desktop-v0.5.2`), no change to FORJEN: FORJEN has its own
  identity. `brand/` holds the ratchet-F symbol, logotype, lockups, app icons (macOS, Windows, Linux),
  favicons and social previews with a short guide; the sidebar draws the symbol in place of a boxed "F", the
  macOS bundle carries the app icon (it had none) and the Linux archive carries hicolor icons with `Icon=`.

## [0.12.0] - 2026-12-11

Skill evolution on a real organization: `forjen-evolve` and `forjen guide evolve`; ingestion keeps the
sessions of removed worktrees (`lab ingest --recover`); `lab evaluate` counts the description budget per
receiving repository. Lab contracts gain optional fields (schema 1).

### Fixed

- `forjen lab ingest` no longer loses the sessions of a worktree removed before it was read. `forjen lab
  snapshot` records the session's place (organization, repository, `git:<root commit>`) as it starts, and
  ingestion places a session by that record wherever its directory went; the record names the
  organization of the repository's profile. Without a record, a session whose directory is gone is placed
  only by git: its own branch (never `main`, `develop` or another long-lived one) exists in exactly one
  repository of the organization's fleet, was created there shortly before the session started (not by
  cloning) and was written while it ran. A session another organization's lab recorded is never placed
  here. Anything else is left out, counted by reason, and not taken for processed; left out for want of a
  fleet, it is read again once there is one. `--recover` reads again the transcripts an earlier version
  took for processed. Sessions record `identity` and `placement`; inventories `place` (additive, schema 1):
  a binary older than 0.12.0 skips the sessions that carry them, as with earlier additive fields.
- `forjen lab evaluate` pins the fleet the budget was counted for (`fleet`): an evaluation judged from
  where another fleet, or none, is found is said to be stale instead of failing as edited. A receiving
  repository not on the machine, whose tags the fleet does not give, is counted for every skill.

- `forjen lab evaluate`: the **budget** check counts the descriptions each receiving repository of the
  fleet would carry (the selection `forjen pack lint` makes), not every skill of the pack, so a pack
  whose repositories are each under `description_chars` no longer fails every proposal. With no fleet it
  still counts the whole pack and says so.

### Added

- **FORJEN Desktop 0.5.1** (released apart on `desktop-v0.5.1`), no change to FORJEN: the window finds
  the organization by itself. With none named in Settings it asks `forjen harness status` of each project
  in the machine's run history (a worktree counts as its main checkout) and adopts every harness that
  names an organization, with its `experiments/` folder; what a person set is never overwritten, a list
  the person emptied stays empty, and with
  nothing found the sidebar offers to choose the harness folder. Every screen was rewritten in plain words:
  the Overview opens with "In short" (sentences built only from what was read) and a glossary of PASS,
  FAIL, BLOCKED, not on record, unknown, "≥" and observed; Packs & fleet shows one line per pack version
  with its repositories instead of one card per repository; Skills lists the skills used and names the
  ones not used in one line; Harness reads its workspace from the folder the harness sits in, with every
  repository in the page's own scroll; Certification explains once what "not on record" means and how a
  PASS is recorded; Verification Flow says how to read its columns. Each screen opens at its top.

- **`forjen-evolve` and `forjen guide evolve`**: a fourth native skill, installed like `forjen-start`,
  `forjen-improve` and `forjen-maintain` for Claude Code (`.claude/skills`) and Codex (`.agents/skills`)
  by `forjen init`, `forjen update` and `forjen harness update`. It walks the lab's cycle with the
  commands that already exist: where the organization, pack, sessions and extensions stand; findings that
  are defects of code or process kept apart from knowledge; `create`, `modify`, `consolidate` and
  `retire` judged against the sessions; suites kept apart with held-out cases; a candidate replayed blind
  by the agent itself, no extension or API needed; SkillOpt-Sleep (`handoff`) and SkillLens only when
  declared and worth it; the review and publication left to a person; distribution and `pack rollback`.
  No command, option, document or dependency is added. The AGENTS.md block names the guide, and
  `forjen-evolve` joins the names a pack may not take: a pack
  that carries a skill of that name is refused until it renames it. A test holds that every `forjen` command a shipped
  guide or skill names exists.
- **FORJEN Desktop 0.5.0** (released apart on `desktop-v0.5.0`), no change to FORJEN: the window is
  organized around the four pillars (Overview, Foundation, Assurance, Engineering Flow, Efficiency,
  Evolution, then Settings), each area's screens as tabs; the organization chosen is the context of every
  screen, shown in the sidebar. The Overview answers what needs attention and why, where verification
  time goes, what is proven or blocked and what improvements produced, each from its document and opening
  its detail, with no score. New: Assurance → Certification (`forjen certified` per repository of the
  harness: PASS, not on record, BLOCKED, kept apart), the tools a harness requires (`tools check`), the
  fleet of the chosen organization's harness, and the improvement loop with `forjen-improve`. Verification
  Flow says gates are unknown, not 0, when no planner's gates were recorded, and draws the process
  (organization → repository → plan → task → agent → worktree → commit → integration → CI → release →
  production) with how many
  changes each step is known in and FORJEN's reason where it is not; each change shows its tasks (agent,
  model, attempts, red gates). Foundation → Harness shows what each repository receives from the fleet
  and what an update would do; Repositories, Code quality, Delivery and Pipelines list the chosen
  organization's repositories ("This machine" lists the machine's projects); Code quality shows HEAD's
  certification. Experiments are grouped by where they stand, baseline, candidate and after side by side.
  `desktop/docs/coverage.md` and `desktop/docs/engine-gaps.md` map what is shown and what the engine does
  not offer yet.

### Fixed

- **FORJEN Desktop 0.5.1**: Repositories said "no run of it in the history read" for repositories whose
  runs happened in a worktree; a history project now also matches by name. The Overview's share of
  passed runs counts stopped runs. Saving Settings no longer drops an organization found meanwhile.
- **FORJEN Desktop 0.5.0**: the fleet report was refused when `fleet status` exited 126 (one repository
  could not be read), though its report says which; it is now shown with that repository's reason.
- **FORJEN Desktop 0.5.0**: the lab's organization-wide reads (`lab analyze`, `lab opportunities`,
  `lab flow`) are made as the organization chosen; before, they counted every organization's sessions
  and changes. An answer that arrives after the organization changed is dropped.
- **FORJEN Desktop 0.5.0**: a day the run history read does not cover is drawn as unknown in
  Performance, not as a quiet day; a model's invocations, never recorded, are no longer shown as 0; an
  experiment on memory shows megabytes, not a duration.

## [0.11.1] - 2026-12-10

A fix to `dead-pointer` for changes that move instruction files. No document, command or default
changes.

### Fixed

- `forjen verify`, rule `dead-pointer`: an instruction file the change moves (`git mv`, as git's rename
  detection finds it) is judged against the file it was. Before, every pointer to nothing it already
  had was reported `new` at its new path: an organization that moved 1,879 skills into a pack got 172
  such findings, each dead at the same text before the move. A pointer the moved file gains, or one whose
  target the change removed or renamed, is still reported. Git is asked about moves only when a pointer
  looks new.

## [0.11.0] - 2026-12-10

An organization declares what its adopted repositories carry, and a machine that holds only part of the
fleet updates it without failing. Two documents gain one optional value each, frozen in
`schemas/baseline/0.11.0/`: `[policy] hooks` in `harness.toml` and the `absent` state in the harness
report.

### Added

- `[policy] hooks = false` in `harness.toml`: `forjen harness update` adopts a fleet entry with a profile
  that says `hooks = false`, so no FORJEN hook reaches `.claude/settings*.json` or `.codex/hooks.json`
  (`--dry-run` says `hooks = false` in its `adopt` line), and `forjen harness validate` reports a profile
  with hooks on as a `policy:<repo>:hooks` conflict, as it does for `mode`, `agents` and `packs`. Existing
  profiles are not rewritten. Before, an organization that wanted no hooks had to seed every profile
  before adoption.

### Changed

- `forjen harness update|plan|status|validate`: a fleet entry with nothing at its `path` and no repository
  with its `id` under the workspace roots is reported `absent` (`not on this machine`; `update` says
  `skip`) and fails nothing; `status` counts it. Before, it failed the whole run (exit 1), so a machine
  holding part of an organization's fleet could not keep the rest in step. A directory at the path with
  another identity, a path or workspace root that cannot be read, or several candidates still fail; the
  entry's own packs are still validated.

## [0.10.0] - 2026-12-10

Native harness convergence: an organization's `forjen harness update` keeps the repositories it adopted
in step with `fleet.toml` on its own, so an adopter needs no script of its own to write their profiles.
No document changes shape: the 56 schemas are 0.9.0's, frozen again in `schemas/baseline/0.10.0/`.

### Fixed

- `forjen fleet status|apply` and `forjen harness update|plan`: a fleet entry that does not list `core`
  agrees with a profile that does. `init` always gives a profile FORJEN's own pack, so a repository
  `harness update` had just adopted with `packs = ["<org>"]` was reported as disagreeing with its own
  entry on every later run, and left to a person.
- `forjen harness update` installs exactly the pack files it judged, judged again with the packs' turn
  held. Before, it read the source again when it installed, and a run that waited for the turn while
  another installed a newer version put the older one over it; a source changed after the plan was
  installed unseen. Now the newer pack stays (`kept`, exit 1) and what was planned is what is installed.
- A pack entry whose `consumers` is a pattern (`"*"`, `"api-*"`) or blank is refused by `pack add`,
  `pack lint` and `harness update`, naming `_all`. Before, it was accepted and distributed nothing.

### Changed

- `forjen harness update` restates the `tags` and `packs` of a repository's local profile when its fleet
  entry says `adopt = "local"`, then brings it up to date (`--dry-run`: `profile <path>: tags … -> …`).
  Before, a change of tags in `fleet.toml` left that repository to a person forever. Only the profile
  FORJEN last wrote is restated, by the hash it records in `<git common dir>/forjen/profile.sha256`;
  one a person edited, or one the repository holds (`forjen.toml`), is still left. A pack this machine
  cannot use is said by the plan and leaves the profile as it was; a failed update puts it back.
  The record also names the commit of the harness checkout that wrote it: a checkout that does not
  contain that commit (an older working tree of the harness) changes no profile, and says so. A restate
  stopped at any point leaves a profile the record still names; a profile a person edits while the
  update waits is not recorded as FORJEN's.

## [0.9.0] - 2026-12-10

Evidence integrity: what the inventory, the lab and the engine say is read more strictly, and nothing
0.8.0 printed changes shape. New facts come in new documents. Additive over 0.8.0 by the released-contract
test; schemas frozen in `schemas/baseline/0.9.0/` (0.8.0's 54 plus `checkout-report` and `inventory-tasks`).

### Added

- `forjen harness checkouts [ROOT] [--json]` (`checkout-report`): every checkout git lists of each
  repository, inside ROOT or not (agents' and Orca's worktrees included). For each: its branch or
  detached head, uncommitted paths, a directory git lists that is gone, its `forjen.lock` against the
  main checkout's, the `rein ship` change that owns it, and the runs this machine saw in it in 30 days.
  Only git runs, read-only and without locks. No worktree is created, moved, cleaned or removed.
- `forjen harness inventory --tasks --json` (`inventory-tasks`): what each task is (`shell`, `alias`,
  `wrapper`, `command`, `pipeline`), whether a program it runs is known only when it runs (`dynamic`),
  the programs the repository's manifests declare, and each suite's `identity`. Variants of one suite
  (`test:e2e`, `test:e2e:headed`) share an identity. The text groups them.
- An experiment can require both sides to share `same = ["command", "machine", "requester"]`. Runs
  without a counterpart are left out and said in `confounders`.
- A `[[tool]]` of a stack may say `kind = "test"`: what runs it is a suite, and no check is proposed.
- Core stacks: `playwright` (a test runner) and its other commands, `cargo build|check|run|doc|bench`,
  `go build|run|…`.
- **FORJEN Desktop 0.4.0** (released apart on `desktop-v0.4.0`): Organization → Harness reads a
  workspace's checkouts and inventory, each when asked and gated on the schemas the binary lists; with a
  0.8.0 FORJEN the inventory still shows and the rest is said to be unavailable.

### Fixed

- The inventory read commands by splitting words, so `break`, `seq`, `echo`'s text, a quoted pattern, a
  case arm or a here-document were taken for tools. Commands are now split as the shell splits them,
  without running anything. The shell's builtins, the base system's utilities, version and help probes
  and modules of Python's standard library are never tools. A wrapper's command (`forjen run -- …`, a
  `$var` script) is read through. Tools the repository's manifests declare (package.json, pyproject.toml,
  requirements, mise.toml, `.tool-versions`) and executables it builds are not unknown. On a workspace of
  24 repositories: unknown tasks 135 → 66, distinct unknown tools 42 → 11, all of them programs no
  manifest can name. An organization's stacks resolve them.
- A `verified` inventory entry stopped counting once the tree had uncommitted changes: a pass before an
  edit is not one of the edited tree. The text says "passed here on this commit", never certified.
- A run waiting on a twin with the same `--key` reused its pass whatever tree the twin ran on. It now
  reuses it only on the same content: one commit and the same uncommitted snapshot.
- The lab's time: a run's wait (`queue_seconds`) ends when it is admitted, and its preparation is
  counted apart (`setup_seconds`). A run another system reported, never admitted, waited nothing
  FORJEN saw: 9 "given up" runs of a real ledger were such reports. A bottleneck says elapsed time
  beside summed time (on a real ledger, 200 h summed were 110 h elapsed) and how many commands share
  its name. A parent run is not counted beside its children.
- The flow report says how many of the planner's slots name the engine run they ran as, and how many of
  those are joined to a run of the ledger.
- `RepoInventory.truncated` was required on reading though left out when false, so an inventory did not
  read back.

### Changed

- Every repository's inventory reads differently (fewer unknown tools, manifests among its sources), so
  the first `harness update` after upgrading records a new version of each: expected once, then
  `Nothing to do` again.

## [0.8.0] - 2026-12-10

The engineering system as something to measure and improve: what each repository is made of
(`harness inventory`), where verification time goes (`lab bottlenecks`), experiments that keep their
record (`lab experiments`), and the Organization screen in Desktop. Additive over 0.7.2: new documents
and commands, no document, command or default changes.

### Added

- **FORJEN Desktop 0.2.0** (`desktop/`, released apart on `desktop-v0.2.0`): three screens on the 0.6.0
  documents. *Verification Flow* (`lab flow`): where the planner's gates go, with why each ran; the runs
  the engine supervised and CI reported counted apart and never added; proofs made again, "measured" only
  where FORJEN says so; each change traced link by link to the first that is not known. *Delivery* (`lab
  velocity`, per project): lead time, throughput, releases, change failure and recovery, verification and
  tokens per change, each with its basis; a measure FORJEN could not take is shown absent with its reason,
  never 0. *Pipelines* (`pipeline discover`, per project): pipelines, triggers, jobs and their order, steps
  by what they do, and every reference not resolved. A FORJEN before 0.6.0 is told, not guessed around.
- `forjen lab bottlenecks [--since-days N] [--experiments DIR] [--json]`: where verification time went, by
  repository and check, ranked by hours weighted by confidence, in five kinds (`slow`, `waiting`,
  `failing`, `flaky`, `repeated`), each with the runs behind it and the experiments already written for
  it. Cost and risk of a fix are said to be unmeasured. New document `bottleneck-report`.
- Experiments keep what they led to: `[record]` (status, owner repository, the bottleneck answered, the
  change, the decision, how to roll back) and `[after]` (the runs once adopted, read against the
  baseline). `forjen lab experiments DIR [--json]` reads a directory of them, worked or not. New
  document `perf-experiment-list`; the experiment file (`perf-experiment`) gains optional fields and the
  printed `perf-experiment-result` is unchanged.
- The `forjen-improve` skill and `forjen guide improve` cover the engineering system too: rank with
  `lab bottlenecks`, find the owner, write the experiment first, build the candidate in its own worktree,
  read it with `lab experiment`, propose it in the owner's repository and record the decision.
- **Scope change, approved by the owner** (a new kind of document, per the product constitution):
  `forjen harness inventory [ROOT] [--json] [--history REPO]` says what each repository is made of,
  derived from its own files: stacks, package managers, monorepo workspaces, tasks and the tools each
  runs, every test suite (several per repository, each from a tool a stack runs as a `test` command,
  never from a task's name), CI, declared services and policy files, with every file read and its
  sha256. Each task and suite is `resolved`, `unknown` (named, with its remedy: a stack of the
  organization's pack that declares the tool) or `discovered`, and `verified` when this machine's ledger
  holds a passed run of it. It reads only. `forjen harness update` records each repository's inventory
  (`repo-inventory`) in `$FORJEN_HOME/orgs/<org>/inventory/<identity>/` with an append-only
  `history.jsonl`, only when it changed; a rerun with nothing changed writes nothing. New documents
  `repo-inventory` and `inventory-report`, feature `repo-inventory`.
- **FORJEN Desktop 0.3.0** (released apart on `desktop-v0.3.0`): an *Organization* screen, one
  organization at a time with `FORJEN_ORG` set per request: its harness (repositories by state, conflicts,
  an update's plan and a workspace's discovery when asked), bottlenecks in FORJEN's order and the
  experiments of a folder with their record and verdict. Long lists are virtual or show 50 with the count
  of the rest.

### Fixed

- The engine's test of a held run no longer reads the process state, which on Linux can be `D` (waiting
  on a vfork) instead of `T`: it checks that a held run makes no progress and goes on once released. This
  test failed the first 0.7.2 release build on x86_64 Linux.

## [0.7.2] - 2026-12-09

Fixes to the life cycle of packs and of the binary, fleet commands about ten times faster, and the REIN
run id read under the name REIN writes. Additive over 0.7.1: no document, command or default changes.

### Changed

- `forjen harness plan|status|update`, `forjen fleet status|apply` and `forjen update` judge an installed
  pack once per process instead of once per repository and worktree, and the redactor compiles its fixed
  patterns once per process instead of once per file. On an organization of 20 repositories and 76
  working trees, `harness plan` went from about 70 s to about 6.5 s, with the same report byte for byte.

### Fixed

- `forjen self update` no longer removes version directories it did not install. 0.7.0 kept the current
  and previous version under the layout's root and removed every other one, including a version another
  installer had placed there (an organization that pins its own FORJEN in `<root>/<version>/forjen`).
  Each directory `self update` writes now carries a mark, and only marked ones are pruned. A version
  another installer put there is used only when it is byte for byte the binary just downloaded and
  checked; otherwise the update is refused and that directory is left as it is. Directories 0.7.0 and
  0.7.1 installed carry no mark and are no longer pruned.
- `forjen harness update` no longer installs again the pack contents a person went back from with
  `forjen pack rollback`. A source in `packs/` whose exact contents this machine's pack history last
  records as rolled back from is reported as `held` (not a failure, exit 0) and the installed pack stays;
  a new version of the source installs as before, and `forjen pack add <dir>` takes the held contents
  back on purpose. Before, the next `update` reinstalled the newer source and every repository followed.
- `forjen lab ingest --source rein` reads a check's run id from `runId`, the name REIN 3.2 gives the
  execution runner's id for a run. It read `forjenRun`, a name REIN never wrote, so no run of the engine
  was ever recognized in REIN's log.
- `forjen self rollback` goes back after an upgrade made with `scripts/install.sh`, which keeps every
  version but records no history: when `self/history.json` does not describe the version the link leads
  to, the newest older release (not a pre-release) kept beside it in the layout is the one restored.
  Before, it said there was nothing to roll back to.

## [0.7.1] - 2026-12-09

A fix to `lab velocity`. Additive over 0.7.0: no document, command or default changes.

### Changed

- `forjen harness plan|status|update`, `forjen fleet status|apply` and `forjen update` judge an installed
  pack once per process instead of once per repository and worktree, and the redactor compiles its fixed
  patterns once per process instead of once per file. On an organization of 20 repositories and 76
  working trees, `harness plan` went from about 70 s to about 6.5 s, with the same report byte for byte.

### Fixed

- `forjen lab velocity` no longer counts a commit made on the branch itself as a lead time of zero. git
  records when such a commit was made, not when it was pushed, so its lead time is not known: lead time is
  now measured on merges only, the commits left out are counted in its basis, and a branch with no merge in
  the window has no lead time (absent, with that reason). Throughput still counts them. Found adopting 0.6.0:
  on repositories that take direct commits, most changes measured 0 h.

## [0.7.0] - 2026-12-09

The binary's own life cycle (`forjen self`), the tools a harness requires (`[tools]`) and immutable,
attested releases. 0.7.0 is the first release to publish `SHA256SUMS` and a build
provenance attestation; releases before it are checked by their per-archive `.sha256` only. Additive over
0.6.0: every document keeps `schema = 1` and what 0.6.0 printed parses unchanged; 0.6.0 and earlier refuse
a profile with `[tools]`.

### Added

- **`forjen self check|update|rollback`**: the binary's own life cycle, apart from the files FORJEN manages
  (`forjen update`, `forjen harness update`). `check` asks GitHub for the latest release once (3 s, through
  `curl`) and caches the answer for an hour (`self-check` document, `"schema": "forjen.self-check.v1"`;
  exit 2 offline). `update` leaves Homebrew and cargo installations to their manager (prints its command,
  runs it with `--yes`); a standalone one (`<root>/<version>/forjen` behind a link) is downloaded, checked
  against `SHA256SUMS` (the per-archive `.sha256` of releases published without one) and, with `gh`, its
  attestation, tried with `--version` and linked in one rename. Refused (exit 3) while the engine has runs
  open. `rollback` links the previous version back. Feature `self-lifecycle`.
- **`[tools.<name>]` in `forjen.toml`** (`version`, `update = notify|pin|manual`, `install`): the tools a
  harness requires, judged by **`forjen tools check [--online] [--json]`** (`tools-report` document) and by
  `forjen doctor`. FORJEN names no tool and installs none. Feature `harness-tools`.
- `forjen doctor` reports how FORJEN is installed: version, method, path, the link and the previous version.
- Releases publish a combined `SHA256SUMS` and a build provenance attestation, and are never written twice
  (no `--clobber`). FORJEN Desktop is released apart on `desktop-v*` tags as
  `FORJEN-Desktop-<version>-aarch64-apple-darwin.app.zip`, ad hoc signed, not marked latest.
- `scripts/install.sh` installs into `~/.local/lib/forjen/<version>/forjen` with a link in `~/.local/bin`,
  takes the latest release when no tag is given, and verifies `SHA256SUMS` (and the attestation, with `gh`).

### Fixed

- `forjen harness update` refuses to install a pack source with no skill, rule or command over an installed
  pack that has some (a newer, emptied source), and `forjen update` refuses to remove the files of a pack
  the profile still lists when that pack resolves to no item: it names `forjen pack rollback`, or taking the
  pack out of `[harness] packs`.
- `forjen self update` and `scripts/install.sh` skip the attestation, with a note, when `gh` is installed but
  not signed in, instead of refusing the update (unless `FORJEN_REQUIRE_ATTESTATION=1`).

### Changed

- The `forjen-maintain` skill and `forjen guide maintain` tell the binary's update (`forjen self …`) from
  the harness's (`forjen update`, `forjen harness update`), and name `forjen doctor` and `forjen tools check`.

## [0.6.0] - 2026-12-09

The engineering flow (what CI declares, what verifying a change costs from plan to integration, and how
delivery goes) and `lab export --repo`. Additive over 0.5.0: no existing command, default or document
changes; every document keeps `schema = 1`, and `pipeline-map`, `lab-gate`, `lab-change`, `flow-report`
and `velocity-report` are new.

### Added

- **`forjen pipeline discover [DIR]… [--json]`**: GitHub Actions and GitLab CI (local includes,
  `extends`, `default`, `!reference`, `parallel:matrix`, `trigger`) and `mise`/`make`/`npm`/`just` tasks,
  read as untrusted text by a bounded YAML reader, into the `pipeline-map` document; every reference
  resolved or listed as unknown with its reason. Nothing is run or fetched.
- **`forjen lab ingest --source rein`**: REIN's gate logs and ship states, redacted (paths become digests;
  no reason, file list or argument is kept), within the ingest's budget, read once, and kept per
  organization. A local log is placed by the name REIN derives from its checkout's path.
- **`forjen lab flow`**: each check's executions by repository, tier and source, why each ran (first gate,
  again after red, after setup, after green), repeats proven on the same commit and tree or listed as
  candidates, each change traced plan → task → agent → worktree → commit → integration → CI → release →
  production with every link `known` or `unknown`, concurrency, and `--parallel N` scenarios of one full
  certification per integrated candidate. A shipped gate echoed in its tree's local log is counted once;
  engine and CI runs are counted apart and never added.
- **`forjen lab velocity`**: lead time, throughput, release frequency, change failure rate and recovery
  time from reverts of landed changes, verification minutes and tokens per change; absent with a reason
  when there is no evidence.
- Documents `pipeline-map`, `lab-gate`, `lab-change`, `flow-report`, `velocity-report`; features
  `pipeline-map` and `engineering-flow`. See [docs/engineering-flow.md](docs/engineering-flow.md) and the
  pilot in [docs/evidence/engineering-flow.md](docs/evidence/engineering-flow.md).
- **`forjen lab export --repo NAME`** (repeatable) exports only the sessions of the repositories named, matched
  exactly against a session's `repo`; with any `--repo`, sessions that name no repository are left out. stderr
  says how many the filter left out. It lets an existing global lab move into an organization's namespace one
  repository at a time. Without `--repo` nothing changes. Feature `lab-export-repo`.

### Fixed

- `forjen harness update` no longer downgrades an organization's pack. A source in `packs/` older than the
  installed version, or with the installed version and other contents, is reported and not installed, so the
  repositories keep the installed pack (going back is `forjen pack rollback`). It also no longer creates the
  `packs/<org>/` scaffold in a harness root `init` never ran in: it refreshes only the templates
  `harness.lock` records. Before, the second `update` in such a root installed the empty scaffold over the
  pack and removed its files from every repository.

- `forjen lab ingest --skill-log` with an organization active no longer creates sessions in the
  organization's lab for repositories that are not its own. A log line holds a repository's name, not its
  working directory, so a use now joins only a session the lab already keeps; the rest are left out and
  counted in the summary. With no organization active nothing changes.

## [0.5.0] - 2026-12-09

The organization's harness. Additive over 0.4.1: every document keeps `schema = 1`, every new field is
optional, and what 0.4.1 printed before parses unchanged. The reverse does not hold: 0.4.1 refuses the new
fields (`unknown field org` in a profile's `[harness]`; `adopt` and `id` in a fleet `[[repo]]`), so pin every
machine and CI that reads a committed `forjen.toml` or `fleet.toml` to the version that wrote it. The generated
CI needs the first release that has `forjen harness` (0.4.1 has no `harness validate`). With no organization
set, every path is the one of 0.4.1.

### Added

- **`forjen harness`**: `init`, `discover`, `import`, `resolve`, `validate`, `plan`, `status` and `update`
  (see [docs/harness-spec-v1.md](docs/harness-spec-v1.md) and
  [docs/first-organizational-harness.md](docs/first-organizational-harness.md)). They find the
  repositories of a workspace, give each an identity that survives a rename, adopt a legacy harness by
  moving only its `portable` knowledge into the organization's pack, and distribute it by composing
  `pack add`, `init` and `fleet apply`. Nothing is committed, pushed, fetched or run.
- **Identity** `git:<root commit sha>`; **five classes** (`forjen-owned`, `portable`, `repo-specific`,
  `adapter`, `secret-bearing`); **conflicts** with stable ids, decided only by a `[[resolution]]`.
- **Namespaces**: `FORJEN_ORG`, a profile's `[harness] org` or `harness.toml` name the organization; its
  packs, pack history, approvals (`trust.json`) and lab data live in `$FORJEN_HOME/orgs/<org>/`. Sources that disagree
  are exit 126.
- New documents `harness`, `harness-discovery`, `harness-report`; optional `id`, `product`, `team`,
  `adopt` in a fleet `[[repo]]` and `org` in a profile's `[harness]`; the feature `organizational-harness`.
- Opt-in integrations for GitHub, GitLab, Claude Code, Codex and REIN, written only in the harness root. The
  CI jobs install the pinned release archive directly and check it against a `FORJEN_SHA256` the person fills
  in (empty: the job fails), with `persist-credentials: false` on checkout.
- `forjen guide harness`, and certification on synthetic organizations
  ([docs/evidence/harness-0.5.md](docs/evidence/harness-0.5.md)).

### Limits

It reads and writes this machine's repositories only, does not clone or push, classifies by name and
text, and has not been run on a team's own workspace. See
[docs/limitations.md](docs/limitations.md#organizational-harness).

## [0.4.1] - 2026-12-09

Additive over 0.4.0: what a panel needs to read a large history page by page and to follow a log without
losing or repeating a line. Every document keeps `schema = 1`; every new field is optional, and a reader
built for 0.4.0 reads 0.4.1's documents unchanged. The ledger is not touched.

### Added

- **`runs list --cursor NEXT`**, and `next` in `run-list` when a page stopped at its limit: pages follow
  each other without a run lost or repeated, also among runs asked for at the same instant. The cursor is
  a range on the request time, so a deep page costs what the first one does.
- **`seq` in each record of `runs logs --json`**, increasing and stable while the log is kept (a segment
  dropped by the cap moves no other), and **`runs logs --json --after SEQ`** (with or without `--follow`)
  to resume after the last record read. `--tail BYTES` with `--json` now prints records, as `--json` says.
- **`pack list --json`** (`pack-catalog`: each pack's version, origin, owner, identity, skills, rules and
  commands) and **`pack history NAME --json`** (`pack-history`: the installed version and each version
  kept, with whether it can be brought back).
- **`doctor --json`** (`doctor-report`): each check with its state; the exit code is unchanged.
- **`lab propose NUMBER --expect OPPORTUNITY`**: drafts only if entry NUMBER of the last list is still the
  opportunity shown (another `lab opportunities` renumbers them); `--pack` with a number must name the
  list's pack.
- `remotes` in `engine-snapshot`: the names of the machines the queue reaches, never how.
- **`schema --features`** (`feature-list`): the options above, by name, for a program to use only where
  offered. A document of its own: `schema-index` keeps its closed 0.4.0 shape.

- **FORJEN Desktop** (`desktop/`, its own workspace and version, 0.1.0): a native control center that
  reads FORJEN only through these documents. The CLI builds no graphical dependency.

### Changed

- The compatibility test of released contracts also refuses a field added to an object that a released
  version prints closed (`additionalProperties: false`): its readers refuse unknown fields.

### Fixed

- A log line still being written is no longer read half: `runs logs --follow` and `--after` deliver it
  whole once the writer finishes it (before, its end was lost to a reader that resumed after it).
- A log segment read while it was being compressed was read twice, and the count of dropped segments could
  overflow; a segment compressed between the listing and the read was skipped.
- `pack list --json` listed only the skills named in `pack.toml`; it lists every `skills/<name>/SKILL.md`
  of the pack too.

## [0.4.0] - 2026-12-09

The improvement lab, and packs that carry what an engineering repository distributes. A pack can now say
which repositories and agents get each skill, rule and command, keeps its versions, and is checked and
distributed across a fleet. `forjen lab` reads what agents did from their own transcripts and the
engine's runs, says where work loses time or fails (measured, or only an association), and proposes
changes to skills that a person reviews before they are published into a pack's source. Every document
keeps `schema = 1`; new fields are optional, but FORJEN 0.3.0 refuses a profile or a pack that uses them
(see "Upgrading").

### Added

- **Packs**: files beside a skill's `SKILL.md` (references, templates, scripts run by hand), commands
  (`commands/<name>.md`, written to `.claude/commands/`), and per item `[skills.<name>]`,
  `[rules.<name>]`, `[commands.<name>]` entries: `consumers` (repository names or tags), `requires`,
  `excludes`, `agents`, `status` (`active`, `under-review`, `retired`), `owner`, `decision`. A pack has an
  `owner` and `[budgets]` for a session. A contradiction between an entry and a repository's tags is an
  error, not a silent skip. A profile declares its repository's tags in `[harness] tags`.
- **`forjen pack lint DIR|NAME [--repo R] [--tags a,b] [--strict] [--json]`**: form of each skill,
  pointers into a skill's own files that the pack lacks, secrets, budgets for a repository, near
  duplicates, and the files that repository would receive.
- **`forjen pack history NAME`** and **`forjen pack rollback NAME [--to VERSION]`**: the versions a
  machine held, and going back to one.
- **`forjen fleet status|apply`** over a `fleet.toml`: where each repository stands (pending changes,
  pack versions, edited files, a profile that disagrees with the fleet) and updating those that lag.
- **`forjen lab`** (new crate `forjen-lab`): `ingest` (Claude Code and Codex transcripts, and a log of
  skill uses, read once each within a budget of files and bytes, kept as numbers and command shapes),
  `analyze` (models, skills, tokens; queue waits, kills for memory, repeated verifications, evidence that
  could have been reused, rebases, long commands, fixed waits, failing tools, skills associated with
  trouble), `opportunities`, `propose`, `evaluate` (suites kept outside every pack, replayed answers
  compared with bootstrap and sign test), `review` (a person, not an agent, not the author), `publish`
  (into a pack's source, under a new version, never into what is installed), `suite`, and `extend`
  (SkillOpt-Sleep or SkillLens as optional extensions, run under `forjen run` on copies with only the
  environment they are given).
- **The life of a skill, governed.** `forjen lab propose` creates (`--consumers` required, never every
  repository by default), modifies, consolidates or retires skills, also in a pack's source directory
  that is not installed (`--source DIR`; `lab suite --new` for a skill no suite covers yet). The proposal carries the
  entries of `pack.toml` it will write; `publish` writes them in place, comments kept, and the version
  moves (patch for a change, minor otherwise). Entries gain `origin`, `used_by` and `critical`.
- **Evaluations that say how much they show.** Levels `structural`, `no-regression` and `improvement`,
  and the level each kind of change needs; an evaluation pins the digests of the candidate, the whole
  pack, the suites and the answers it judged (kept beside the proposal). A `secrets` check on every
  proposal. A review records the level it approved and how the reviewer was known (a terminal, or the
  fingerprint of the evaluation they read); the author never reviews.
- **Analytics of skills**: which skills each session had available (name, digest, pack, repository or
  user), invocations and availability per skill and version, retention (`lab ingest --keep-days`, 180).
- **`forjen lab perf`**, **`forjen lab experiment FILE`**, **`forjen lab export`** and **`forjen lab
  import`**: runs and sessions by machine, repository, worktree, requester, namespace and check, critical
  paths, and experiments read with the rank-sum test that say *insufficient evidence* below their runs.
- **`forjen lab extend --resume DIR`**: goes on with a SkillOpt-Sleep run that waits for answers.
- **Images and scripts in a skill.** Images (PNG, JPEG, GIF, WebP, by their bytes and a matching
  extension) under `skills/<name>/assets/`, written byte for byte, and scripts the pack declares in
  `pack.toml` `executables` (text starting with `#!`, written 0755). Everything else that is not text, or
  executable and undeclared, is still refused.
- **What a session had, recorded when it started.** FORJEN's session-start hook (and `forjen lab
  snapshot`, for a hook of one's own) records the skills an agent can use, by pack, name, pack version and
  digest, where the lab is in use. Sessions say whether their availability was `observed` or `inferred`;
  usage per skill reports its pack and `available_observed`.
- **Performance**: a run's samples keep the machine's free disk; groups of runs report the least free
  disk, the storage their resources took (disk and tmpfs), temporary directories, what is left to clean
  and the time reuse saved; `correlated` puts sessions, worktrees, rebases, local runs, CI's runs and
  REIN's side by side per repository and branch. Experiments count failures on each side and test them
  (Fisher's exact test, `failure_verdict`), and list `confounders` (machines, FORJEN versions,
  repositories, requesters, time).
- **`forjen schema --json`**: the `schema-index` (each document's version and schema digest, and which
  command prints which), for programs such as a desktop application. A test fails the build when a
  command's `--json` or `--report` is not in it.
- **Frozen baselines**: `schemas/baseline/0.3.0/` and `schemas/baseline/0.4.0/` hold what each release
  published, and a test fails when a released field is removed, retyped, newly required or changes
  whether it takes null, a closed set loses a value, or a variant of a choice goes away.
- Schemas `pack-lint`, `fleet`, `fleet-report`, `lab-session`, `lab-inventory`, `lab-report`,
  `lab-opportunities`, `lab-proposal`, `lab-proposal-list`, `lab-evaluation`, `lab-review`,
  `perf-report`, `perf-experiment`, `perf-experiment-result`, `run-log-record`, `resource-list`,
  `schema-index`.

### Changed

- `forjen pack add` refuses a pack whose contents changed under the same version; `forjen pack save`
  counts the version up when the commands changed. The replaced version is kept, read-only and checked
  before it is reused; a version number is never given to other contents; a pack is replaced whole, and
  `pack add`, `save` and `rollback` take turns across processes.
- A pack is read strictly: a file that cannot be read (a link, a special file, an unknown path, over
  2 MiB, not UTF-8 text, executable) is refused by name instead of left out.
- **No credential crosses a pack, whether or not anyone lints it.** `pack add`, `update` (and so
  `fleet apply`) and `lab publish` refuse a value in the shape of a credential, by file and line, never
  showing it. A doubt is a credential. In code files an unquoted value is an expression; a quoted string
  joined with `+` and a CSS custom property are not values. `pack lint` reports the same errors and no
  longer warns about names.
- A pointer is a skill's own only where the skill keeps the directory it is in (`scripts/x`,
  `assets/client/x.jpg`).
- A joiner inside an emoji sequence is not hidden text; a finding about a hidden character names its
  remedy (a longer fence instead of a zero-width space, `\uFEFF` instead of a literal mark).
- Rules are written to `.claude/rules/` once, also when Codex is the only agent, and FORJEN's block in
  `AGENTS.md` sends an agent that reads no rules of its own to them.
- Retirement is proposed only over sessions **observed** at their start to have the skill **from its own
  pack**, when no session read invoked it, never for a `critical` skill, and says that not invoked is not
  useless. An inferred availability is never evidence for it.
- `lab opportunities --json` and `lab proposals --json` print versioned documents, not bare arrays.

### Security

- **A publication publishes only what was approved.** `lab publish` checks the review against the
  digest the proposal recorded when it was written, its proposal, its reviewer (not the author, known by a
  terminal or the evaluation's fingerprint), and an evaluation judged again now whose digest, candidate,
  verdict (`pass`) and level are the ones approved and enough for the change. A review forged or edited
  by hand, over a failed evaluation or any other, is refused. The limit under one operating-system
  identity is in [limitations.md](docs/limitations.md#improvement-lab).
- **A publication is whole.** One at a time per machine (a lock), the candidate read once and checked
  against the evaluation, a journal of every file's state before and after, each file replaced
  atomically and the result checked and validated again. An interrupted publication is completed by the
  next `publish` if nothing else touched its files, and refused, naming the file, if something did. The
  journal is bound to its proposal by digest: one written or edited by hand is never resumed.

### Fixed

- `forjen doctor` failed for as long as an observed run (CI's, recorded with `forjen runs observe`) was
  open: it was counted as an unsupervised run of the queue. Observed runs are counted apart and take no
  place in the queue.
- Extensions: SkillOpt-Sleep reads `--tasks-file` (the documented command said `--tasks`), and its
  configuration from `~/.skillopt-sleep/`: an extension now runs with a home of its run, so FORJEN's
  configuration (no memory edits, no adoption, no-regression gate) is the one it reads and nothing lands in
  the person's home. It reads a budget of 0 as no cap: with `max_tokens = 0` only backends that call no
  model are accepted. Its `handoff` stop is reported as a wait, not a rejection. SkillLens's
  `skill_set.json` is found where it writes it. Two runs of an extension in one second no longer share a
  directory.

### Upgrading

- Pin this version wherever FORJEN runs (CI included) before a profile uses `[harness] tags` or a pack
  uses distribution entries: 0.3.0 refuses both. To go back, remove them first.

## [0.3.0] - 2026-12-08

A pipeline can now name the profile that judges and prove it is the one it wrote, and a request to stop
that arrives twice still ends with the run's report. The ledger and every document keep their `schema`:
a queue is shared by 0.2.1 and 0.3.0 without migration, and the two documents that changed only gained an
optional field.

### Added

- **`forjen mutate --profile FILE [--profile-sha256 HEX]`** and the same two options on **`forjen trust`**,
  for a repository that keeps no profile of its own. The file is read once and it alone declares the
  functions, the scores and the tests: the profile local mode keeps beside the git data is not looked at,
  nor one the base commit had, and a `forjen.toml` in the working tree, committed or not, stops the command (exit `126`, nothing runs)
  instead of being obeyed or silently ignored. With `--profile-sha256` a file that does not hash to the
  value is refused. This closes the window a pipeline had between writing a profile where `mutate` would
  find it and running `mutate`: whatever rewrites a file on the runner meanwhile, with the same commands
  and so the same fingerprint, and a lower score or fewer functions, no longer decides the judgement.
- `forjen verify --profile FILE` takes `--profile-sha256 HEX` too. The file is still used only where the
  repository has no profile of its own.
- The `mutation-report` and the `approval` documents say which profile they are about: `profile.source`
  (`repository`, `local` or `given`) and `profile.sha256`, the digest of the bytes that were read. The
  field is optional: documents of 0.2 still parse.

### Changed

- **A request to stop that reaches `forjen` twice within a second counts once.** A signal sent to a whole
  process group reaches `forjen run` directly and again through a parent that hands on what it receives;
  the second used to end the client at once, with the run cancelled and no report written. Now the run is
  cancelled, cleaned up and reported as with one signal (exit `130`, `state: cancelled` in the report),
  also when the echo arrives after the run ended and before the report is written. A second request more
  than a second after the first still ends at once.

## [0.2.1] - 2026-12-08

0.2.0 was tagged but its release was never completed: the tests of one platform failed on the defect
below, so no binary was published for that platform. 0.2.1 is the release to install. The documents and
their `schema` numbers are those of 0.2.0.

### Fixed

- Looking at a queue at the moment its ledger was being created (`forjen runs list` beside the first
  `forjen run` of a machine) failed with "ledger version 0, this FORJEN reads version 2". A ledger whose
  tables are not committed yet now reads as a machine with no ledger so far, and the instant in which
  SQLite answers "locked" while the journal is switched is waited for instead of reported.

## [0.2.0] - 2026-12-08

The first stable release of the execution engine that 0.2.0-rc.1 introduced. It counts memory, disk and tmpfs
apart, gives a machine one queue that no environment variable moves, follows memory pressure while runs go,
keeps an idle queue true, and lets one machine read and operate another's history, logs and queue. The policy
judgement now protects critical functions and the evidence a profile asks for, and the repository is public,
so a release installs with `curl` and can be pinned by the SHA-256 of its archive. What is proven, and where,
is in [`docs/validation.md`](docs/validation.md).

The documents of the engine (`run-report`, `run-list`, `run-detail`, `run-explanation`,
`engine-snapshot`, `engine-operation`, `engine-reservations`, `external-run`) first appeared in the
0.2.0 release candidate. No stable release ever carried them: v0.1.0 has none of these schemas. 0.2.0 is
their first stable version, so their `schema` stays 1, and a release candidate is not a compatibility
baseline. Anything that read the output of 0.2.0-rc.1 has to follow the changes below.

### Changed (breaking against 0.2.0-rc.1)

- **Memory, disk and tmpfs are counted apart, each against its own measure.** A resource or a profile used
  to reserve one figure, in megabytes, and admission subtracted it from memory: a database's megabytes
  (storage) were mixed with a container's (memory), and disk was never counted. Now:
  - A profile has `memory_mb` (with `worker_memory_mb`), `disk_mb` and `tmpfs_mb`; `forjen resource
    register` takes `--memory-mb`, `--disk-mb` and `--tmpfs-mb`. tmpfs is storage that lives in memory:
    it is counted against memory once, and toward `shared_memory_limit`. Disk is counted against free
    disk: what is free, less what is promised and not yet written, must hold `min_disk_free_mb` and the
    profile's `disk_mb`. A run's profile reserves its disk and tmpfs whole until it ends.
  - **An adapter's `usage` and `list` commands must name the dimension of each figure**: `memory 512`, `disk
    2048`, `tmpfs 256` (`list`: a tab, then `disk=12`). A bare number, the form of 0.2.0-rc.1, is not read as
    a measurement: the resource keeps the last value that was measured. Adapters written for 0.2.0-rc.1 have
    to be changed. `adapters/docker-container.sh` reports `memory`; `adapters/postgres-database.sh` reports
    `disk`, or `tmpfs` when `FORJEN_PG_STORAGE=tmpfs` says the server keeps its data in tmpfs, and refuses any
    other value.
  - The resource view carries `tmpfs_mb` beside `memory_mb` and `disk_mb` and, in place of the
    `usage_mb` of 0.2.0-rc.1, `used.memory_mb`, `used.disk_mb` and `used.tmpfs_mb` (absent when not
    measured); the snapshot's `capacity` has `disk_promised_mb` and `tmpfs_promised_mb`, and its
    `resources_mb` includes the tmpfs of resources.
  - **The ledger moves to version 2 and migrates itself** when 0.2.0 opens it, in place and inside the
    transaction that opens it. The single `usage_mb` of version 1 is not read as any dimension. A
    0.2.0-rc.1 binary refuses a ledger at version 2.
- **A machine has one queue, and no environment variable moves it.** The queue (the ledger, the logs,
  `tmp/` and the engine's `config.toml`) lived in `FORJEN_HOME`, so each runner, shell or user that set it,
  or had another `$HOME`, got a queue of its own that could not see the others. Where it lives is now
  decided from outside the process's environment:
  - `/etc/forjen/engine.toml`, owned by root and not writable by group or others, declares the machine's
    queue for every user: `authority = "/abs/dir"` and `isolation = "allow"` or `"deny"`. It and its
    directory must be root's and not writable by others, and it is opened without following a link. A file
    that is not right, or has an `isolation` that is neither value, stops every command that needs the
    queue, including one that asks for a queue apart; it is not skipped.
  - The directory the file names is laid out by the administrator: `install -d -m 0755 DIR`,
    `install -d -m 2770 -g GROUP DIR/ledger` and `install -d -m 3770 -g GROUP DIR/logs DIR/tmp`. Only root
    writes in the directory itself, so no user can put another directory or a link where the ledger, the
    logs or a run's temporary files are; `ledger/` is the group's and not sticky (Linux refuses a ledger
    several users write in a sticky directory), `logs/` and `tmp/` are sticky. Any other layout is
    refused with those commands in the message. A user's own queue keeps its ledger directly in its
    directory, as before. A machine file is followed only where the system refuses a hard link to
    another user's file (Linux with `fs.protected_hardlinks = 1`): elsewhere, macOS included, it stops
    every command that needs the queue, and each user has a queue of their own without it.
  - The settings of the machine's queue are read only from `/etc/forjen/config.toml`, beside the
    declaration: root's, not writable by others, in a directory that is root's, opened without following a
    link. Nothing inside the shared queue is read as settings, because settings name commands each of
    its users runs; `forjen doctor` reports a `config.toml` left there. A user's own queue and a queue
    apart read `<queue>/config.toml` only when the file is the user's, neither its group nor others can
    write it, and its directory is the user's and written by nobody else; otherwise nothing runs.
    `FORJEN_ENGINE_ROLE` is ignored for a shared queue.
  - Without that file each user has one queue, in `.local/state/forjen` of the home the user database
    gives them, whatever `FORJEN_HOME`, `XDG_STATE_HOME` or `HOME` say.
  - `FORJEN_ISOLATED_ENGINE=/abs/dir` is an explicit escape for tests and containers that are a machine of
    their own: it is said on standard error at every run. Where the machine declares its queue it is
    refused unless the machine file says `isolation = "allow"` (the default there is deny); without a
    machine file it is allowed.
  - In a queue several users share, the ledger and its journal files are `660`; `logs/`, its two-digit
    areas and `tmp/` are sticky (`3770`); a run's log directory is `2750` and its files `640` (its user
    writes, the group reads); a run's temporary directory is `700`, and is made only where its path
    stays the run's own. Nothing is written, created, read or removed through a symbolic link, and the
    ledger is opened refusing links, with triggers and views off and SQLite's defensive mode on.
    Removing a run's directory has no limit of depth. Where somebody else may write the ledger, a
    recorded process is signalled by reconciliation only if its own environment names the run (`FORJEN_RUN_ID`, read from
    `/proc/<pid>/environ`, Linux only); otherwise it is reported as an `unproven-processes` incident and
    the run is left `orphaned`, and a shared queue on macOS never signals. Each user's own maintenance
    closes that user's orphans and removes that user's logs; a log that another user cannot remove keeps
    its record until its owner's maintenance runs. Users of a shared queue can still operate it and write
    its ledger: they can cancel and pause each other's runs and misreport them. See
    [`docs/threat-model.md`](docs/threat-model.md).
  - `FORJEN_HOME` still places the trust decisions, the local packs and the scratch copies of
    verifications. It is no longer exported to a supervised command; a run in a queue apart receives
    `FORJEN_ISOLATED_ENGINE` instead, so that what it starts queues in the same place.
  - Two safety nets for what a declaration does not cover: a queue belongs to one machine and is refused
    from a second while the first has runs open in it (`forjen engine reconcile --adopt` takes it over, all or
    none, when that machine is gone), and nothing is admitted beside a run of another FORJEN queue seen on the
    same machine (`forjen doctor` reports it). The second reads the process table and takes a process for a
    supervisor only by its exact command line (`forjen __supervise --queue <16 hex digits> [--isolated]`); it
    is not a security boundary, and `forjen doctor` warns when `/proc` hides other users' processes
    (`hidepid`) on a user's own queue.
- **Migrating from 0.2.0-rc.1.** The queue was in `FORJEN_HOME`. If you did not set `FORJEN_HOME` or
  `XDG_STATE_HOME` and your `$HOME` is the one the user database gives you, it is where the new queue is and
  nothing moves. If you did, 0.2.0 looks in `.local/state/forjen` of the user's home instead, or in the
  directory the machine declares: copy `config.toml` there (for the machine's queue,
  `/etc/forjen/config.toml`) and bring the history over with `forjen runs export` and `forjen runs import`, or
  declare the machine's queue where your state already is. A runner or container that relied on `FORJEN_HOME`
  to be apart from the machine's queue sets `FORJEN_ISOLATED_ENGINE` now. Change adapters to name their
  dimensions. The ledger migrates when 0.2.0 first opens it, and there is no way back to 0.2.0-rc.1 with that
  ledger. `forjen doctor` names the queue, its scope and anything it finds wrong.
- **Exit `75` has a second meaning.** It was "no room within the wait": the command did not run. A run
  that was stopped, after it started, to give way to memory pressure (only with `under_pressure =
  "shed"`, see Added) also exits `75`, with `state: interrupted` and `class: infrastructure`. A consumer
  that took `75` to mean that nothing ran reads `class` as well.

### Added

- **Pressure while runs are going.** Pressure was a condition for starting a run and nothing once it was
  going. The supervisor of each run now follows it: an episode at or over `pressure_limit` goes on the run's
  record (events `pressure` and `pressure-over`, `usage.pressure_seconds`) and once on the machine's (incident
  `pressure-while-running`, at most once a minute). On Linux the pressure read, for admission too, is the
  worse of the machine's and that of the memory cgroup where a limit applies (`memory.pressure`).
  `under_pressure = "report"` (default) stops nothing. `under_pressure = "shed"` is opt-in: when pressure has
  lasted `pressure_grace_secs` (default 20) and several background runs are going, the last of them to have
  started gives way, one per grace period (exit `75`, class `infrastructure`, which `forjen run --retries`
  retries). Runs of the interactive lane and the only background run are never stopped. `pressure_grace_secs =
  0` is rejected: it is at least 1. A run that holds well over its reservation is reported once (incident
  `over-reservation`).
- **Periodic maintenance without a daemon.** `forjen engine maintain [--json] [--quiet] [--every SECS]`
  closes what died, releases what it provably left, applies retention and compacts the ledger, so that a
  run left by a dead supervisor does not stay open on a machine nobody asks for room.
  `forjen engine schedule install [--every 300] [--binary PATH] [--user NAME]`, `status` and `remove` hand
  it to the machine's scheduler: a launchd LaunchAgent `dev.forjen.maintain` on macOS, a systemd
  `forjen-maintain.service` and `.timer` on Linux (as root, system units named after the user,
  `forjen-maintain-NAME.service` and `.timer`, which need `--user NAME`; `status` and `remove` take
  `--user` too). `--binary` must be a full path without quotes, `%`, `$`, a backslash or control
  characters, and `--user` a plain user name.
  `forjen doctor` says when a schedule stops arriving. The text of the units is covered by tests; writing
  and starting them is done by `schedule install` on the machine where it is run.
- **`forjen runs current`** prints the identifier of the run the calling process belongs to, proven by the
  process's ancestry and not by `FORJEN_RUN_ID`, and exits `1` when there is none.
- **Other machines.** The queue's settings can declare `[engine.remotes.NAME]` (`command`, `binary`,
  `origin`, `timeout_secs`). The global `--remote NAME` sends `runs list|show|logs|explain|export|cancel`
  and `engine status|snapshot|profiles|operate|pause|resume` to that machine's FORJEN, quoted so that
  nothing typed here is run by the shell there; `forjen runs sync [NAME…] [--since HOURS]` brings its
  finished runs into this ledger. An answer larger than 256 MiB is refused; `runs sync` imports only runs
  whose `origin` equals the remote's declared `origin` (when declared), and a finished time ahead of now
  is clamped to now. Logs stay on the machine that wrote them (capped, compressed, expired
  and redacted there) and are read from there. FORJEN opens no network door of its own: whoever the
  reaching command (`ssh`, a virtual machine's shell) lets in may ask.
- **The queue is visible.** `forjen doctor` and `forjen engine snapshot` (`queue`: `dir`, `scope`,
  `foreign`) say which queue answered and whose it is.
- **Policy protects critical functions and owed evidence.** Removing a function from
  `[[mutation.targets]]`, lowering `mutation.min_score` and no longer naming `[coverage] report` or
  `base_report` are `policy-loosening` findings: a loosening goes alone, in a change that touches no
  measured code, with a `[[policy_change]]` entry. So is changing a mutation target's `test` command,
  because another command may be one that no mutant survives. A critical function renamed or moved in the
  same change is followed (and neutral) only when it is shown to have left the code and the change
  declares a function whose body is the one that left, under the same invariant and with the same test
  command; anything that cannot be read counts as not shown. `forjen mutate --base`
  judges with the higher of the base's and the head's `min_score`, and fails a change that stops
  declaring a function it still has, without running a command nobody approved. A report the profile
  names is owed by every verification: one that is absent gives exit `126` and no verdict.
- **Install and CI.** The repository is public. `scripts/install.sh vX.Y.Z` downloads with `curl` and
  checks the release's checksum, and `FORJEN_SHA256=…` pins the exact archive; `action.yml` has a `sha256`
  input and no longer needs a token for a public repository (`token` remains for one that is not). A tag
  without a suffix publishes a release; one with a suffix publishes a pre-release.
  `scripts/evidence/shared-queue.sh` exercises two users of one machine in a container; see
  [`docs/validation.md`](docs/validation.md) for what has been run.

### Fixed

- A change could stop declaring a critical function, lower `min_score` or stop naming the coverage report
  it is judged with, and nothing called it a loosening: the policy judgement did not look at those
  sections.
- `forjen mutate --base` judged a change by the score the change had lowered itself, and did not fail it
  for disowning a function it still has.
- A run left open by a dead supervisor stayed open on an idle machine until some run asked for room (see
  `forjen engine maintain`).
- Incidents on the machine's own record and operator operations older than `history_days` were not
  removed by retention; they are now.
- The supply-chain check of FORJEN's own pipeline failed on every run because `cargo-deny` was never on
  the runner; the pipeline installs one release of it, by its checksum.

## [0.2.0-rc.1] - 2026-12-07

Release candidate. It completes the quality gate, replaces the queue of 0.1.0 with an execution engine
and adds a durable history of everything that ran. What is proven, and where, is in
[`docs/validation.md`](docs/validation.md).

### Changed (breaking)

- **Approving commands is a person's act.** `forjen trust --yes` is refused in a session an agent
  drives (`CLAUDECODE`, `CODEX_THREAD_ID`) and anywhere without a terminal. A pipeline presents the
  fingerprint a person pinned after reading the commands: `forjen trust --fingerprint <id>` (`forjen
  trust --json` shows it). Every approval, withdrawal and refused attempt is journaled.
- **An exception says when it was added and lasts at most 120 days.** `added` is required in
  `[[exceptions]]`, `expires` may be at most 120 days later, and an exception dated in the future
  applies to nothing. `forjen doctor` names the ones that expired, the ones that are dated ahead and
  the ones that end within 14 days.
- **The engine replaces the queue.** The crate `forjen-admission` is gone; `forjen-engine` takes its
  place. `[admission]` in the machine's `config.toml` is now `[engine]` (profiles, reservations, limits,
  retention, adapters; see [`docs/engine.md`](docs/engine.md)). The queue file of 0.1.0 held no history
  and is not read: start 0.2 with no run of 0.1.0 in progress. `forjen run --light` is `--profile light`.
- An imported or observed run must name runs by identifier; `runs observe` refuses the states of
  FORJEN's own queue.

### Added

- **The gate as a GitHub Action** (`action.yml`): installs a release checked against its published
  SHA-256, compares with the newest ancestor whose run of the same workflow passed (a push over a red
  run does not become the baseline), presents the pinned fingerprint and runs `verify`. With a coverage
  report it keeps it as an artifact and compares with the one the base's own run kept.
- A verification judged as of a given day (`FORJEN_TODAY`) says so and certifies nothing.
- `forjen check --coverage FILE` counts as debt the functions that are complex and untested (`crap`).
- **Packs carry skills and rules**: `skills/<name>/SKILL.md` and `rules/<name>.md` of a local pack are
  written where each agent reads them, and managed like the rest of the harness (plan first, owned by
  hash, updated and removed with the pack, kept once edited, every working tree with
  `update --worktrees`).
- **`dead-pointer`**: a change may not leave an instruction file an agent reads pointing to a file
  that is not in the repository (a new pointer, or a target the change removed or renamed).
- **`session-load`**: what an agent carries into every session of a repository (the instruction files
  of the root and what they import, the rules not tied to paths, the name and description of each
  skill) is measured by `forjen check`, and with `[rules.session-load] max = BYTES` in the profile a
  change may not make it larger once it is over. What is read on demand is not counted.
- **The execution engine** (`forjen run`, and every command of `verify` and `mutate` through it). One
  supervisor per run, no daemon; the command is the leader of its own process group. Admission is one
  queue per machine shared by every repository and worktree, decided from what is measured: CPU,
  available memory, swap, memory pressure, disk, the limits of the container or the cgroup the engine
  runs in, what running runs reserved and have not used yet, registered resources and what another
  engine of the machine declares. The answer is start, wait or reject: time alone never turns a wait
  into a start, a measurement that is missing rejects, and a kernel kill for memory closes admission
  for a cooldown. Profiles (interactive, heavy, light, any the machine declares) with reservations per
  worker, dynamic width, priorities with aging, exclusive groups, queue and run time limits, a watch
  for runs that make no progress, controlled retries of failures of the machine only, identical runs
  that wait for the first instead of repeating it, runs inside runs that share the room of their
  parent, pause and resume, cancellation of the whole process tree, and recovery of runs whose
  supervisor died or whose machine restarted, by process identity (pid and start time, boot).
- **Resources a run creates** (`forjen resource register|tempdir|release|list`, `forjen engine
  reconcile`): a generic contract of ownership by token, budget, release and reconciliation, with
  adapters as plain scripts outside the engine (`adapters/docker-container.sh`,
  `adapters/postgres-database.sh`). Nothing whose ownership cannot be proven is ever removed; what
  nobody registered is named with its size and left.
- **A durable history** (`forjen runs list|show|explain|logs|export|import|observe|cancel|prune`): a
  SQLite ledger per machine with the life of every run, its events, what it used, the machine it found
  and left, what ran beside it, and its diagnosis with the evidence behind each statement (an exit
  code 137 alone is a kill of unknown cause, never an out-of-memory). Logs live on disk beside it:
  compressed segments, capped per run and in total, rotated, with secrets redacted before they are
  written. History moves between machines as JSON lines; runs another system made enter as observed.
- **For panels and other engines** (`forjen engine snapshot|operate|pause|resume|reservations`): the
  state of the machine as one versioned document, operator requests with an audit trail, and what this
  engine holds for another engine of the same machine to count (`[engine.peers]`), so two engines never
  admit over the same room. Contracts: `run`, `run-report`, `engine-snapshot`, `operation`,
  `reservations`, `external-run`, `backtest-report` (see [`docs/contracts.md`](docs/contracts.md)).
- `forjen backtest [--last N]`: what the gate would have said about each of the last commits, read from
  git without touching the tree, with the rules that would have blocked most.
- `forjen check`: how each measure is spread over the code, the longest groups of repeated logic, the
  files that import each other in a circle, the files agent instructions point to that do not exist,
  and `--head REV` to read any commit of the history.
- In GitHub Actions, findings are annotations of the change and the verdict is the summary of the job.
- Astro components: the frontmatter and the scripts are analyzed at their own lines; markup counts for
  the size of the file. A language definition can declare embedded code (`[[embedded]]`).
- Guides by topic an agent reads on demand (`forjen guide architecture|design|testing|security|
  observability|regressions`), with a budget on what an agent always reads.
- The harness: one update at a time per repository (a lock), `forjen update --worktrees` to bring every
  worktree of a repository up to date.
- `forjen mutate` follows a helper into the file it was moved to: through imports, package indexes and
  re-exports, inside the same component, and under its own name when it was imported under another.
- 237 conformance cases (125 more), end-to-end tests of the engine with real processes, and evidence
  scripts that run in CI: a kernel memory kill isolated in a container, and a database server, a suite
  and a build sharing the machine under one admission.

- `forjen mutate`: selective mutation testing of the critical functions declared under `[mutation]`
  in `forjen.toml`. Source-level mutants (byte-range edits generated from the language pack's
  `[mutation]` operators: comparisons, arithmetic, boolean operators, negated conditions, constants,
  removed calls) run against each target's test command in a disposable copy of the working tree, under
  the same approval, admission and time limits as `verify`. `--base` limits it to the functions a change
  edits, the ones that left their path, and the helpers they call. Report: `mutation-report`
  schema.
- Four counted rules, ratcheted per file like `suppression` (the count may not grow, through renames and
  splits): `unannotated` (Python functions with a parameter that declares no type), `unused-import`
  (Python and TypeScript), `unused-variable` (Python and TypeScript) and `redefinition` (a function or
  class declared twice in one scope; Python). Each can be switched off with `rules.<name>.enabled`, and an
  exception for one needs `max`. Their readings are the lenient ones of the gate they come from, and
  they live in the language definitions (`[counts.*]`, `[references]`), so a pack can declare them for
  another language; Rust declares none. One deliberate difference: an unused variable in a nested
  function is reported once, not once per enclosing function as the reference does (a known bug of it).
  Names in findings are cut at 80 characters, like every entity name of FORJEN.
- Coverage ingestion: `forjen verify --coverage FILE [--base-coverage FILE] [--only-coverage]` reads a
  coverage.py JSON or an LCOV report (told from the first character, paths made relative to the
  repository root) and judges `crap` (`cc² (1 − coverage)³ + cc`, limit 30 for Python and TypeScript in
  the packs) and `diff-coverage` (one finding for the whole change; minimum 0.8 over at least 10 lines,
  advisory until a profile declares it). The profile may name the reports under `[coverage]`. With the
  base's own report, a function whose coverage fell is judged too. Entities now carry `body_line`, where
  a function's executable lines begin. Deliberate differences from the reference: the CRAP limit is that
  of each file's own language (the reference used the first changed file's for all); exceptions apply to
  `crap` (the reference never applied them); a report that cannot be read or is not coverage data makes
  the verdict unable to judge, exit 126 (the reference exited with its internal-error code, 2); a report
  that names no file of the repository is reported under "Not seen" instead of passing quietly; a report
  path is matched by directory components, so a sibling directory sharing a prefix with the repository is
  not mistaken for it.
- An analysis cache: what the analyzer finds in a file is kept under
  `${FORJEN_CACHE_DIR:-${XDG_CACHE_HOME:-~/.cache}/forjen}/analysis/v1/`, keyed by the language
  definition and the version of FORJEN, the facts of the path that change the result (the grammar an
  extension selects, whether the file is an `__init__.py`), the analyzer's limits and the bytes. Entries
  are written atomically, any problem with the cache is a miss, and a file that failed to analyze is not
  kept. It is bounded (512 MiB; oldest first by modification time, at most once per process). `--fresh`
  on `verify` and `check` bypasses reading it, `FORJEN_CACHE=off` disables it. Without a cache a
  verification of an unchanged repository is no faster; with a warm one it skips parsing.
- 75 conformance cases for the counted rules and 44 for coverage; a case may state the `value` a finding
  reports, and coverage cases carry their reports.

### Fixed

- A run waiting for a lock of another engine, or for an identical run, wrote an event and a line on the
  terminal at every look (five a second). It writes one per reason; and a run waiting for room says
  why on the terminal whatever the reason, once per reason.
- A time read back from the ledger could differ from the one written in its last digit.
- TypeScript: a non-null assertion before a comparison (`a && b()! >= 0`), which the grammar reads as
  `(a && b())! >= 0`, no longer opens a condition of its own in the cognitive complexity.
- Python: a comment between strings written one after another is a comment, not a line of code, and
  is read like any other comment (a suppression there counts).
- The engine, from an independent review before this candidate: a run identifier in an imported file
  could name a directory that the next retention sweep removed; a report of a waiting run from another
  system stood ahead of every real run for ever; every run inside a run was given all the workers of
  its parent; an adapter that could not look was read as "the resource is gone"; a run's memory measured
  after the machine could be counted as free twice; and an adapter removed by name what it had probed
  a moment before. Each has a test.
- TypeScript: a callback assigned to a property inside a function (`request.onsuccess = () => …`) is
  part of that function; `describe.each(cases)(…)` groups like `describe(…)`; `else for` nests a level
  deeper; a typed `this` is not an argument; a comment between a decorator and its class does not
  separate them. On three real TypeScript repositories this removed 25 metric differences and 100 of
  the 135 functions the reference did not report.

## [0.1.0] - 2026-12-07

First internal version.

### Added

- Static analysis over tree-sitter with languages as data: Python, TypeScript/JavaScript, Rust.
- The ratchet: `new`, `now-exceeds`, `grew`; lineage through renames, moves and splits; duplication;
  suppressions; import cycles and declared boundaries; scope-escape detection; dated exceptions.
- Policy governed by the base commit, with classified deltas and audited loosening.
- Protected settings and ratcheting of external linter reports (SARIF, ESLint JSON, Cargo JSON).
- Discovery of a project's commands for Python, Node, Rust and Go projects, including monorepos.
- `forjen verify`: evidence keyed by content, effectiveness by signature or canary, three-way verdict,
  certification of exact trees.
- Consent per machine before any repository command runs.
- The harness for Claude Code and Codex: plan, ownership by hash, atomic writes, journal, rollback,
  update, uninstall; versioned and local modes; worktrees.
- Resource admission for heavy commands: per-machine queue in SQLite, memory floor, recovery from dead
  owners, duplicate-run detection.
- Guides (start, improve, maintain), remedies per rule, local packs.
- Versioned JSON Schemas for every document.
- 112 conformance cases, end-to-end and adversarial test suites.
- `forjen measure`, and metrics calibrated function by function against a reference implementation
  over about 103,000 functions of real code.
- `forjen verify --head REV --profile FILE`: judging a past commit without checking it out.
- Local packs wired into discovery, remedies, guides, the lock and the doctor.
- Protected settings judge every captured value, ignore comments, understand pipeline and hook steps,
  read numbers with digit separators and have an `absent` direction; settings that loosen a tool may
  not appear in any configuration file.
- Import cycles and boundaries see every run-time import: one inside a function, a lazy `import()`, a
  `require()`. Only imports that exist for the type checker alone close no cycle.
- Python and TypeScript suppressions cover every way of switching an analyzer off: one mypy error
  code, a pyright report, branch coverage, an inline eslint configuration comment, in any letter case.

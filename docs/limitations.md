# Limitations and known gaps

Stated plainly, so that nobody has to discover them.

## Not proven in the field

- FORJEN verifies its own repository and the repositories of one organization, its first adopter. It
  has **no track record across teams**. Limits, messages and defaults will move with use.
- The Rust limits are initial values. The Python and TypeScript limits come from one codebase's
  experience; their numbers were compared function by function with a reference implementation
  ([decision 0002](decisions/0002-metrics-calibrated-against-a-reference.md)).
- Performance figures in the release notes are from one machine class.

## Platforms

- macOS and Linux. **Windows is not supported, and FORJEN does not build there**: the execution engine
  is made of POSIX process groups, sessions and signals.
- What each platform can and cannot measure is a table in [engine.md](engine.md#platforms). The short
  version: on macOS the CPU in use is taken from the load average, and there is no evidence of kills
  for memory.
- The disposable copy uses `cp -c` (APFS clones) on macOS and `cp --reflink=auto` on Linux. On a file
  system without copy-on-write, proving a command's effectiveness copies the working tree in full, once
  per change of the command, its tool or a lockfile.

## Analysis

- Structural analysis exists for Python, TypeScript/JavaScript and Rust. Other languages get command
  discovery, effectiveness and linter-finding ratchets only.
- Import resolution is syntactic: an `import()` or `require()` of a literal path is followed; computed
  paths, runtime path manipulation and bundler aliases beyond `[boundaries.aliases]` are not. Cycle detection is off for Rust (modules routinely reference
  each other inside a crate).
- Duplication compares normalized statement windows. It finds copied logic, not similar ideas.
- Files over 2 MiB, generated files and files that fail to parse within the limits are left out and
  listed under "Not seen".
- Coverage is read from a report you pass in (coverage.py JSON or LCOV); FORJEN never runs a test suite
  to get one. It judges only the lines a report lists: a file the report omits is not scored, and the
  base's report must come from the base's own run (FORJEN does not fetch it). A Python function whose
  first body statement is a decorated nested definition has its body start at the decorator. Branch
  coverage is not read. Change-risk scoring needs a report of the head at least; without one `crap` and
  `diff-coverage` are silent.
- No secret scanning of its own. Ratchet the findings of a scanner through `[[findings]]`.
- Unused names are read by text, not by scope (see [the counted rules](profile.md#counted-rules)): a
  Python import mentioned in any string counts as used, and a TypeScript name counts as used if any
  identifier of the file repeats it. A project that wants the strict reading ratchets its linter's
  findings through `[[findings]]`.
- `session-load` counts what the agents FORJEN knows load when a session starts (Claude Code, Codex,
  Gemini, Cursor, Copilot), read from the repository: instructions a person keeps outside it (a home
  directory, an organization's settings) are carried too and are not seen, and so is what an import
  brings from outside the repository. A rule counts as tied to some paths only under the key its own
  tool reads, and anything doubtful is counted as carried.
- `dead-pointer` follows a moved instruction file as git's rename detection finds it (`git diff -M`,
  half the content the same): a file moved and rewritten past that, or moved on disk without `git add`
  or `git mv`, is a new file, and the pointers to nothing it already had are reported as new.
- In an Astro component the frontmatter and the scripts are analyzed; expressions inside the markup are
  not (the markup counts for the size of the file and for the names it uses). A script tag that shares
  its line with other markup is read as markup.
- Mutation testing exists only for declared critical functions (`forjen mutate`).
- A verification reads every measured file of the head, and every file the change differs in on the base;
  unchanged analyses come from the analysis cache ([commands.md](commands.md#the-analysis-cache)), so only
  the first run, or a run after FORJEN itself changed, parses everything. The cache is per user and per
  machine, is not shared between machines and is estimated, not measured, between scans: its size can
  briefly exceed the cap. On a repository of 5,000 Python files a cold run is about two seconds.

## Verification

- A canary proves that a command notices *one* planted failure. It does not prove coverage.
- Canary templates ship for pytest, ruff, mypy, cargo test, clippy, rustfmt and the common JavaScript
  tools. For any other command you declare the canary or the signature yourself.
- The disposable copy has no `.git`. A command that needs git history cannot be proven with a canary;
  give it a signature.
- `base = "run"` for linter findings measures the base in a copy of the working tree set back to the
  base's files; if dependencies changed between both, it falls back to judging by changed lines and says
  so.
- Evidence is local to a clone. There is no shared or remote evidence store.

## Mutation testing

- It costs one process per mutant (the project's test command, started again each time), so it is much
  slower than mutating in memory inside one test session. A function with 30 mutants and a 20 s test
  command takes about ten minutes; declare the narrowest test command that exercises the function.
- **Helpers are followed by name, not by type.** With `--base`, a changed function that a declared one
  calls is mutated too, within three calls: in its own file (a bare name, `self.f()`, `Class.f()` and
  the equivalents of each language) and in the other files of the repository its file imports (a bare
  `f()` defined there, `Class.f()` of a class defined there, `module.f()` of a file named `module`),
  through up to three files that only hand the name on (a package index, a re-export). With components
  declared, a file of another component is shared code and is not followed. A name imported under
  another name (`import x as y`, `import { f as g }`, `import * as m from './file'`) is followed under
  its own. What is not followed: a method called on an instance, a callback, anything a framework
  calls. A critical function that delegates that way must
  have the helper declared. Two imported files that define the same name are both followed.
- A changed function is found by the lines the change edits; a rename of the function counts as the
  function leaving its path.
- Mutants are text edits checked only for syntax (the file must parse as before). Equivalent mutants
  (that change nothing observable) survive and lower the score; so does everything the tests do not run.
- In compiled languages a mutant that does not compile (a changed literal that no longer fits its type)
  makes the test command fail and counts as killed: Rust scores are optimistic.
- Strings (including interpolations), annotations, decorators, parameter lists and default values are
  not mutated. Neither are the arguments of Rust macros.
- The test command runs in a copy without `.git`, with the same limits as the canary copy. Modification
  times of the mutated file are set into the future so that build caches see each mutant as new.
- A function is followed from one profile to the next by its path and name, and by its `invariant` when it
  moved or was renamed in the same change: a renamed critical function is followed only when it is shown to
  have left the code and the change declares a function whose body is the one that left, under the same
  invariant and with the same test command. A function renamed and rewritten at once, or one that calls
  itself by name, is not recognised: its change needs the decision a loosening needs. That is a judgement of the profile's text and of whether the names
  exist, not of what the new function does; what cannot be read counts as not shown. `min_score` is compared
  only when both profiles declare functions.

## Harness

- Agents: Claude Code and Codex. Their file formats were checked against the vendors' documentation in
  December 2026 and will drift; `forjen update` is how fixes arrive.
- In local mode the agent files are per working tree: each new worktree needs `forjen init --yes`.
- Hooks are help, not enforcement. See [threat-model.md](threat-model.md).

## Organizational harness

- Not proven in the field: it was certified on synthetic organizations
  ([evidence](evidence/harness-0.5.md)), not yet on a team's own workspace.
- It reads and writes the repositories on this machine. It does not clone, fetch, commit or push, so
  keeping each checkout current, and committing what `update` changed, stay with people. There is no
  hosted service, daemon or registry.
- Identity is the root commit. A repository whose history was rewritten, or that was created again from
  an export, is a different repository to FORJEN; one without commits has none. A shallow clone does not
  hold the root commit, so it has no identity (`unable`): fetch the full history before `harness import`
  or `discover`. What a shallow checkout receives still follows from its folder name, which `import`
  writes beside the identity in `consumers`; a shallow checkout in a folder of another name (a rename,
  or a CI checkout into a directory named otherwise) matches neither, and `update` there would plan the removal of the organization's items. A name left in
  `consumers` also matches another repository that later takes that folder name.
- Classification reads names and text, not intent. A skill that is `portable` may still describe one
  team's habits, and a credential written in prose that is not shaped like one is not caught
  (see the credential check under packs). Read what `import --dry-run` would copy.
- Only `portable` knowledge moves. Hooks, MCP servers, settings and scripts stay in the repositories that
  own them: copying them is a review a person makes, not a step FORJEN takes.
- Namespaces keep two organizations' packs, approvals and lab data apart on one machine; they do not
  isolate the people or processes that use it (see [threat-model.md](threat-model.md), T22).
- A repository outside the harness's reach (another machine, an unmounted disk) is `unable`, not
  absent; `update` skips it and reports it.
- `update` composes `pack add`, `init` and `fleet apply`; a repository whose profile disagrees with
  `[policy]` is reported and left to its owners. Of a profile that disagrees with its fleet entry, only a
  local one adopted with `adopt = "local"` is restated (its `tags` and `packs`); `forjen rollback` does
  not undo that restatement: reverting the fleet entry and rerunning `update` does. The guard against an
  older checkout of the harness is by commit: two checkouts at the same commit with different uncommitted
  `fleet.toml` both count as current. A harness root that is not a git repository records no commit;
  once one is recorded, a copy of the harness without its history changes no profile.
- Discovery reads to a bounded depth and number of directories; a workspace larger than that needs
  several roots. At 200 synthetic repositories `update` took about 35 s, mostly the 200 adoptions.
- Windows native is not supported. WSL2 (repositories in the Linux file system) is documented, not
  executed in CI.
- Released 0.4.1 cannot read what the harness commands write: it refuses `org` in a profile's `[harness]`
  and `id`, `adopt` in a fleet `[[repo]]` (`unknown field`). Files from before parse in this version, not
  the reverse. Pin every machine and CI that reads a committed `forjen.toml` or `fleet.toml` to the
  version that wrote it.
- The generated CI needs a release that has `forjen harness` (the one after 0.4.1; 0.4.1 has no
  `harness validate`). It installs the pinned archive and checks it against a `FORJEN_SHA256` you fill in;
  empty, the job fails. The GitLab image is a variable (`FORJEN_IMAGE`) whose default is the tag
  `ubuntu:24.04`: pin it to a digest yourself. The GitLab template is validated structurally, not executed
  on GitLab.
- Forks and copies that share history share an identity (`resolve` offers `take` or `skip` only), and a
  repository's identity can change after an unrelated history is merged into it (the smallest root sha may
  change). Identity is computed by running git with hooks, the file-system monitor and lazy fetch off.
- The harness root must be the top level of its git repository. A repository whose profile names an
  organization is handled by `fleet` and `lab` only when that organization is active. Consumers written by
  `import` are each repository's identity (`git:<sha>`) and its folder name, so a rename or a shallow
  clone keeps delivery. In local mode a tracked
  file is never adopted.
- The engine queue is machine-wide, not per organization.
- `harness discover` says how active a checkout is from this machine's ledger only (runs in 30 days by
  the path they ran in); a worktree used on another machine, or by work not run under FORJEN, reads as
  idle. It reads Orca's worktrees as git worktrees: Orca publishes no record FORJEN reads, so which Orca
  workspace or agent owns one is not said. The owning `rein ship` change is read from the ship states of
  the repositories under the root given.
- `harness inventory` reads commands without running them. A program named by a variable, by `eval` or
  by a script the task generates is `dynamic`, not resolved: what it runs is known only when it runs.
  Tools whose program name differs from their package's (`ng` of `@angular/cli`) need a stack.
  Variants of one suite are grouped by an identity that drops only display flags; two tasks that differ
  in a flag FORJEN does not know to be display-only are two identities. A `case` inside `$(…)` closes the
  substitution at its first pattern's `)`: what follows is read as a command of its own.
- A run's pass is reused for a twin (`--key`) on the same commit and the same uncommitted changes, as
  `git status` sees them: files git ignores (`.env`, `node_modules`, build output) are not compared.
- A `harness.toml` with top-level `schema` and `org` keys is taken to be FORJEN's: if it then does not
  parse as the manifest, every command in that repository exits 126 naming the file. Another tool's
  `harness.toml` without both keys is ignored.
- The legacy-migration certification test failed intermittently under heavy parallel load. The cause was
  git's background maintenance after the fixtures' own commits writing `.git/objects/maintenance.lock`
  into a source repository; the fixtures now turn it off (`maintenance.auto=false`, `gc.auto=0`). It is a
  property of the test fixtures, not of FORJEN, whose git calls run with optional locks off.
- Evidence of scale, 200 synthetic repositories on an Apple Silicon Mac, debug build, with other work on
  the machine: discover 5.5 s, import 4.6 s, plan 21.8 s (about 110 ms per repository, dominated by
  per-repository planning and its git calls), `update` with 200 adoptions 34.6 s. Timings move with the
  machine's load: on 60 repositories with the machine otherwise idle, plan took 2.4 s. Bytes loaded per session: harness root 230 (Claude, Codex); managed repository 2193
  (Claude), 2067 (Codex).

## Packs and fleets

- A pack distributes data: skills and the files beside them, rules, commands. Hooks, MCP servers,
  plugins and tools run code and stay with the installers of the team that owns them.
- Rules and commands live where Claude Code reads them. Codex reads rules because `AGENTS.md` sends it
  to them: it decides by itself which apply (a rule's `paths` is a convention it is told, not a scope it
  enforces). Commands reach Claude Code only.
- `forjen fleet` reads repositories on this machine. It does not clone, and it updates only what the
  local packs give.
- A pack is added from a directory only (`forjen pack add DIR`): there is no git URL, ref or registry
  source. Another tool's skills reach a repository by checking its pack out at a tag
  (`git clone --depth 1 --branch vX URL DIR`) and `forjen pack add DIR/<pack>`, or, in an organization's
  harness, by placing it in `packs/<org>-<tool>/` of the harness root for `forjen harness update` to install.
- `forjen harness update` creates no pack source: only `forjen harness init` writes `packs/<org>/`. A pack
  source with no item is not installed over an installed pack that has some, and `forjen update` refuses
  to remove the files of a pack the profile lists when that pack resolves to no item.
- A profile with `[harness] tags`, or a pack with distribution entries, is refused by FORJEN 0.3.0 and
  earlier: pin the new version in CI before using them.
- A pack carries text, images under a skill's `assets/` and the scripts it declares; other binaries and
  undeclared executables are refused (with their names), and so are files with characters a reviewer
  cannot see. A declared script is reviewed as text like any other file: FORJEN does not judge what it
  does, only that it is the one declared and holds no credential.
- The credential check tells a credential from prose that names a secret, and a doubt is a credential:
  only a value that plainly refers to something else (a variable, a placeholder, a template, a path or
  file name, a type such as `string`, a lowercase word the sentence goes on after, a CSS custom property,
  the seam of a string joined with `+`, or, in code, an unquoted expression outside a string; a script
  run by a shell is read like an environment file) passes. A real password written as a
  lowercase word followed by more prose, or assigned in code from an expression that computes it, would
  pass. It reads shapes, not entropy, and is no substitute for a secret scanner in CI.
- Reading a large pack costs time: the Engineering pack converted whole (1882 files, 36 MiB, most of
  them images of one skill) is added in about 3 s and linted in about 2 s by a release build on an Apple
  M-series machine; a debug build takes about ten times longer.

## Improvement lab

- Collectors read the transcript formats of Claude Code and Codex as of December 2026. A format that
  changes shows up as fewer sessions read; the fixtures in `crates/forjen-lab/tests/fixtures` are what
  each collector is held to.
- A call is timed from the call to its result: a wait for a person's approval is part of it. Findings on
  durations use medians for that reason, and still cannot tell the two apart.
- Commands are kept as shapes: the lab cannot say what a command was about, nor replay a session. A tool
  FORJEN's tables do not have is `(script)`: findings and sequences cannot name it.
- Replayed cases need answers given from outside (`--answers`): the lab does not run an agent.
- A review needs a person: an author never reviews their own proposal (by account name, `USER`), an agent
  that sets its markers is refused, and without a terminal the reviewer pins the fingerprint of the
  evaluation they read (`forjen lab proposals ID` shows it; a refusal does not hand it out). The
  fingerprint is the digest of a file the person's account can read, so any process running as that
  person can compute it: a pinned review records who decided and how, it is not proof against an agent
  that hides its markers and acts as the person.
- Review and publication take no file's word: both judge the evaluation again from its inputs and refuse
  one that differs, and publication checks the review against the digest the proposal recorded, its
  proposal, its reviewer and the verdict and level of the evaluation judged again. A review forged or
  edited by hand is refused, and so is any approval of a failed evaluation.
- **The limit under one operating-system identity.** Everything above stops an agent that announces
  itself and a mistake; none of it stops a process that runs as the same OS user, hides an agent's
  markers and acts in the person's place: it can read what the person reads, compute the fingerprint,
  run `forjen lab review` as them, and write the files FORJEN would write. What it cannot do is publish a
  candidate that fails the suites as they stand: publication judges the evaluation again from the files
  themselves. But the suites are files of that user too, and a process that can rewrite them can weaken
  them first; the suites' digest pinned in the evaluation only shows it afterwards. A separation stronger
  than that
  needs another identity: the review given on another account or machine, or the source of the pack
  protected by its repository's own reviews (a pull request a person approves). The publication's lock
  and journal live under `$FORJEN_HOME` and are only as safe as that directory.
- "Improvement" is shown by cases gained or by replayed answers given from outside; the lab does not
  produce the answers, so it can only be as honest as the answers it is given (they are kept, digested
  and pinned in the evaluation).
- What a session had available is recorded only when it started on a machine with the lab in use and
  FORJEN's session-start hook installed (or a hook of one's own calling `forjen lab snapshot`). Sessions
  before that, on other machines, or of agents whose hook did not run have an availability inferred when
  they were read (kept only within two days of their end), which never counts toward a retirement. An
  agent that does not pass a session id to its hook cannot be recorded. A skill added or removed during a
  session is seen as it was when the session started.
- Extensions were checked at SkillOpt 0.2.0 and SkillLens 0.1.0 (see [lab.md](lab.md#extensions)).
  SkillLens's extraction needs a model and was not run; it keeps no token budget for a run, and reads
  credentials from a `.env` beside its own code, which FORJEN cannot withhold.
- The performance lab observes runs that happened. An experiment compares two sets of runs and names the
  differences it can see between them (machines, versions, repositories, requesters, time); it cannot see
  the others (load from outside FORJEN, a dependency that changed, the size of the change under test).
- Free disk is that of the volume FORJEN keeps its data on, not necessarily the one a run writes to.
  Resources count what their adapters registered and measured; temporary files a command makes without
  registering them are not seen. Correlation by branch needs runs that report their repository and
  branch (CI's through `forjen runs observe`).
- The thresholds of findings and opportunities are starting points, not calibrated values.
- Transcripts are read whole into memory, one at a time: a very large transcript costs as much memory
  as its size (a pilot over 1 GiB of transcripts peaked under 500 MiB).

## Engineering flow

- `pipeline discover` reads GitHub Actions and GitLab CI only (no Jenkins, CircleCI, Buildkite, Azure
  Pipelines). A remote `include`, another project's workflow, a template or a component is unknown, never
  fetched. GitLab CI is certified on synthetic repositories only. What a job's `if:` or `rules:` would
  decide is not evaluated.
- The flow reads one planner, REIN, through the files it writes today. A shipped gate records no commit,
  so its repeats are candidates; a local gate written by an older REIN records none either. No record ties
  a change to the commit it was integrated as, so CI, release and production are `unknown` for every change.
- Engine and CI runs are counted apart from the planner's gates and never added: a gate's check run under
  `forjen run` is in both and nothing joins them unless the planner records the engine's run id (REIN 3.2
  does). The report counts the slots that name one and those joined to a run of the ledger read; a run
  recorded on another machine is named but not joined.
- A shipped gate's echo in the local log of its tree is recognised by the tree and the exact durations of
  its slots; a gate whose slots all lasted the same as another's in the same tree would be taken for it.
- A local log can be placed in an organization only when it is the log of a root given, of one of its
  worktrees, or of a tree a shipped plan names; under an organization the rest are left out and counted.
- `--parallel N` is an estimate from medians, not a run; contention is not modelled.
- `velocity` reads first-parent history and tags: a deployment without a tag, a failure fixed forward and
  an incident without a revert are not seen. Lead time is measured on merges only: a commit made on the
  branch itself (pushed straight to it) has no landing moment in git, so it is counted and left out, and a
  branch that only receives such commits has no lead time. Name the remote branch (`--branch origin/main`)
  when the local one is not kept up to date. Verification and tokens per change divide totals; they are not
  joined change by change.
- `lab live` sees this machine. A commit belongs to the working tree it was made in: with two sessions in one
  tree, no record says which made it. Codex records no list of open sessions. An agent that has written
  nothing for five minutes is `unknown`, though it may be waiting on a long command. Orca is asked every
  thirty seconds and gives no conversation's identifier, so its agents are counted, not joined. A background
  session whose process is not registered is `unknown`, though its own file still says it works.
- A question to git is given up after twenty seconds and its answer is then not known. What is uncommitted is
  counted without the programs a repository's own configuration would run over its files (`filter.*`): where
  one is set there, a file only that program calls unchanged counts as changed.
- Branches are as last fetched, and what a provider said as old as the last `lab observe`. A pull request
  merged by squash is joined to its branch only through the commit the provider names. The GitLab adapter is
  tested on answers shaped as its API documents them, not against a live instance.

## Execution engine

The engine's own list is in [engine.md](engine.md#what-it-does-not-do). In short:

- It supervises; it does not sandbox. A command runs with the user's permissions.
- One queue per machine, declared in `/etc/forjen/engine.toml`, or one per user in the home the user
  database gives them. A queue apart (`FORJEN_ISOLATED_ENGINE`) is another queue whose reservations the others
  do not see (the machine's memory is still measured for real in all); where the machine declares its queue it
  is refused unless the machine file says `isolation = "allow"`. The check for runs of another queue on the
  same machine reads the process table, sees only supervisors whose command has started and whose command line
  is exactly the supervisor's, and is a net for honest mistakes, not a security boundary. Where `/proc` is
  mounted with `hidepid` it cannot see other users' processes.
- The group that shares a queue is trusted with the ledger: its members can read each other's runs and
  logs, cancel and pause each other's runs, misreport them and withhold history. They cannot change the
  queue's settings, which are `/etc/forjen/config.toml`, root's. They cannot make another user's FORJEN
  run a command, write or remove outside the queue, or signal a process that does not name the run.
- One queue for several users needs a Linux with `fs.protected_hardlinks = 1`. On macOS, and on a Linux
  without it, a machine file is refused and each user has a queue of their own: two users of one Mac are
  kept apart only by the net that makes one queue wait for another's run.
- A shared queue is laid out by root (`ledger/`, `logs/` and `tmp/` in a directory only root writes in):
  FORJEN has no command that does it, and a queue made any other way is refused with the commands that
  make it right.
- Between the last check of a process and the signal sent to it there is an instant in which its number
  could pass to another process. The check (number, start time and, where the ledger is shared, the
  run named in its environment) is repeated before each signal; it is not atomic.
- An adapter's `release` is given the name the ledger recorded. In a shared queue a member can write
  that name, so an adapter must prove what it removes with the token kept in the resource itself (as
  the shipped ones do) and treat the name as data.
- In a shared queue, reconciliation signals a process only if its own environment names the run
  (`FORJEN_RUN_ID`, read from `/proc`, so Linux only). Otherwise the process is reported and the run is
  left `orphaned`; on macOS a shared queue never signals. Each user's own maintenance closes that user's
  orphans and removes that user's logs, and the record of a log that its owner has not yet removed stays
  in the history until then.
- A queue belongs to one machine. It is bound by the machine's identifier (`/etc/machine-id`, `kern.uuid`);
  a machine without one (many containers have none) is not checked.
- Disk and tmpfs are counted from what a profile or a registered resource says it will use. The engine
  does not measure what a run writes; only an adapter measures a resource, and only in the dimensions it
  names. The container adapter reports memory only.
- Under pressure the engine records and, if asked (`under_pressure = "shed"`, off by default), stops the
  last background run to start, one per grace period. It does not find which run caused the pressure and
  cannot be faster than the kernel's own killer.
- With no scheduled `forjen engine maintain`, what a dead run left on a machine nobody asks stays until
  the next run asks for room. The scheduler units are verified by tests of their text; installing them on
  a real launchd or systemd is a step of the operator.
- Other machines are reached through a command that the queue's settings name (`ssh` or a virtual
  machine's shell). There is no federation: each machine admits only on itself, a run's log is read where
  it was written, and an export is trusted for what it says happened elsewhere, within limits: an answer
  over 256 MiB is refused, and `runs sync` takes only runs whose `origin` is the remote's declared one.
- A kill for memory is confirmed only with a readable kernel log that names a process of the run.
  Anything else is `killed-unknown`, with the counters that were read.
- The command line of a run is not stored, so the history cannot start a run again.
- Fairness between repositories is the order of asking and the priority given; there are no quotas.
- It has run on one workstation class and on hosted CI runners. Long soak under many agents has not
  happened yet.

## Distribution

- **The Linux release assets need glibc 2.39 or later.** They are built on Ubuntu 24.04 and linked against
  the system's C library (`libc`, `libm`, `libgcc_s`): on Debian 12 or Ubuntu 22.04 the binary does not
  start (`GLIBC_2.39 not found`). There is no musl build. Building from a checkout on that system works.
- From 0.7.0 each release publishes `SHA256SUMS` and a build provenance attestation
  (`gh attestation verify <archive> --repo luisfarfan/forjen`), and its assets are never replaced. The
  binaries are not signed. Releases before 0.7.0 have a `.sha256` per archive and no attestation. The
  installer and the action can pin the exact archive (`FORJEN_SHA256`, `sha256`), which a checksum
  published beside the archive cannot do on its own.
- The Homebrew tap (`luisfarfan/tools`) and the lifecycle commands are certified on macOS on Apple Silicon
  only. `forjen self update` works on Linux the same way, untested there by a release.
- **FORJEN Desktop is ad hoc signed, not notarised.** The project has no Apple Developer ID: macOS asks the
  person to allow the app the first time it is opened. The release workflow keeps a disabled step for
  Developer ID signing and notarisation (`APPLE_*` secrets, repository variable `APPLE_NOTARIZE`).
- `forjen self update` replaces only a standalone installation (`<root>/<version>/forjen` behind a link);
  Homebrew and cargo installations are left to their manager, and a binary copied anywhere else is
  `unknown` and left alone. It refuses while the engine has runs open; it does not wait for them.

- **A repository's `forjen rollback` is not held.** It undoes FORJEN's last change in that working tree,
  but the next `forjen update`, `forjen fleet apply` or `forjen harness update` brings the files back to
  what the profile and the installed packs say. To stay back, roll back the pack (`forjen pack rollback`,
  which is held) or change the profile.
- **Version directories that `forjen self update` 0.7.0 and 0.7.1 installed carry no mark,** so later
  updates never prune them: remove them by hand once no link leads to them.

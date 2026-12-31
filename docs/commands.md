# Commands

Every command accepts `-C DIR`. The commands of `forjen runs` and `forjen engine` that read history or
speak to a queue also accept `--remote MACHINE`, which asks another machine instead of this one (see
[`runs` and `engine`](#forjen-runs-listshowexplainlogsexportimportobservecancelprunesynccurrent) below).
Exit codes are the contract:

| Code | Meaning |
| --- | --- |
| `0` | pass / done |
| `1` | the change made something worse, or a required check failed |
| `126` | FORJEN could not judge or could not act. Never a pass |

`forjen run` returns the exit code of the command it ran.

A reader that stops reading (`forjen runs list | head -1`, a closed terminal) changes neither the work nor
the code: what is left to print is dropped, the command finishes what it was doing, a run is supervised and
recorded to its end, and the exit code is the one the command would have had. So `forjen verify | head`
is still `1` when the change made something worse. A command that follows (`runs logs --follow`,
`lab live --follow`) ends with `0` at the first line nobody reads. Any other failure to print, a full disk
under a redirection for one, is still an error that stops the command; only what `forjen run` passes on
from its command is not, because the log has it whole. With `--remote`, the code is what the program that
reaches the other machine ends with.

## `forjen check [--fresh] [--head REV] [--coverage FILE] [--json]`

Reads the repository and reports: stacks, the commands it found (none is run), the kinds of
verification that are missing, code size per language, debt (what is over its limits today), hotspots
(over the limits *and* changing often), how each measure is spread over the product code (the value
half of it, nine tenths and 99 in 100 stay within, and the largest: what a limit would cost before it
is set), the longest groups of repeated logic, the files that import each other in a circle, the
state of the harness and what it could not see. Works outside git. Always exits `0` unless it cannot
read the directory. `--fresh` analyzes every file again instead of reusing the analysis cache.

`--head REV` reads the repository as it was at that commit, from git, without checking it out: the
same report for any point of the history (how recent the changes of a hotspot are is still counted
from the current history).

`--coverage FILE` (coverage.py JSON or LCOV) adds to the debt the functions whose complexity against
their coverage is over the `crap` limit, in product code. A report that names none of the measured
files is said, not read as "nothing is risky". What every session of an agent carries here is always
reported, by file: see `session-load` in `forjen explain`.

## `forjen init [--mode versioned|local] [--agents a,b] [--dry-run] [--yes]`

Writes a profile (if there is none) and the files each agent reads. Shows the plan first. Without a
terminal it needs `--yes`. Existing files are extended (a marked block, a hook entry), never replaced;
a file FORJEN does not own is kept and reported. See [harness.md](harness.md).

## `forjen verify [--base REV] [--head REV] [--only CHECK]… [--static] [--fresh] [--profile FILE [--profile-sha256 HEX]] [--coverage FILE [--base-coverage FILE] [--only-coverage]] [--json]`

The verdict on the current change: uncommitted work if there is any, else `HEAD`, against the
merge-base with the integration branch.

- `--static`: quality and policy only. Runs none of the project's commands. Fast enough for a hook.
- `--only CHECK`: a partial run. Certifies nothing.
- `--fresh`: ignore remembered passes and certifications, and analyze every file again instead of reusing
  the analysis cache (what is found is still kept).
- `--head REV` (with `--static`): judge a commit from history instead of what is checked out. Nothing is
  checked out and nothing is written. This is how a past change is replayed, for instance to compare
  FORJEN with another gate before adopting it.
- `--profile FILE`: the profile to use where the repository has none of its own, instead of the one
  local mode keeps. A repository's own `forjen.toml` always wins.
- `--profile-sha256 HEX` (with `--profile`): the SHA-256 the file must have. A file with other bytes is
  not read as a profile: the verdict is *unable to judge* (exit `126`). For a pipeline that generates the
  profile and must be sure the one judged is the one it wrote. The file is checked whenever it is named,
  also where the repository's own profile is the one that judges.
- `--base REV`: compare with this commit.
- `--coverage FILE`: also judge `crap` and `diff-coverage` with this coverage report (coverage.py JSON,
  or LCOV; the format is told from the first character). Without a report coverage is not judged.
  Paths in the report are read relative to the repository root. A report that cannot be read or is not
  coverage data makes the verdict *unable to judge* (exit `126`), never a pass. A report that names no
  file FORJEN measures is reported under "Not seen". A run that was given a report is never answered from
  an earlier certification.
- `--base-coverage FILE`: the report the base's own run produced. With it, a function whose coverage fell
  from what the base measured is judged too, even if the change did not touch it.
- `--only-coverage`: judge only `crap` and `diff-coverage`, and run nothing of the project.
- The profile can name the reports once, under `[coverage]`; the flags take precedence
  ([profile.md](profile.md#coverage)).

A full pass on a clean commit is recorded as a certification of that commit's tree.

On GitHub Actions (`GITHUB_ACTIONS=true`) each finding is also printed as an annotation at its file and
line (an error when it blocks, a warning when it is noted), and the verdict, the findings and the
checks are appended to the summary of the job. With `--json` only the summary is written: the output
stays one document.

## `forjen mutate [--base REV] [--profile FILE [--profile-sha256 HEX]] [--json]`

Selective mutation testing of the critical functions the profile declares under `[mutation]` (see
[profile.md](profile.md#mutation-testing)). For each function FORJEN breaks the code one small way at a
time, in a disposable copy of the working tree, and runs the target's `test` command: if it still
passes, the tests did not notice the break (the mutant *survived*).

- Without `--base`, every declared function is mutated. With `--base REV`, only the declared functions
  whose lines the change edits (uncommitted work included), plus the functions that a declared one
  calls directly or through up to three calls and that the change edits: in its own file (`f()`,
  `self.f()`, `Class.f()`) and in the files of the repository its file imports, so a helper extracted
  to another module stays under the tests of the function that calls it ([what is followed and what is
  not](limitations.md)). A declared function that `REV` had at its path and the head no longer has is a
  finding (`critical function … left …`): the declaration must move with the code.
- With `--base`, what `REV` declared governs as well. The score each function is judged by is the
  higher of `REV`'s `min_score` and the head's, so a change is not judged by a score it lowered itself. A
  function `REV` declared that is still in its file and that the change no longer declares fails the
  change (`critical function … is still in … and this change stopped declaring it`) without running
  anything: its test command is `REV`'s, and nobody approved it here. A function stops being critical in
  a change of its own that touches only the profile and says who decided it
  ([profile.md](profile.md#which-profile-applies)).
- The commands are the repository's own, so `forjen mutate` refuses (exit `126`, nothing runs) until
  they are approved, like `verify`. The `test` of each target is part of what `forjen trust` shows and
  fingerprints.
- Which profile judges: the repository's own `forjen.toml`, else the one local mode keeps beside the git
  data. `--profile FILE` names it instead, for a repository that keeps none of its own: the file is read
  once and it alone declares the functions, the scores and the tests; the local profile is not looked at,
  and neither is a `forjen.toml` the base commit had (what a base declared governs a repository's own
  profile, which a change can lower; a profile named from outside is not the change's to lower).
  A repository that has a `forjen.toml` in its working tree, committed or not, is not judged by another:
  with `--profile` the command refuses (exit `126`, nothing runs) instead of choosing between the two.
  `--profile-sha256 HEX` also requires the file to have exactly those bytes, so a file rewritten after
  its author wrote it is refused, not obeyed. The report says which profile judged (`profile.source`:
  `repository`, `local` or `given`, and `profile.sha256`), so whoever asked can check it.
- Every distinct `test` runs once without a mutant first (the baseline). If it fails, nothing can be
  judged: exit `126`. A mutant gets `10 × baseline + 5 s`; one that hangs or times out counts as killed.
  A mutant that makes the file stop parsing is skipped and not counted (`skipped` in the report).
- Each function is judged alone: its score (killed over mutants, three decimals) must not be below
  `min_score`. A declared function that has no mutant, or that the file does not have, fails too.
- Output: one line per survivor, `path:line: [mutation] <function>: the tests still pass with
  <description> (<operator>)`, a line per failed function, and a summary on stderr. `--json` prints the
  `mutation-report` document (`forjen schema mutation-report`). Exit `0` pass, `1` fail, `126` could not
  judge.

It costs one process per mutant, so it is a command for CI or for a change to critical code, not for
every save; it is not part of `verify`. Run it next to it:

```sh
forjen verify
forjen mutate --base origin/main
```

Operators (how the code is broken) are data in the `[mutation]` section of each language definition of
the core pack (`forjen schema language`). Mutants come in this order: the nodes of the function body in
document order, and on each node the operators in the order the definition lists them.

## `forjen certified [REV] [--json]`

Exit `0` if the tree of `REV` (default `HEAD`) has a certification on record, `1` if not. The same tree
reached through a rebase or a merge is the same certification.

## `forjen trust [--yes] [--fingerprint ID] [--profile FILE [--profile-sha256 HEX]] [--revoke] [--json]`

Lists the commands the profile would run, with the fingerprint that identifies exactly those commands,
and records your approval for this repository on this machine. The approval ends when any command,
working directory or canary changes.

The approval is a person's, and who may give it depends on who asks:

| Who runs it | `forjen trust` | `--yes` | `--fingerprint ID` |
| --- | --- | --- | --- |
| A person at a terminal | asks, and takes the answer | approves | approves if `ID` is the fingerprint shown |
| A script or a pipeline (no terminal) | refused | refused | approves if `ID` is the fingerprint shown |
| An agent (Claude Code, Codex) | refused | refused | refused |

- In a pipeline, a person reads the commands once and writes the fingerprint into the pipeline's
  definition. When a command changes, the fingerprint no longer matches and the job stops until a person
  reads the new commands and updates it, in a change that goes through review like any other.
- An agent is recognised by the marker it sets in its environment. A person who works through an agent
  approves in a terminal of their own.
- `--json` alone approves nothing: it prints the state (`approval` schema: fingerprint, whether it is
  approved, how and when, the commands, and which profile they are of) and exits 0 when approved, 1 when
  not.
- `--profile FILE [--profile-sha256 HEX]` shows and approves the commands of that file, under the same
  rules as `forjen mutate --profile`: for a repository that keeps no profile of its own, and refused
  (exit `126`) where it has one or where the file is not the bytes asked for.
- Every approval, withdrawal and refused attempt is appended to `approvals.jsonl` in FORJEN's home, with
  who asked and how. See the [threat model](threat-model.md) for what this does and does not prevent.

## `forjen measure FILE… [--json]`

The numbers behind a finding: every function and class FORJEN sees in the files, with its code lines,
complexities, nesting and parameters. Nothing is judged. Useful to see why a limit was crossed and to
compare FORJEN with another tool.

## `forjen backtest [--last N] [--profile FILE] [--json]`

What the static gate would have said about each of the last `N` commits (20 by default), each judged
against its first parent. Nothing is checked out and nothing of the project runs. It is how a policy
is calibrated on a project's own history before it blocks anything: how many commits would have been
stopped, and by which rules. Always exits `0`; `--json` prints the `backtest-report` document.

## `forjen explain [RULE]` · `forjen guide NAME`

The remedy for a rule; a guide. Both come from the packs. The guides: `start`, `improve`,
`maintain` and `evolve` for a kind of work (each also installed as a skill for the agents:
`forjen-evolve` walks the [lab](lab.md)'s cycle from evidence to a person's publication), and
`architecture`, `design`, `testing`, `security`, `observability`, `regressions` and `harness` by topic,
read on demand.

## `forjen update [--worktrees] [--dry-run] [--yes]` · `forjen rollback` · `forjen uninstall [--purge] [--dry-run] [--yes]`

`update` brings managed files to the content of the installed version, keeping edited ones. With
`--worktrees` it does so in every working tree of the repository, each by its own profile, and goes on
past one that cannot be updated (exit `126`, naming it).

Commands that change what FORJEN manages in a repository take turns: one started while another is at
work waits for it up to a minute, then gives up without changing anything.
`rollback` undoes the last change FORJEN made to this working tree; a file changed since is left alone.
`uninstall` removes what the lock lists and nothing else; `forjen.toml` is yours and stays. `--purge`
also removes the local-mode profile and the evidence kept for the repository.

## `forjen run [OPTIONS] -- COMMAND…`

Runs a command as a supervised run of the machine's [execution engine](engine.md): it waits until the
machine has room, its output goes to your terminal and to the run's log, what it used is measured, and
everything it started is stopped when it ends. One argument is given to `sh -c`; several are executed
as they are.

| Option | Meaning |
| --- | --- |
| `--profile NAME` | The resource profile (`forjen engine profiles`). Default `heavy` |
| `--light` | Do not wait for room. Same as `--profile light` |
| `--label NAME` | How the run is named in the history. Default: the command's first word |
| `--priority low\|normal\|high\|urgent` | Its place in the queue |
| `--exclusive GROUP` | Runs that name the same group never overlap |
| `--key KEY` | What a pass proves: a second run with the same key, on the same content (one commit and the same uncommitted changes), waits for the first and reuses its pass. A run on other content runs; outside a repository the key alone decides |
| `--queue-timeout S` | Give up when there is no room after this long (exit `75`) |
| `--timeout S` | Stop the command after this long (exit `124`) |
| `--stall-timeout S` | Stop it after this long without using the CPU (exit `124`) |
| `--min-workers N`, `--max-workers N` | Bounds on the width it is admitted with (`FORJEN_WORKERS`) |
| `--test` | The command is a test runner: when it fails, tests failed |
| `--retries N` | Try again when the machine failed and not the command |
| `--report FILE` | Write how it ended as JSON (`run-report` schema) |

Exit code: the command's own when it ran; `75` no room within the wait (also: stopped to give way to
memory pressure, when the machine's `under_pressure` is `"shed"`), `124` time limit, `125` rejected or
lost, `126` could not start, `143` cancelled, `130` interrupted. While it waits, the reason
is printed once each time it changes. Ctrl-C, `SIGTERM` or `SIGHUP` cancels the run and stops everything
it started; `forjen run` still waits for that and writes its report (exit `130`). Asked again, it leaves at
once without the report, and the run is cancelled all the same. The same request heard twice within a
second (a signal sent to the whole process group and handed on by a parent) counts once.

## `forjen runs list|show|explain|logs|export|import|observe|cancel|prune|sync|current`

The history of runs on this machine, or, with `--remote MACHINE`, on another one.

- `runs list [--repo R] [--state S] [--class C] [--since HOURS] [--session ID] [--check ID] [--parent RUN]
  [--open] [--limit N] [--cursor NEXT] [--json]`: the runs that match, newest first. A repository is named
  by its path or the end of it. A full page of `--json` carries `next`; `--cursor NEXT` gives the page
  after it, older runs, without one lost or repeated.
- `runs show RUN [--json]`: everything about one run: who asked, on what code, its events,
  measurements, resources, incidents and the runs it started. A run is named by its identifier or the
  beginning of it.
- `runs explain RUN [--json]`: why it ended as it did, with the evidence, and what is not known.
- `runs logs RUN [--follow] [--tail BYTES] [--json] [--after SEQ]`: what it printed, also while it is
  running. Each JSON record carries `seq`; `--after SEQ` starts after that record, so a reader that lost
  its connection resumes without a line lost or repeated. A run
  that `runs sync` brought from another machine has its log there: it is read from that machine when this
  queue declares exactly one machine with that run's `origin`; otherwise the command says where the log
  is and exits `1`.
- `runs export [--since HOURS] [-o FILE]` and `runs import FILE`: merge the history of machines.
  Importing twice adds nothing.
- `runs observe FILE`: record a run another system made (`external-run` schema).
- `runs cancel RUN`: stop a run, or take it out of the queue.
- `runs prune`: apply the retention of this machine now.
- `runs sync [NAME…] [--since HOURS]`: bring the finished runs of the named machines (without a name,
  every machine this queue declares) into this history. By default it asks for what is new since the last
  sync; `--since` says how many hours back. Logs stay on the machine that wrote them. It imports only
  runs whose `origin` equals the `origin` declared for that machine (when one is declared), and clamps a
  finished time ahead of now to now. Exit `1` if any machine failed to answer; the others are still
  brought.
- `runs current`: print the identifier of the run the calling process belongs to and exit `0`; exit `1`
  and print nothing when it belongs to none. It is proven by the process's ancestry (the process or one
  of its ancestors is a command or a recorded process of an open run), never by `FORJEN_RUN_ID`, which
  anyone can set.

`--remote MACHINE` sends `runs list`, `show`, `logs`, `explain`, `export` and `cancel`, and `engine status`,
`snapshot`, `profiles`, `operate`, `pause` and `resume`, to the machine of that name declared under
`[engine.remotes.NAME]` in this queue's settings (its `config.toml`, or `/etc/forjen/config.toml` for the
machine's queue), and prints what its FORJEN answers, with its exit code. An answer larger than 256 MiB is
refused. Any other command refuses it (exit `126`). FORJEN opens no connection of its
own: the machine's `command` (for example `ssh`) is what reaches it. See
[engine.md](engine.md#one-history-across-machines).

## `forjen engine status|snapshot|reservations|profiles|reconcile|pause|resume|operate|maintain|schedule`

- `engine status`: the machine as admission sees it, what each profile would get now, and the open
  runs. `engine snapshot` is the same as one JSON document (`engine-snapshot` schema) and changes
  nothing, not even a ledger that does not exist yet. The snapshot's `queue` says which directory
  answered (`dir`), whose it is (`scope`: `machine`, `user` or `isolated`) and, in `foreign`, the runs of
  other FORJEN queues seen on the machine.
- `engine profiles`: the resource profiles of this machine.
- `engine reconcile [--json] [--adopt]`: close the runs whose supervisors died, release what they
  provably left behind, and list what exists that nobody registered. Where somebody else may write the
  ledger (a queue the machine shares), it signals only a process whose own environment names the run,
  and reports the others
  ([engine.md](engine.md#when-a-supervisor-dies)). `--adopt` takes over a queue that another machine left
  with runs open: they are closed as `abandoned`, all or none. Only for a queue whose other machine no
  longer uses the directory ([engine.md](engine.md#one-queue-per-machine)).
- `engine maintain [--json] [--quiet] [--every SECS]`: the periodic work in one pass: close what died,
  release what it provably left, apply retention, compact the ledger. Safe at any moment and by several
  at once. `--quiet` prints nothing when there was nothing to do; `--every` records that something calls
  it that often, so that `doctor` can say when it stops arriving.
- `engine schedule install [--every 300] [--binary PATH] [--user NAME]`, `status [--user NAME]`,
  `remove [--user NAME]`: have the machine's scheduler call `engine maintain --quiet --every N` (launchd
  LaunchAgent `dev.forjen.maintain` on macOS; systemd `forjen-maintain.service` and `.timer` on Linux, in
  the user's units or, as root, system units in `/etc/systemd/system` named
  `forjen-maintain-NAME.service` and `.timer`, one pair per user, with `--user NAME`). `--every` is from
  60 to 86400 seconds. `--binary` must be a full path without quotes, `%`, `$`, a backslash or control
  characters, and `--user` a plain user name; anything else is refused. `status` exits `1` when
  maintenance is scheduled and late. See [engine.md](engine.md#periodic-maintenance).
- `engine pause [--minutes M]` and `engine resume`: hold new admissions. Runs already going continue.
- `engine operate ACTION [--run RUN] --id ID [--params JSON] [--json]`: one operation (`cancel`,
  `withdraw`, `suspend`, `continue`, `priority`, `pause`, `resume`) with an identifier chosen by the
  caller: asking twice does it once (`engine-operation` schema). Exit `1` when it is refused.
- `engine reservations`: what this engine holds, for another engine of the machine to count.

`engine status`, `snapshot`, `profiles`, `operate`, `pause` and `resume` also take `--remote MACHINE`.

## `forjen resource register|tempdir|release|list`

What a run creates outside its own processes. See [engine.md](engine.md#resources).

- `resource register --kind K --name N [--memory-mb M] [--disk-mb D] [--tmpfs-mb T] [--run RUN]
  [--note TEXT]`: puts it on the books of the run (by default the one this command is inside) and prints
  the token to store on the resource itself. Each figure is in its own dimension and counts against its
  own measure: `--memory-mb` is what its processes will hold (counted against memory), `--disk-mb` the
  storage it will take on disk (against free disk), `--tmpfs-mb` the storage it will take in tmpfs
  (against memory, as tmpfs lives in memory). A figure left out reserves nothing.
- `resource tempdir [--run RUN]`: creates a private directory that is removed with the run.
- `resource release --kind K --name N`: says you removed it yourself. Believed only if its adapter
  sees it gone: an adapter that cannot look right now (its service is down) has not seen that, and
  the resource stays on the books. For a kind this machine has no adapter for, your word is all
  there is, and the record says so.
- `resource list [--all] [--json]`: what is registered and not released, with what each reserved and
  what its adapter measured, by dimension.

## `forjen doctor`

Checks git, history depth, the integration branch, the profile, consent, the programs the checks need,
the harness version, and the machine: which queue it uses and whose it is (`machine`, `user`, or apart
through `FORJEN_ISOLATED_ENGINE`), whether periodic maintenance is scheduled and arriving, runs of other
FORJEN queues on the same machine, cores, memory, slots, what is running or waiting. It reports as
problems a `config.toml` left inside the machine's shared queue (it is not read) and, on a user's own
queue, a `/proc` mounted with `hidepid`, where another user's queue cannot be seen. It names every
exception and quarantine that has expired (a problem: it allows nothing and is to be removed or decided
again), that is dated after today, or that ends within 14 days. Exit `1` if something needs attention.
`--json` prints the `doctor-report` document: each check with `ok` and its text.

How FORJEN itself is installed comes first: its version, the method (`homebrew`, `cargo`, `standalone`,
`unknown`, read from the resolved path of the binary), its path, and for a standalone installation the
link that leads to it and the previous version kept. With a profile, each tool it requires
(`[tools.<name>]`) is judged as `forjen tools check` judges it. No network.

## `forjen self check|update|rollback`

The FORJEN binary, apart from the files it manages (`forjen update`, `forjen harness update`).

- `check [--json] [--refresh]`: one request to `https://api.github.com/repos/luisfarfan/forjen/releases/latest`
  (3 s, through `curl`; `GITHUB_TOKEN` is sent to GitHub's API only), cached for an hour in
  `$FORJEN_HOME/self-check.json`. Prints the installed and latest versions and the command that updates this
  installation; `--json` prints the `self-check` document (`"schema": "forjen.self-check.v1"`). Exit `0`
  when the check worked, even with an update available; `2` offline.
- `update [--version X] [--dry-run] [--yes]`: a Homebrew or cargo installation is never touched: the
  manager's command is printed and, with `--yes`, run (its exit code is returned). A standalone one
  (`<root>/<version>/forjen` behind a symbolic link in `FORJEN_BIN_DIR`, `~/.local/bin` or on `PATH`)
  downloads the release archive and `SHA256SUMS` (the archive's own `.sha256` for releases before 0.7.0),
  refuses an archive whose SHA-256 differs, checks its build provenance with `gh attestation verify` when
  `gh` is on `PATH` and signed in (required with `FORJEN_REQUIRE_ATTESTATION=1`), unpacks it beside the current version,
  runs `<new> --version`, and moves the link in one rename. The current and previous versions are kept;
  older version directories under `<root>` are removed. Recorded in `$FORJEN_HOME/self/history.json`.
  Already at the version: nothing to do, exit `0`. Refused with exit `3` while the engine has runs open.
  Nothing else of FORJEN's state, configuration, evidence or logs is touched.
- `rollback [--dry-run] [--yes]`: moves the link back to the version `update` replaced, once it answers
  `--version`. Homebrew and cargo keep no previous version: it says how to install one.

`FORJEN_RELEASE_API` and `FORJEN_RELEASE_DOWNLOAD` point at another copy of the releases (a mirror, or a
directory as `file://`).

## `forjen tools check [--online] [--json]`

The tools the profile requires (`[tools.<name>]`, see [profile.md](profile.md#tools-the-harness-requires)):
each found on `PATH` and its `--version` judged against the requirement. `--online` also asks each tool
for its latest release (`<tool> self check --json`). Exit `0` all met, `1` one missing, too old or with no
version to judge. `--json` prints the `tools-report` document.

## `forjen pack list|show NAME|save NAME|add DIR|lint DIR or NAME|history NAME|rollback NAME`

See [harness.md](harness.md#packs). `lint` exits `1` on an error (with `--strict`, on a warning too);
`--json` prints the `pack-lint` document. `list --json` prints `pack-catalog`, `history NAME --json`
prints `pack-history`.

## `forjen fleet status|apply [--manifest FILE]`

See [harness.md](harness.md#versions-and-fleets). `status --json` prints the `fleet-report` document.

## `forjen harness init|discover|inventory|import|resolve|validate|plan|status|update`

An organization's harness: see [harness-spec-v1.md](harness-spec-v1.md) and
[first-organizational-harness.md](first-organizational-harness.md).

- `init DIR --org NAME [--with github,gitlab,claude,codex,rein] [--dry-run] [--yes]` writes the harness
  root (`harness.toml`, `fleet.toml`, `packs/NAME/`, `README.md`, `harness.lock`). A file already there is
  kept.
- `discover ROOT [--json]` reads a workspace and runs nothing: each repository's identity
  (`git:<root commit>`), technologies, agent files and their class, and the conflicts. Prints the
  `harness-discovery` document. Exit `0` all read and no conflict, `1` an unresolved conflict, `126` a
  repository could not be judged.
- `inventory [ROOT] [--json] [--history REPO]` reads each repository under ROOT (default `.`) and runs
  nothing: stacks, package managers, workspaces, tasks with the tools each runs, test suites, CI,
  services and policy files, with every file read and its sha256. Each task and suite is `resolved`,
  `unknown` (with the remedy: a stack of the organization's pack) or `discovered`, and `verified` when this
  machine's ledger holds a passed run of it. Says whether each inventory is `new`, `changed`, `unchanged`
  or `unrecorded`; `--history` lists the versions `update` recorded. Prints the `inventory-report`
  document. Exit `0`, `126` a repository could not be judged. See
  [harness.md](harness.md#what-each-repository-is-made-of-the-inventory).
- `import ROOT [--dry-run] [--yes]` (in the harness root) adds the repositories to `fleet.toml` and copies
  their `portable` skills, rules and commands into the pack. Nothing is written to the repositories.
- `resolve ID take=REPO|skip|rename=NAME [--reason TEXT] [--dry-run]` records a `[[resolution]]`.
- `validate [--root DIR]… [--json]`, `plan [--root DIR]… [--json]` and `status [--root DIR]… [--json]`
  write nothing and print the `harness-report` document. `validate` exits `1` on a conflict or a
  contradiction, `plan` exits `1` when `update` would change something or a repository moved; both `126`
  when not judged.
- `update [--root DIR]… [--worktrees] [--dry-run] [--yes]` refreshes the root, installs the
  organization's packs into its namespace, runs `forjen init` where a fleet entry says `adopt`, brings
  lagging repositories up to date, rewrites the path of a moved one and records each repository's
  inventory when it changed (`$FORJEN_HOME/orgs/<org>/inventory/`). A repository that fails is
  reported and the others go on (exit `1`). It never commits, pushes or fetches. Undo with
  `forjen rollback`.

The active organization is `FORJEN_ORG`, else the repository's `[harness] org`, else the harness root's;
two that differ are exit `126`. See [harness-spec-v1.md](harness-spec-v1.md#namespaces).

## `forjen pipeline discover [DIR]… [--json]`

What the CI/CD of one or more repositories declares, read as text: GitHub Actions and GitLab CI
pipelines, their triggers, jobs, order, matrices and steps, and what each step runs (a task of
`mise`/`make`/`npm`/`just`, a script, an action), each reference resolved or listed as unknown with its
reason. Repositories read together resolve each other's actions and workflows. Nothing is run or fetched.
`--json` prints the `pipeline-map` document. See [engineering-flow.md](engineering-flow.md).

## `forjen lab ingest|snapshot|analyze|perf|flow|live|observe|velocity|bottlenecks|experiment|experiments|export|import|opportunities|propose|proposals|evaluate|review|publish|suite|extend`

See [lab.md](lab.md). `analyze --json` prints the `lab-report` document, `perf --json` the `perf-report`,
`experiment --json` the `perf-experiment-result` (the experiment file is a `perf-experiment`),
`experiments DIR --json` the `perf-experiment-list`, `bottlenecks [--since-days N] [--experiments DIR]
--json` the `bottleneck-report`,
`opportunities --json` the `lab-opportunities` (stderr says how many sequences the limit left out) and `proposals --json` the `lab-proposal-list`; the store
keeps `lab-session`, `lab-inventory`, `lab-proposal`, `lab-evaluation` and `lab-review` documents.
`snapshot [--agent claude|codex]` records what a session can use from the JSON a session-start hook
gets on stdin (FORJEN's own hook already does it); it never fails and does nothing where the lab is not
in use. `evaluate` exits
`0`, `1` or `126` like a verification; `experiment` exits `126` when a side has too few runs,
`experiments` when a file of the directory is not an experiment, and
`extend` when the program waits for answers (`--resume DIR` goes on).

`export [--since-days N] [--out FILE] [--repo NAME]...` writes the sessions kept here, one JSON document a
line. `--repo` is repeatable and matches a session's `repo` (the repository's directory name) exactly; with
one or more, only those repositories' sessions are written and a session that names no repository is left
out. Without `--repo` every session is written. stderr says how many were exported and, with `--repo`, how
many the filter left out. `import FILE` merges into the active namespace (see
[Namespaces](harness-spec-v1.md#namespaces)).

`ingest --source rein [--rein-root DIR]… [--rein-log-dir DIR]` reads a planner's records (REIN's gate
logs and ship states) into the lab; `flow [--since-days N] [--parallel N] [--json]` prints the
`flow-report`, `live [DIR]... [--follow] [--since-hours N] [--json]` the `live-flow` (what is being
developed now; a harness root stands for its fleet), `observe [FILE]` keeps the `delivery-observation`
lines a provider's adapter wrote, and `velocity [DIR] [--branch B] [--release-tags GLOB] [--json]` the `velocity-report`. See
[engineering-flow.md](engineering-flow.md).

## `forjen schema [NAME] [--json]`

Prints a JSON Schema. Without a name, the list; with `--json`, the `schema-index`: FORJEN's version, each
document with its version and the digest of its schema, and which command prints which. See
[contracts.md](contracts.md).

## Machine configuration

The settings are a `config.toml`, optional. Which queue they belong to does not depend on `FORJEN_HOME`,
`XDG_STATE_HOME` or `$HOME`: the queue is the directory `/etc/forjen/engine.toml` names for every user of
the machine, or else `.local/state/forjen` in the home the user database gives the user, or the directory
`FORJEN_ISOLATED_ENGINE` names for a queue apart, which a machine that declares its queue allows only with
`isolation = "allow"` (`forjen doctor` prints the queue). A user's own queue and a queue apart read
`config.toml` in the queue's directory. The machine's queue reads `/etc/forjen/config.toml` only, which
must be root's and writable by nobody else, in a directory that is root's too; a `config.toml` inside the
shared queue is not read. `FORJEN_HOME` places only the user's trust decisions, local packs and scratch
copies. See [engine.md](engine.md#one-queue-per-machine).

The `[engine]` table and everything under it is described in [engine.md](engine.md#configuration).
The `[admission]` table of the first version (`enabled`, `heavy_slots`, `min_free_mb`,
`max_wait_secs`) is still read and means the same.

`FORJEN_TODAY=YYYY-MM-DD` fixes the date used for expiries, for reproducible runs. A verification
judged as of a given day says so and certifies nothing: on an earlier day an exception that ended is
alive again.

## The analysis cache

`verify` and `check` keep what the analyzer found in each file under
`${FORJEN_CACHE_DIR:-${XDG_CACHE_HOME:-~/.cache}/forjen}/analysis/v1/`, so that the next run does not
parse the same bytes again. An entry is keyed by the language definition (with the version of FORJEN),
what in the path changes the result (the grammar an extension selects, `__init__.py`), the limits the
analyzer ran with and the file's bytes, so a hit is exactly what analyzing would give: nothing is trusted
by file name or date. Entries are written atomically; any trouble with the cache (a corrupt entry, a
read-only or full disk, no home directory) is a miss, never an error. A file that could not be analyzed
is not kept.

- `--fresh` ignores what is kept (and writes what it finds).
- `FORJEN_CACHE=off` neither reads nor writes it.
- The directory is bounded: 512 MiB by default (`FORJEN_CACHE_MAX_MIB` changes it). Past the cap the
  oldest entries, by modification time (a hit refreshes it), are removed, at most once per process and
  only after a run that added entries; a size estimate kept next to them says when the directory needs
  to be scanned at all. Deleting the directory is always safe.

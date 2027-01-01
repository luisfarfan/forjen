# The improvement lab

`forjen lab` answers two questions from what already happened on a machine, without asking a model:
**where does the agents' work lose time or fail**, and **which skills should change**. It reads the
transcripts agents write anyway and the engine's history of runs, keeps numbers and the shapes of
commands, and turns what it finds into proposals that a person judges before anything reaches a
repository.

The lab never changes a skill an agent is using. A change goes, in order, through a proposal kept apart,
an evaluation by cases a person wrote, a review by a person who did not write it, and a publication into
the **source** of a pack under a new version. From there it reaches repositories the way any version of a
pack does: `forjen pack add`, then `forjen update` or `forjen fleet apply`, and back with
`forjen pack rollback`.

Everything is kept in `$FORJEN_HOME/lab/`, on the machine. No token is spent unless a person declared an
extension that spends them, under its own budget.

```
transcripts ─► ingest ─► sessions ─┐
engine ledger ─────────────────────┼─► analyze ─► findings (measured | association)
                                   └─► opportunities ─► propose ─► evaluate ─► review ─► publish ─► pack source
                       extensions (SkillOpt-Sleep, SkillLens) ─┘        ▲                 (person)
                                                             suites (kept outside every pack)
```

## What is read, and what is kept

| Source | Where | What is kept |
| --- | --- | --- |
| Claude Code | `~/.claude/projects/<project>/<session>.jsonl` (or `$CLAUDE_CONFIG_DIR`) | per session: models, turns and tokens per model, tools called and their errors, skills used, the shape and kind of each shell command with its duration and outcome, edits, outcome |
| Codex | `~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl` (or `$CODEX_HOME`) | the same |
| A log of skill uses | `--skill-log FILE`, one JSON object per line: `ts`, `skill`, `session`, `repo`, `via`, `version` | each use, added to the session it happened in |
| The engine | the machine's ledger, read only | every run that ended: queue and run time, state, class of failure, evidence key |
| The skills available | where a session worked (`.claude/skills`, `.agents/skills` of its repository) and the user's (`~/.claude/skills`, `~/.codex/skills`): recorded **when the session starts** by FORJEN's session-start hook (`$FORJEN_HOME/lab/inventory/`, only where the lab is in use), else looked at when the session is read | each skill's name, the digest of its `SKILL.md`, the pack FORJEN wrote it from and that pack's version (from the repository's lock), and whether the repository or the user gave it; never its text |

**Never kept:** prompts, answers, file contents, the output of a command, file paths, the values in a
command, branch names. A command is kept as its **shape**: the program, its subcommands and a task's name
(`cargo test`, `git rebase`, `pnpm run test:unit`), never an argument, an option's value, a URL or a
variable's value. A word is kept only when a table of FORJEN has it: programs in common use, their
subcommands, the words tasks are usually named with. So `git add src` is `git add`, `make deploy-acme` is
`make`, and a program no table has (an organization's own tool, `./deploy.sh`), like the body of a
here-document, is `(script)`. What 0.13.0 and earlier kept beyond that is left out whenever it is read, and
the next `lab ingest` writes `sessions.jsonl` without it (`lab ingest --source rein`, `gates.jsonl`); no session is
lost. Its kind stays when an option gave it (`git pull --rebase`), and is worked out again when a dropped word
did. `lab propose` refuses an entry of a list that still names such words; a proposal already drafted keeps the
text it was written with. A working tree and a branch are kept as digests: sessions in one
of them are told apart without naming it. The repository is the name of the directory that holds its git
data, and nothing outside a repository. What is kept passes once more through the engine's redaction, in
case a shape ever held a value.

`lab ingest` reads each transcript once (a file that has not changed is not read again), the newest
first, within a budget: `--since-days` (30), `--max-files` (2000) and `--max-mib` (512) per run. What does
not fit is left for the next run, and said so. Sessions that ended more than `--keep-days` (180) ago are
let go, with the memory of the files they came from. A use of a skill that both the transcript and the
skill log recorded (within five seconds) counts once; two uses apart in time are two.

With an organization active, the skill log obeys the same isolation as the transcripts. A log line names a
repository, not its working directory, so whether that repository is the organization's cannot be decided
from it: a use joins only a session this organization's lab already keeps (read from a transcript that
passed the filter, or kept by an earlier run), and a use that would start a session of its own is left
out and counted (`N use(s) of skills from the log left out: not this organization's`). With none active,
every use is folded as before.

**Where a session belongs once its directory is gone.** A working tree is often removed (a worktree
deleted when its task ends) before its transcript is read. The record `forjen lab snapshot` takes as a
session starts holds, besides what it had, its `place`: the organization, the repository's name and its
identity (`git:<root commit>`). A session with such a record is placed by it, wherever its directory went
(`placement: recorded`); a record of another organization's lab never enters this one. Without a record,
a session whose directory is gone is placed only on git's word: its branch was created, by the reflog,
in exactly one repository of the fleet of the organization's harness root (the nearest directory above
the current one whose `harness.toml` names it; its repositories' profiles must name it too), no more than
14 days before the session started (`placement: reflog`). No branch, a branch in several repositories, a
branch no repository of the fleet created (deleted, or of another organization), one created outside that
time, or no harness root found: the session is left out and counted by reason. A path or a name alone
never places a session. What is left out is not taken for processed: it is read again when its transcript
changes, and `lab ingest --recover` reads every transcript in the window again, those an earlier version
took for processed included, without keeping a session twice. Neither the directory nor the branch is
kept, only their digests.

**One redaction.** Everything the lab keeps or shows from outside passes through the same redaction, the
engine's: sessions from any source on their way to the disk (transcripts, the skill log, another
machine's import), the answers kept as an evaluation's evidence, what an extension printed, and every
line a proposal brings (the `secrets` check: a credential fails it, and a doubt is a credential; a
secret's name beside a variable, a placeholder, a path or a word of prose is said, and passes). Each
session is redacted once, where it enters; what is kept is not redacted again.

**Observed or inferred.** A session's `availability` says how what it had is known: `observed`, recorded
as it started (the hook installed by `forjen init` does it; a hook of your own can call `forjen lab
snapshot`, which reads the hook's JSON on stdin), or `inferred`, looked at when the session was read. An
inference is kept only when it was made within two days of the session's end; a record is kept whatever
its age, because it was taken then. Inventories older than `--keep-days` are let go with the sessions.

**Use is not usefulness.** The report counts, per skill, version and pack, the sessions that invoked it,
its invocations, the sessions where it was available and, of those, where that was observed
(`available_observed`). A skill available and never invoked is shown as such, never as useless: a skill
can be read without an invocation, or be needed rarely (a release, an incident). Retiring one is only
proposed over 30 sessions and 60 days that were **observed** to have it **from its own pack** (a skill
of the same name from the user or another pack is another skill), when **no session read** invoked it
(observed or not), never for a skill the pack marks `critical`, and always for a person to decide. An
inference is never evidence for a retirement.

## Performance

`forjen lab perf` reads how the work uses the machines; it observes and changes nothing (no limit, no
pipeline, no check).

- **Runs** of the engine's ledger, by `machine` (a digest of its name), `repo`, `worktree` (a digest),
  `requester` (`agent:claude-code`, `ci:github-actions`, `person`), `namespace` (declared by the
  requester as `namespace` or `workflow`, else the prefix of the label: `rein:verify` is `rein`) and
  `check`: runs, failures, out of memory, timed out, reused evidence, queue and run time (median and 95th
  percentile), CPU seconds, peak memory, the least memory the machine had left and the seconds some task
  waited for memory; the least free disk; what the resources they registered took on disk and in tmpfs
  (the larger of what each was registered to need and what was measured), their temporary directories,
  what is left to clean (runs whose cleanup is pending, resources not released) and the time reuse saved
  (for each reused run, the time of the run whose proof it reused). A measure no run reported is absent,
  never zero. CI's runs are the ones `forjen runs observe` recorded.
- **Sessions** by `machine`, `repo`, `worktree` and the `namespace` of the skills they invoked:
  sessions, hours, tokens, verifications, rebases and their time, commands that ran out of memory.
- **Critical paths**: for a run with children, the chain that decided its length (the child that ended
  last, and so on), with the time spent queued along it.
- **By repository and branch** (the branch as a digest, as sessions keep it): the sessions of agents
  and the worktrees they and the runs used, hours and rebases, the runs FORJEN supervised and those CI
  reported with their failures, REIN's runs (namespace `rein`) and the sessions that invoked its skills,
  and what reuse saved. This is where a branch that rebases often, fails in CI and not locally, or runs
  REIN's verification twice shows as one line.

Several machines: runs travel with `forjen runs export` / `forjen runs import` (the engine's own), and
sessions with `forjen lab export` / `forjen lab import` (a session already here is kept; one that does not
say its machine is refused; the export names this machine for a session kept without one, which was read
here). An import passes the lab's redaction and waits for an ingest under way. Each machine's data stays
told apart by its digest. `lab export --repo NAME` (repeatable) writes only the sessions of the repositories
named, which is how a global lab is split into an organization's namespace
([harness-spec-v1.md](harness-spec-v1.md#namespaces)).

**Experiments.** An experiment is written down before it is read, in a file:

```toml
schema = 1
name = "split-the-suite"
hypothesis = "running the suite in two halves shortens the verification"
metric = "run_seconds"            # run_seconds | queue_seconds | cpu_seconds | peak_rss_mb
min_runs = 10                     # each side, of runs that passed
[baseline]
label = "verify"
until = 1796000000
[candidate]
label = "verify"
from = 1796000000
```

`forjen lab experiment FILE` compares the runs that passed on each side (a selector matches `label`,
`check`, `profile`, `repo`, `machine`, `requester`, `namespace` and a time window; the sides may not
overlap) with the rank-sum test, and pins the result to the digest of the file. With fewer runs than
`min_runs` on a side it says *insufficient evidence* and exits 126; otherwise *no difference* (p ≥ 0.05),
*lower* or *higher*, by which way the test itself says the candidate lies (two sides with the same median
can still differ).

Failures are read too: each side's failed runs (failed, interrupted, out of memory, timed out) against
its passed ones, with Fisher's exact test (`failure_verdict`, `failure_p`). A candidate that is faster
when it passes and fails more often is not an improvement, and the result says both.

`same = ["command", "machine"]` (any of `command`, `machine`, `requester`) keeps the comparison to runs
whose value is one both sides have: a label shared by different commands, or one side run on a faster
machine, is otherwise a confounder posing as an effect. What it leaves out is counted (`not_comparable`),
and with too few runs left the verdict is *insufficient evidence*, never a guess.

It is an observation of runs that happened, not a controlled trial. What it can see that differs between
the sides besides the change is listed as `confounders`: the machines (counted, never named), FORJEN's
versions, the repositories, the requesters, and sides that ran one after the other (whatever else changed
in between is not ruled out). A result with confounders is to be read with them. No pipeline is changed
on the strength of it; that is a person's decision, with enough days of real use behind it.

**What an experiment led to** is written in its file, by the people who run it, under `[record]`; and
what happened once it was adopted is read with `[after]`, a third selector measured against the baseline
as the candidate was:

```toml
[after]                          # the runs once the candidate was the rule
label = "verify"
from = 1797000000
[record]
status = "adopted"               # proposed | running | adopted | rejected | rolled-back
owner = "api"                    # the repository that carries the change: never FORJEN
opportunity = "slow:api:verify"  # the bottleneck it answers (`lab bottlenecks`)
change = "https://…/pull/42"
decision = "adopted by the owner: 31% faster, same failure rate"
rollback = "revert the pull request; the old job is kept for a release"
```

The file, committed in the repository that owns the change, is the record: git keeps its history,
FORJEN reads it and never writes it. An experiment that did not work keeps its file with `status =
"rejected"` and its reasons, so it is not tried again without new evidence. `forjen lab experiments DIR`
reads every `*.toml` of a directory the way `experiment` reads one, each with where it stands; a result
with confounders says it is not a cause.

**Bottlenecks.** `forjen lab bottlenecks` ranks where verification time went, by repository and check
(else label), over the window (`--since-days`, 30 by default). Five measures, each a fact read from the
runs and none a cause:

| Kind | What it adds up |
| --- | --- |
| `slow` | the time the runs took |
| `waiting` | the time they waited for room, the runs given up on in the queue (expired, withdrawn, cancelled) included: they are the worst of the contention |
| `failing` | failed runs of a proof that never passed in the window |
| `flaky` | failed runs of a proof that also passed on the same machine: the same evidence key, or the same clean commit and the same command. Where to look for a check that is not deterministic, not proof of one (the environment may have changed) |
| `repeated` | passing runs of a proof an earlier run on the same machine had already passed. With an evidence key the engine could have reused it; without one (`forjen run` with no `--key`) it could not, and a key is the remedy |

Hours are the runs' own durations added up; `wall_hours` beside them is the time at least one of them was
running (runs that overlap counted once), so a slow check that runs in parallel is not read as days lost.
`commands` says how many different command lines share the name: a label is not an identity, and a
bottleneck of many commands is a family to split before it is a cause. A run that started others (a
parent) is left out where its children are counted, so no time is counted twice. The wait for room
(`queue_seconds`) ends when the engine admits the run; the preparation between admission and start
(`setup_seconds`, a run's own setup) is counted apart; a run another system reported, with no admission
and no start, waited nothing FORJEN saw.

Each has a stable `id` (`<kind>:<repo>:<check>`, a `:` in the repository written `%3A`), the hours, the runs behind it, a confidence by their
number (low under 10, medium under 30, high from 30) and the runs to check by hand. The order is the hours
weighted by confidence (1, 0.6, 0.3). What a fix would cost and what it could break are not measured: the
report says so, and whoever investigates estimates them and says they are estimates. `--experiments DIR`
marks each bottleneck with the experiments of the directory that answer it: by `record.opportunity`, else,
for `slow` and `waiting` only, by a baseline that selects the same repository and check with a metric of
that kind (`run_seconds`, `cpu_seconds` or `peak_rss_mb` for `slow`, `queue_seconds` for `waiting`). A
file of that directory that is not an experiment is listed under `unknowns`; the report is still given.
Runs that name no repository, that ended without a start time, or that ran on uncommitted changes without
a key are counted under `unknowns`.

## Findings

`forjen lab analyze [--since-days N] [--json]` prints totals, the use of each model and skill, and
findings. Each finding has a **basis**:

- **measured**: a count or a duration read from the record. "`cargo test` passed and ran again 6 times
  with no edit in between" is measured.
- **association**: two things that go together, said as such. "Sessions that used `release` ended with
  errors more often than the rest" is an association: it is never presented as a cause, and its remedy
  is to look, not to change.

| Kind | Read from | Says |
| --- | --- | --- |
| `queue-wait` | runs | time spent waiting for the machine, by label |
| `oom` | runs (kills the kernel confirmed); sessions (the output of a failed command says memory) | where memory ends a job |
| `redundant-verification` | sessions | a verification that passed and ran again with nothing changed in between (an edit, or a command that may change the tree, ends the streak; a command that only reads does not) |
| `evidence-reuse` | runs | the same passing verification run again on the same code |
| `rebase` | sessions | sessions that rewrote their branch twice or more |
| `long-command` | sessions | commands that take the most time when they run as they usually do: the median times the runs, with the 95th percentile. A call is timed from the call to its result, which can include a person's approval: a sum would let a few such calls decide |
| `wait` | sessions | fixed sleeps |
| `tool-errors` | sessions | a tool that keeps failing, across sessions |
| `skill-outcome` | sessions | a skill whose sessions end in trouble more than others (association, at least five sessions) |
| `failure-class` | runs | infrastructure failures, timeouts, stalls |

Each finding names its evidence (session or run ids, at most ten) and a fixed next step. A test holds
that no next step weakens a control: the lab looks for time to save, and never in the checks themselves.
At most ten findings of a kind are listed, the largest first; the rest are counted.

## Proposals

`forjen lab opportunities --pack NAME` lists changes the sessions point to:

| Kind | When |
| --- | --- |
| `create` | a sequence of commands repeated in at least five sessions, with two telling steps or more, that no skill of the pack describes |
| `modify` | a skill with a `skill-outcome` finding |
| `consolidate` | two skills whose descriptions share most of their words |
| `retire` | a skill no session used in a window of at least 30 sessions and 60 days |

A step tells when it says what the work was. Moving text and files (`cut`, `cp`), an interpreter (`python3`),
saving to git (`git add`, `git commit`, `git push`) and a check (`ruff`, `cargo test`) are in any session: they
stay in a sequence and do not count as telling. A sequence that shares half or more of its telling steps with
one run by at least as many sessions is the same procedure and is not listed again. At most ten sequences are
listed, those most sessions ran first; the output says how many more there were (on stderr with `--json`).

`forjen lab propose N` drafts one; a draft marks with `TODO(forjen)` what a person has to write, and an
evaluation fails while a mark is left. `forjen lab propose --from DIR --pack P --kind K --skill S` takes a
candidate written by hand (or by an agent). A proposal writes only inside the directories of its own
skills: never a rule, `pack.toml`, a suite or another skill. It records its author (a person, an agent by
its own markers, or an extension) and a digest of its skills as the pack had them (`base`).

### Suites

The cases a proposal is judged by are written by a person and kept **outside every pack**, in
`$FORJEN_HOME/lab/suites/<pack>/<skill>.toml` (`forjen lab suite FILE --pack P`): a proposal cannot change
what judges it.

```toml
schema = 1
skill = "api"
reviewed_by = "platform"          # who reviewed the cases; unreviewed cases are not handed to an extension

[[case]]
id = "keeps-the-errors"
kind = "document"                 # the checks read the skill's own text
[[case.check]]
op = "section_present"
arg = "Errors"

[[case]]
id = "asked-about-errors"
kind = "trigger"                  # should this request lead to this skill? judged by every description
query = "what does this api error mean"
expect = "select"                 # or "avoid"

[[case]]
id = "explains-a-code"
kind = "replay"                   # an agent answers with the skill; the checks read the answer
query = "what does error 42 mean"
[[case.check]]
op = "contains"
arg = "42"
```

The operations are SkillOpt-Sleep's rule judge: `section_present`, `section_contains`, `regex`,
`max_chars`, `min_chars`, `contains`, `not_contains`, `no_refusal`. A case made only of shape checks is
said to prove little. Splits (`train`, `val`, `test`) are a case's own or a stable hash of its id.

### Evaluation, review, publication

`forjen lab evaluate ID [--answers DIR]` judges the candidate as it is on disk:

- **scope**: only the proposal's skill directories; **document**: front matter, `name` equal to its
  directory, a description an agent shows whole, no `TODO(forjen)` left;
- **document-cases** and **trigger-cases** of every suite of the pack (a retirement is judged by the
  suites of the skills that remain). In a skill the proposal does not change, a document case that already
  fails today is said in the detail and does not block; in one it changes, every case must hold.
  The requests of a skill the pack does not have (still a proposal, or retired) are said and do not block either, except for the
  proposal that creates it; those of every skill the pack has do;
- **replay-cases**, only of the skills the proposal changes (all those of a consolidation): a fresh context
  answers from the skill's text and the query alone, so the cases of any other skill cannot change. The
  answers with the skill as it is (`DIR/baseline/<skill>/<case>.md`) and as proposed (`DIR/candidate/...`)
  are compared case by case: mean, difference, 95% bootstrap interval, sign test. Any case that gets worse
  fails. Without answers, replayed cases cannot be judged: exit `126`; neither can a new skill (`create`)
  that has no replayed case of its own;
- **hidden**: characters a reviewer cannot see; **budget**: the pack's budget of descriptions after the
  change, counted as `forjen pack lint` counts it: what each repository of the fleet that receives the
  pack would carry (the fleet is the `fleet.toml` of the harness root above the pack's source, or above the working directory for an installed pack; tags come
  from the fleet entry, or from the repository's profile when the entry gives none). It fails when any
  receiver would carry more than the budget, naming the heaviest. With no harness or fleet it counts
  every description of the pack, the upper bound, and says so.

The evaluation pins the candidate's digest, the suites' digest and the evaluator's version. Exit `0`
pass, `1` fail, `126` unable.

`forjen lab review ID --approve|--reject --reason TEXT` is refused when an agent drives the terminal (by
the markers agents set), when the reviewer is the author, when the evaluation did not pass (for an
approval), when the candidate, the pack, the suites, the answers or FORJEN changed since the evaluation,
and when the evaluation kept is not what judging its inputs again gives. The review pins the
evaluation's digest, and the proposal pins the digest of the review as it was written;
`forjen lab proposals ID` shows it for a review without a terminal.

**Publication checks the approval again, not only that there is one.** Before anything is written,
`publish` reads the review back and requires: the digest the proposal recorded (a review edited or
written by hand afterwards is refused), the same proposal, a reviewer who is not the author and was known
by a terminal or the evaluation's fingerprint, and an evaluation that, judged again now, has the digest,
candidate, verdict (`pass`) and level the review approved, at least the level the kind of change needs.
A forged `review.json` over a failed evaluation is refused with "did not pass".

`forjen lab publish ID --to DIR` writes an approved proposal into the source directory of its pack and
counts its version up (the patch for a change, the minor for a skill created, merged or retired). It is
refused when anything pinned changed, when the evaluation judged again differs from the one kept, when an
agent drives it, when `DIR` is under `$FORJEN_HOME` (what is installed), when `DIR` is another pack, when
a removal lies outside the proposal's skills, and when the proposal's skills changed in `DIR` since it was
drafted. The result must
still be a valid pack, with no value in the shape of a credential. Nothing installed changes; the command
says what to run next.

**One publication at a time, whole or resumed.** `publish` takes a lock for this FORJEN home
(`$FORJEN_HOME/lab/.publish.lock`; another user or home takes its own, and the pack's digest checked
before writing still refuses a source changed under it), reads the candidate once and checks it is the one
evaluated, and writes a journal (`publication.json`, beside the proposal) with every file's state before
and after before it touches the source. The proposal records the journal's digest first: only that
journal is ever resumed, for a proposal still approved, into the directory it names (which must still be a
source, not what is installed, and hold no links); a journal written or edited by hand is refused. Each file is replaced atomically (a script is executable before it takes its place); afterwards every path is checked to hold
what was approved and the pack is read and validated again. Interrupted (a crash, a full disk, a
permission), the next `publish` of the proposal finds the journal and completes it, provided every path
still holds either its state before or after; if anything else changed it in between, it refuses and
says which file, and leaves it to a person. Two publications of one proposal at once: one completes, the
other finds it published.

## Extensions

An extension is a program a person declares in `$FORJEN_HOME/lab/extensions.toml` that writes candidates.
One per kind of change: two for the same stage are refused.

```toml
[[extension]]
name = "sleep"
stage = "modify"                  # modify | create | consolidate
format = "skillopt-sleep"         # skillopt-sleep | skilllens
command = ["skillopt-sleep", "run", "--project", "{project}", "--tasks-file", "{tasks}", "--backend", "handoff", "--json"]
timeout = 3600
max_tokens = 0                    # 0: it may not call a model (see below)
env = []                          # variables handed on by name (credentials); nothing else is
```

`forjen lab extend NAME --pack P --skill S` (or `--input DIR` for `create`) runs it as a job of the engine
(`forjen run`, in the queue, with its timeout) with an empty environment but `PATH`, `TMPDIR`, the
locale, `USER`, FORJEN's own variables and those it names, and with `HOME` set to a directory of the run:
what it reads and keeps under `~` is the run's, never the person's. Each run works on copies in a
directory of its own, `$FORJEN_HOME/lab/extend/<time>-<name>/`.

**Budget.** `max_tokens = 0` means the program may not call a model. FORJEN holds it to that before it
starts, because the programs do not read 0 that way: SkillOpt-Sleep takes a budget of 0 as *no cap*, so
with `max_tokens = 0` only its backends that call no model are accepted (`handoff`, `mock`); any other is
refused. SkillLens always calls a model and keeps no budget for a whole run: it is refused with
`max_tokens = 0`, and with a budget it is bounded only by its timeout (FORJEN says so when it runs).

- **SkillOpt-Sleep** (`skillopt_sleep` in microsoft/SkillOpt) receives the pack's skill copied into a
  project of its own and a tasks file made from the **replay** cases of a suite someone reviewed
  (`skillopt_sleep.tasks.v1`, `reviewed: true`, FORJEN's splits), with a configuration (written where it
  reads it, `~/.skillopt-sleep/config.json` of the run's home) that changes the skill only
  (`evolve_memory: false`), gates on held-out cases with no regression, never mines with a model
  (`llm_mine: false`) and never adopts (`auto_adopt: false`). A change its own gate rejected is no
  candidate. A staged file must match the digest its manifest pins, and a staging that changes a memory
  file is refused. With `--backend handoff` it calls no model: it writes its prompts and stops; FORJEN
  says where the answers go (it does not write them), and `--resume DIR` runs it again in the same
  directory once they are there. Its gate may move a case FORJEN held out into its training set (it says
  so); FORJEN's own evaluation judges the candidate again on FORJEN's split.
- **SkillLens** (microsoft/SkillLens) reads what it was given (`--input`, trajectories in its own format)
  and writes `skill_set.json` under `<out>/<benchmark>/<run>/`; FORJEN takes the one it wrote and makes each
  new skill a `create` proposal. It reads credentials from a `.env` beside its own code as well as from
  the environment: FORJEN cannot keep those from it.

**Versions checked.** The contract above was checked by running the programs, offline, at SkillOpt 0.2.0
(`1729976294d0`) and SkillLens 0.1.0 (`471e833f4d50`): SkillOpt-Sleep through `forjen lab extend` with its
`mock` and `handoff` backends (a rejected change, a wait for answers and its resumption, and, run directly
with tagged tasks, an accepted and staged one, its manifest and digest); SkillLens's `skill_set.json` as
its own models write it (its extraction needs a model and was not run). What they wrote is kept in
`crates/forjen-lab/tests/fixtures/extensions/` and read by the tests. Another version may work; it was not
checked.

What an extension proposes is a proposal like any other: judged again by FORJEN's suites, reviewed by a
person. Its own score is recorded in the summary and decides nothing. SkillOpt's trainer is not used:
it needs a training loop over a model, and the lab's evaluation already covers what it would judge.

## The engineering flow

`forjen lab ingest --source rein`, `forjen lab flow` and `forjen lab velocity` extend the lab from the
agents' sessions to the way a change is verified and delivered: every execution of every check and why it
ran, the passes proven again, each change traced by identifiers, and delivery measured from the history.
See [engineering-flow.md](engineering-flow.md).

## What it does not do

- It does not replay cases with an agent: answers to replayed cases are given (`--answers`). Producing
  them is a person's or an extension's run, outside the lab.
- It does not see waits for a person's approval as such: a call is timed from the call to its result.
- It does not prove a cause. Associations are labelled; a measured finding says how much, not why.
- It does not judge rules, hooks, MCP servers or plugins: only skills.

See [decisions/0003](decisions/0003-continuous-improvement-lab.md) for why it is built this way, and
[migration/engineering.md](migration/engineering.md) for moving an engineering repository's scripts to it.

# The execution engine

Every command FORJEN runs for a project (a check of `verify`, a test of `mutate`, anything given to
`forjen run`) is a **run**: it waits until the machine has room, it is supervised while it goes, its
output and what it used are kept, and everything it started is stopped when it ends. This page says
how that works, what it guarantees and where it stops.

The engine knows no tool by name. What a kind of work needs is a profile, what a run creates outside
its processes is handled by an adapter, and both are data in the machine's configuration.

## The shape

There is no daemon. Three kinds of process and one directory make the engine.

```
forjen run / verify / mutate        the client: asks for a run and waits for its end
  └─ forjen __supervise             the supervisor: one per run, in a session of its own
       └─ the command               the payload: leader of its own process group
```

- **The home** (`FORJEN_HOME`, by default the user's FORJEN directory) holds the state every process
  of the machine shares: the ledger `ledger-v1.sqlite3` (SQLite, write-ahead log), the logs under
  `logs/`, the temporary directories of runs under `tmp/`, and `config.toml`.
- **The supervisor** registers the run, waits for its turn, starts the command, keeps its output,
  measures it, obeys what an operator asks, stops it when it must end, says why it ended and cleans
  up. Each step is written to the ledger as it happens, so a supervisor that dies leaves behind
  exactly how far it got.
- **The client** keeps a pipe open to its supervisor. A client that goes away (a closed terminal, a
  killed agent) is noticed through it, and the run is cancelled.
- **The queue is the ledger.** Whoever waits reads it, decides and writes inside one transaction.
  Nobody has to be running for the queue to be correct, and a machine that restarts finds it as it was.

## The life of a run

```
requested → queued ⇄ held → admitted → running ⇄ suspended → passed | failed | interrupted
                │                                              cleanup: cleaning → cleaned | pending
                └→ rejected | expired | cancelled | withdrawn | reused | not-started
                                                    (a dead supervisor) → orphaned → abandoned
```

| State | Meaning |
| --- | --- |
| `requested` | Registered; nothing decided yet |
| `queued` | Waiting for room. `reason` says for what |
| `held` | Waiting because an operator paused admissions or suspended this run in the queue |
| `admitted` | Room is reserved for it; the command is about to start |
| `running`, `suspended` | The command is going, or stopped by an operator until continued |
| `passed` | Exit 0 |
| `failed` | The command ended by itself with a failure. `class` says of what kind |
| `interrupted` | Something ended it: a time limit, a stall, a signal nobody here sent |
| `cancelled`, `withdrawn` | Stopped, or taken out of the queue, on request |
| `rejected` | Admission could not be decided, or the profile can never fit this machine |
| `expired` | No room within the queue timeout. The command did not run |
| `reused` | An identical run that asked first passed while this one waited. It did not repeat the work |
| `not-started` | The command could not be started |
| `orphaned` | Its supervisor is gone and its processes are alive, on a machine set to report only |
| `abandoned` | Its supervisor died. Closed by whoever found it, with what is actually known |

A run that did not pass carries a **class**, which is the answer to "whose problem is this":

| Class | Meaning |
| --- | --- |
| `code` | The command failed by itself (a non-zero exit, a crash signal) |
| `test` | The same, for a command declared as a test runner |
| `infrastructure` | The environment failed: the command could not start (126, 127), the supervisor was lost |
| `admission` | It never ran: rejected or expired |
| `cancellation` | Someone asked |
| `timeout`, `stalled` | The run limit, or too long without using the CPU |
| `oom-confirmed` | The kernel's log names a process of this run as killed for memory |
| `killed-unknown` | Ended by a signal this engine did not send, and nothing proves who sent it |

**Exit 137 is not "out of memory".** A kill is `oom-confirmed` only when the kernel log names one of
the run's own processes. Otherwise it is `killed-unknown`, and the reason says what the kernel's
counters showed (kills for memory inside the run's memory limit, on the machine, or none) and whether
the log could be read. A user-space killer (earlyoom, a container runtime, a person) leaves no kernel
record: such a kill stays unknown, stated as unknown.

After the end comes the **cleanup**: `cleaned` (everything the run registered was released and no
process of it is left), `pending` (something could not be removed or proven to be its own: see the
run's resources and incidents) or none (it had nothing to clean).

The exit code of `forjen run` is the command's own when it ran. Otherwise: `75` no room within the
wait, `124` stopped by a time limit, `125` rejected or lost, `126` could not start, `143` cancelled,
`130` interrupted from the terminal.

## Admission

One pure function decides, from the machine as measured, what is already promised and who is ahead:
**start with this many workers**, **wait for this reason**, or **refuse for this reason**. There is
no other answer, and two rules have no exception:

- **Time never turns a wait into a start.** A run that waits for memory keeps waiting until there is
  memory or its queue timeout ends it as `expired`. Pressure that comes from processes outside the
  queue is still pressure.
- **A measurement that could not be taken is a refusal, never room.** Total memory, available
  memory, swap in use, a CPU reading and (when a floor is set) free disk are required. If one is
  missing the run is `rejected` with the name of what is missing.

The checks, in order. The first that applies gives the answer.

| # | Condition | Answer |
| --- | --- | --- |
| 1 | A required reading is missing | reject |
| 2 | The profile's memory plus the floor exceeds the machine's total | reject: it can never fit |
| 3 | The kernel was seen to kill for memory less than `oom_cooldown_secs` ago (120) | wait, every profile |
| 4 | Memory pressure is at `pressure_limit` (1.0: critical) or more | wait, every profile |
| 5 | Load average above twice the cores | wait, every profile |
| 6 | Free disk below `min_disk_free_mb` | wait, every profile |
| 7 | Swap in use above `swap_limit` of total memory | wait, background profiles |
| 8 | No CPU reading yet for a machine that has a CPU counter | wait, background profiles |
| 9 | Another engine of the machine did not report what it holds | wait |
| 10 | tmpfs and shared memory above `shared_memory_limit` (35 %) and a run is going | wait: one at a time |
| 11 | Available memory, less what is promised, below the floor plus the reservation | wait |
| 12 | No worker left by the CPU reservations or by the measured CPU use | wait |

Then the queue: runs are ordered by priority (one level outranks any waiting time), then by the
moment they asked, interactive work thirty seconds ahead. A run starts when it is the first that can.
One that cannot start is skipped, so a small run is not held by a large one, with one protection
against starvation: a background run that has waited two minutes and would fit once the running
background work ends makes newer background runs wait for it. Background runs are also limited to
the machine's **slots** (one per four cores and per eight gigabytes, between 1 and 8, unless set), and
runs that name the same `--exclusive` group never overlap.

What "promised" means: an admitted run holds the reservation of its profile until it ends. As its
processes actually occupy memory, that part moves from "promised" to "measured as used", so nothing is
counted twice. Resources a run registers (a container, a database) are counted the same way.

Memory pressure is read on one scale from 0 to 1, where 1 is critical. On Linux it is the share of
the last ten seconds in which every task was stalled on memory, with a tenth of the time already
critical. On macOS it is the level the system reports: normal 0, warning 0.5, critical 1. The default
limit holds work only at critical; set `pressure_limit = 0.5` to also wait at the macOS warning level.

### Profiles

| Profile | Waits for room | Workers | Memory reserved |
| --- | --- | --- | --- |
| `light` | no | 1 | none |
| `interactive` | short lane | 1 | 1024 MiB |
| `heavy` | yes | 2–4 | 4096 MiB |
| `test-suite` | yes | 1–10 | 1536 MiB + 1536 MiB per worker |
| `build` | yes | 1–4 | 3072 MiB |
| `compile` | yes | 1–8 | 1024 MiB + 768 MiB per worker |
| `container` | yes | 1–2 | 2048 MiB |

A profile is data: `admitted`, `interactive`, `min_workers`, `max_workers`, `memory_mb`,
`worker_memory_mb`, `nice`, `stall_timeout_secs`, `run_timeout_secs`, `worker_env`. The machine
changes these and adds its own under `[engine.profiles.<name>]`. The command receives the width it
was admitted with in `FORJEN_WORKERS` and in every variable the profile lists in `worker_env`, so a
test runner or a compiler starts that many workers and no more.

A `[[check]]` of a project chooses its profile with `resources = "<name>"`; without it, a `heavy`
check runs under `heavy` and a `light` one under `light`.

The **interactive** lane is for work a person is waiting on: no slot, a smaller memory floor, and a
quarter of the cores up to four (two when the machine is already busy). On a workstation it still
yields to memory. On a machine whose role is `ci` there is nobody to protect the CPU for, and the lane
is limited by memory alone.

### Runs inside runs

A command that runs under the engine may itself call `forjen run` (a test script that builds first,
a `verify` inside a supervised session). The inner run is admitted under the room its parent already
holds instead of waiting for room the parent is sitting on. It is given the workers its parent has
left: what the parent's other inner runs took is not given twice, and one that finds none left gets a
single worker, because waiting for a sibling could be waiting for itself. So the parent's width can be
exceeded by one worker for each inner run beyond what it had to give, and by no more; memory stays
inside the parent's reservation. A run inside an inner run is in the room of the same outer run. This
happens only when the kinship is proven: the asking process descends from a process recorded as part
of the run that holds the room. A stale or forged `FORJEN_RUN_ID` proves nothing and the run queues
like any other.

### The same proof, asked twice

A run may carry a key that says what a pass proves (`verify` gives one to every check: the content of
the tree, the command and its environment). A second run with the key of one already open waits for
it. If the first passes, the second ends as `reused`, pointing at it, without running. If the first
fails, the second runs. The run that tests a planted failure carries no key: it never stands in for a
run on the real tree.

## Supervision

- **Identity.** A process is a number and the moment it started, never the number alone: a reused
  number is another process.
- **The tree.** A run's processes are its process group, their descendants, every process it was
  ever seen to have, and on Linux the orphans the supervisor adopts as a sub-reaper. All of them are
  stopped when the run ends: first asked (`TERM`), then killed after five seconds.
- **Time.** `--timeout` bounds the run, `--queue-timeout` the wait (default 1800 s), and
  `--stall-timeout` stops a run that uses no CPU for that long (off unless set: a command that waits
  on a remote service is idle by design). Time suspended by an operator does not count.
- **An operator** can cancel a run, withdraw it from the queue, suspend and continue it, change its
  priority, and pause and resume all new admissions (`forjen runs cancel`, `forjen engine pause`,
  `forjen engine operate`). Operations carry an identifier of the caller, so asking twice does it once.
- **Retries** exist only for failures of the machine. `forjen run --retries N` tries again when a run
  ends `abandoned` or with class `infrastructure`, `oom-confirmed` or `killed-unknown`, never when the
  command or its tests failed. Each attempt is its own run, linked to the one before.

### When a supervisor dies

Killed, out of memory, the machine restarted: its run stays open in the ledger, and an open run
holds room. Anyone reconciles: every supervisor that waits does it every five seconds, the client of
the dead supervisor does it at once, and so does `forjen engine reconcile`. It is safe to do twice
and by two at once.

The run is closed as `abandoned` with class `infrastructure`. Its processes are stopped **only when
they are the very processes the dead supervisor recorded**: same number, same start moment. What
merely looks related (same group number after a restart, same command line) is listed as unproven
and left alone. With `orphans = "report"` nothing is stopped: the run shows as `orphaned` while its
processes live. After a restart of the machine nothing of the run can be alive, and it is closed.

## Resources

What a run creates outside its own processes does not die with them: a container, a temporary
database, a volume, a build directory. These are **resources**, and the contract is the same for all:

1. **Register**: `forjen resource register --kind K --name N [--memory-mb M] [--disk-mb D]` puts it on
   the books of the run and prints a token.
2. **Mark**: the creator stores the token on the resource itself (a label, a comment, a marker file).
3. **Count**: while it lives, its memory counts against the machine like a reservation.
4. **Release**: when the run ends, however it ends, each of its resources is released, and only after
   its adapter proves, at that moment, that the thing carries the token it was registered with.
5. **Reconcile**: what a dead run left is released the same way by whoever finds it. At most once a
   minute, a supervisor sweeps the resources of runs that ended more than a minute ago.

**Nothing is removed whose ownership is not proven.** Without an adapter, without a probe, or with a
probe that does not confirm, the resource stays, marked `pending`, with the reason, for a person. A
thing that merely has the right name is not the right thing.

An adapter is up to four commands in the machine's configuration. Each receives the resource as
environment (`FORJEN_RESOURCE_KIND`, `_NAME`, `_TOKEN`, `_RUN`) and has a deadline.

| Command | Contract |
| --- | --- |
| `probe` | Exit 0 only if the resource exists and carries the token. Exit 3 if it no longer exists |
| `release` | Remove it. Called only after a probe confirmed ownership |
| `usage` | Print the megabytes it occupies now |
| `list` | Print everything of this kind on the machine, one per line: name, a tab, megabytes |

What `list` shows and no run registered is **unowned**: it is put on record once, with its size,
shown by `forjen engine reconcile`, and never removed. This is how a leak that nobody registered
becomes visible instead of filling a disk silently.

The engine itself knows one kind, `tempdir` (`forjen resource tempdir`: a private directory under the
home, removed with the run). Two adapters ship as plain scripts outside the engine, in `adapters/`:
`docker-container.sh` (the token is a label; any client with the same commands works) and
`postgres-database.sh` (the token is the database's comment; `DROP DATABASE` without `FORCE`, so a
database in use stays until its sessions leave and is tried again at the next sweep). A Redis server,
a volume or a service is one more adapter of the same four commands.

## History, logs and what a run used

The ledger keeps every run: who asked (a person, an agent and a digest of its session, a CI job), for
what (label, check, profile, priority, attempt, the run it retried, the run that asked for it), on
what code (repository, worktree, branch, commit, and a digest of the uncommitted changes), with which
FORJEN, on which machine, and how it went (times, width, exit, class, reason, cleanup). With it: its
**events** in order, **samples** of what it and the machine used every two seconds (at most 512 per
run: past that, one in two goes and the pace halves), its **resources**, and **incidents** (a kill
for memory seen by the kernel, processes that could not be killed, a lost log, an unowned resource).
At admission and at the end the run records the machine's readings (available memory, swap, load,
CPU, pressure, shared memory, kills for memory counted, other runs holding room).

The command line and its environment are **not** stored: they are where secrets live. A run is
described by its label, its check and its profile. Session identifiers are stored as digests.

`forjen runs explain RUN` answers why a run ended as it did, from the ledger alone: the verdict, the
evidence as sentences (how long it waited for each reason, its peak against its reservation, how low
the machine's memory went, what changed between its admission and its end, who else held room, which
resources of other runs existed meanwhile), and, apart, **what is not known**. It never guesses.

**Logs** are files, not rows: `logs/<id[0..2]>/<id>/NNNNNN.log`, one record per line with the stream
and the time, compressed when a segment is closed. `forjen runs logs RUN` reads them while the run is
still going (`--follow`), partially (`--tail`), or as JSON records.

- **Redaction** happens before anything is written: tokens of known shapes, values of sensitive
  assignments, private keys, credentials in URLs, plus the patterns in `[engine.logs] redact`.
  The ledger's reasons pass through the same filter.
- **Caps**: one run keeps at most `max_run_mb` (64). Past it the middle is dropped and the beginning
  and the end stay, with a marker of the gap. All logs take at most `max_total_mb` (4096): past it
  the oldest finished runs lose theirs first. An open run always keeps its own.
- **Retention**: logs `keep_days` (30), runs `history_days` (365, 0 keeps everything). Applied at
  most once an hour by whichever supervisor notices, or now with `forjen runs prune`. A run whose log
  was removed says `expired`, not nothing.
- **A disk that fills** is not silent: a log that cannot be written is recorded on the run
  (`log: lost`, incident `log-lost`), the run goes on, and admission holds new work below the disk
  floor.
- **Permissions**: the home is the user's. Logs and temporary directories are private to the user.

History belongs to the machine, not to the working tree: removing a worktree, a branch or an agent
session removes nothing from it.

### One history across machines

Each machine keeps its own ledger. `forjen runs export` writes finished runs as JSON lines, and
`forjen runs import` merges an export into another machine's history: runs keep their identity and
their machine of origin, importing twice adds nothing, and logs stay where they were written (an
imported run says its log is `remote`). That gives one logical history, queryable anywhere, without a
service in the middle.

An export is read as data from somewhere else, not as this machine's own ledger. Every run it names
must have a run identifier (nothing else is ever turned into a path under the home), a line may
carry only the records of its own run, a line is refused past 32 MiB, and a refused line leaves
nothing behind. What a machine imports can never be signalled, released or waited for here.

Runs another system made (a CI job, a deploy) enter the same history with `forjen runs observe`, as
runs of kind **observed**: they are listed and explained like the others, and every statement about
them says that FORJEN did not supervise them. An observed run is running or ended: it is never in
this machine's queue and never holds room in it, so a report cannot delay or block a real run.

## Sharing a machine with another engine

Two engines that admit work on the same memory, each blind to the other, defeat each other. Until a
machine has one engine, FORJEN counts the other's:

- `[[engine.peers]]` names a command that prints what the other engine holds (`engine-reservations`
  schema: megabytes and workers). It is counted as promised. An engine that does not answer is a
  wait, not room.
- `[engine.peer_slots]` names the lock files the other engine takes for its heavy work. FORJEN takes
  one before a background run is admitted and holds it while the run goes, so the two exclude each
  other whichever started first.
- `forjen engine reservations` prints the same document for the other engine to count.

A machine should be moved to one engine in one step; this is for the time in between.

## Configuration

`config.toml` in FORJEN's home. Unknown keys are an error.

```toml
[engine]
enabled = true            # false: runs are supervised and recorded, nothing waits for room
role = "workstation"      # or "ci". FORJEN_ENGINE_ROLE overrides it
# slots = 4               # background runs at once; sized from the machine when absent
memory_floor_mb = 4096    # stays free for everything else (never more than an eighth of the machine)
interactive_floor_mb = 3072
swap_limit = 0.5
pressure_limit = 1.0      # 1 is critical; 0.5 also waits at the macOS warning level
oom_cooldown_secs = 120
shared_memory_limit = 0.35
min_disk_free_mb = 2048
queue_timeout_secs = 1800
orphans = "terminate"     # or "report"
history_days = 365

[engine.logs]
max_run_mb = 64
max_total_mb = 4096
keep_days = 30
redact = []               # extra patterns to mask

[engine.correlation]      # labels to record on every run, read from a variable an integrating tool sets
# worker = "SOME_TOOL_WORKER_ID"

[engine.profiles.e2e]
memory_mb = 6000
worker_env = ["E2E_WORKERS"]

[engine.resources.container]
probe = ["/path/to/adapters/docker-container.sh", "probe"]
release = ["/path/to/adapters/docker-container.sh", "release"]
usage = ["/path/to/adapters/docker-container.sh", "usage"]
list = ["/path/to/adapters/docker-container.sh", "list"]
```

The labels `session`, `agent`, `task`, `plan`, `workflow`, `deploy` and `worker` can also be declared
by whoever starts the run, as `FORJEN_TASK`, `FORJEN_PLAN` and so on: a declared label wins.

## The ledger's versions

The file name carries the generation of the layout (`ledger-v1`). Within a generation changes are
additive, and details live in JSON columns that old readers ignore. A FORJEN that finds a ledger
written by a newer one refuses it and says so; it never guesses at a layout it does not know. A
change of generation uses a new file and leaves the old one where it is, so the previous FORJEN keeps
working with its own; history moves between them with `runs export` and `runs import`, whose line
format is the stable one.

## Platforms

| | Linux | macOS |
| --- | --- | --- |
| Memory, swap, load, disk | `/proc`, `statvfs` | `sysctl`, `vm_stat`, `statvfs` |
| Limits of a container or VM | cgroup v2 (and v1 memory): the limit is the machine | not applicable |
| CPU in use | measured between two samples | **not measured: the load average is used** |
| Memory pressure | pressure stall information, when the kernel has it | the system's level |
| tmpfs and shared memory | measured | **not reported: the rule does not apply** |
| Kills for memory | cgroup and kernel counters, kernel log | **no evidence available** |
| Orphans of a run | adopted by the supervisor | found through recorded membership |
| Command dies with its supervisor | yes | cancelled through the pipe; otherwise reconciled |

Every reading the platform does not give is listed by `forjen engine status` under "not measurable
here". Where a rule needs a reading the platform does not have, the rule does not apply there and
the table above says so; the required readings (memory, swap, CPU or load) refuse the run instead.
Windows is not supported: the engine is built on POSIX process groups and sessions.

## What it does not do

- **It is not a sandbox.** A command runs with the user's permissions. Supervision stops what the
  run started; it does not confine it. On macOS a process that detaches twice between two samples
  (double fork and a new session) can leave the tree unseen.
- **It is not a boundary against the user.** `FORJEN_HOME` pointed elsewhere is another queue.
  Memory is still measured for real there, so an overloaded machine still makes that queue wait, but
  its reservations are invisible to the first. A shared machine has one home.
- **It does not confirm a kill it cannot see.** Without a readable kernel log, or with a user-space
  killer, a kill is `killed-unknown` with the counters that were read.
- **On macOS, CPU room follows the load average**, which lags about a minute and counts threads
  waiting to run. Admission there is conservative after a burst and can be late to notice one.
- **It cannot re-run a run for you.** The command line is not stored, so retrying is done by whoever
  knows the command (`--retries` does it while the client is alive).
- **`runs logs --follow` polls.** It reads the log again at each step; it is meant for a person
  watching one run.

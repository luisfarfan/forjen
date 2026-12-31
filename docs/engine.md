# The execution engine

Every command FORJEN runs for a project (a check of `verify`, a test of `mutate`, anything given to
`forjen run`) is a **run**: it waits until the machine has room, it is supervised while it goes, its
output and what it used are kept, and everything it started is stopped when it ends. This page says
how that works, what it guarantees and where it stops.

The engine knows no tool by name. What a kind of work needs is a profile, what a run creates outside
its processes is handled by an adapter, and both are data in the machine's configuration.

## The shape

There is no daemon. Three kinds of process and one directory make the engine. Nothing runs between runs
unless the machine's scheduler is asked to call [`forjen engine maintain`](#periodic-maintenance).

```
forjen run / verify / mutate        the client: asks for a run and waits for its end
  └─ forjen __supervise             the supervisor: one per run, in a session of its own
       └─ the command               the payload: leader of its own process group
```

- **The queue's directory** holds the state every process of the machine shares: the ledger
  `ledger-v1.sqlite3` (SQLite, write-ahead log), the logs under `logs/`, the temporary directories of
  runs under `tmp/`, and, for a user's own queue or a queue apart, `config.toml`. The machine's queue
  keeps its settings elsewhere. Which directory it is does not depend on the environment of the
  process: see [One queue per machine](#one-queue-per-machine). `forjen doctor` and `forjen engine
  snapshot` name it.
- **The supervisor** registers the run, waits for its turn, starts the command, keeps its output,
  measures it, obeys what an operator asks, stops it when it must end, says why it ended and cleans
  up. Each step is written to the ledger as it happens, so a supervisor that dies leaves behind
  exactly how far it got.
- **The client** keeps a pipe open to its supervisor. A client that goes away (a closed terminal, a
  killed agent) is noticed through it, and the run is cancelled.
- **The queue is the ledger.** Whoever waits reads it, decides and writes inside one transaction.
  Nobody has to be running for the queue to be correct, and a machine that restarts finds it as it was.

## One queue per machine

Admission protects a machine only if everything that runs on it asks the same queue. Two queues on one
machine each count only their own runs, so they can admit work that does not fit together. For that reason
where the queue lives is decided by `crates/forjen-engine/src/authority.rs` from things outside the
process's environment, in this order:

| # | What decides | The queue is | `doctor` and the snapshot call it |
| --- | --- | --- | --- |
| 1 | `FORJEN_ISOLATED_ENGINE=/abs/dir` is set, and either there is no machine file or it says `isolation = "allow"` | that directory, apart from every other queue | `isolated` |
| 2 | `/etc/forjen/engine.toml` exists | the directory it names, the same for every user of the machine | `machine` |
| 3 | neither | `.local/state/forjen` inside the home directory the user database gives the user | `user` |

- **The environment does not move it.** `FORJEN_HOME`, `XDG_STATE_HOME` and `HOME` do not place the
  queue. In case 3 the home is the one in the user database (`$HOME` is used only for a user that has no
  entry there), so a runner or a sandbox that sets `$HOME` elsewhere still queues where the same user
  queues everywhere else. `FORJEN_HOME` still places the user's trust decisions, local packs and scratch
  copies ([harness.md](harness.md#packs)); the ledger, logs and `tmp/` are in the queue's directory, and
  the settings are in the queue's `config.toml` or, for the machine's queue, in `/etc/forjen/config.toml`
  (below). A user with no home directory and neither a machine file nor
  `FORJEN_ISOLATED_ENGINE` has no queue, and the command that needs one says so.
- **The machine file** is TOML with `authority = "/abs/dir"` (required, a full path) and optionally
  `isolation = "allow"` or `"deny"` (see "A queue apart" below for the default). Unknown keys are an
  error. It is followed only if root owns it, neither the group nor others can write it, and the
  directory it is in is root's too and not writable by the group or others. It is opened once without
  following a link, and what is checked is what is read. A file that does not meet that, or that does
  not parse, including an `isolation` value that is neither `allow` nor `deny`, stops every command that
  needs the queue, including one that asks for a queue apart. It is not skipped, because skipping it
  would quietly give every user a queue of their own.
- **The directory it names** is laid out by whoever administers the machine, for the group that may run
  work there:

  ```sh
  install -d -m 0755 DIR
  install -d -m 2770 -g GROUP DIR/ledger
  install -d -m 3770 -g GROUP DIR/logs DIR/tmp
  ```

  The directory itself is root's and only root writes in it; its users write in the three parts. That is
  what keeps one user from putting another directory, or a link, where the ledger, the logs or the
  temporary files of the others are: moving an entry needs permission to write in the directory that
  holds it. `ledger/` is setgid, writable by the group and not sticky, because the ledger is one file
  every user opens to write, and Linux refuses that in a sticky directory to everyone but the file's
  owner (`fs.protected_regular`). `logs/` and `tmp/` are sticky: every user makes things there, and
  nobody moves or removes what another made. That holds only directly inside them: the owner of a
  directory may rename whatever is in it, sticky or not, and the owner of these two is root. So each run
  keeps its log in `logs/<id>/` and its temporary directory in `tmp/<name>/`, with no directory of a
  user's in between. FORJEN refuses any other layout (a directory its users can
  write in, a part that is missing, is a link, is not root's, or has other permissions) and the message
  gives the commands above. The path in the machine file may go through a link the administrator made;
  the queue is used by its real path. Where the directory and its parts belong to the user running the
  command instead of root, they are a queue for that user alone (FORJEN's own tests do this). A user's
  own queue (case 3) is created private to the user (directory `700`, files `600`), with the ledger
  directly in it.
- **A queue is shared only where the system refuses a second name for another user's file.** The
  ledger is a file every user of the queue opens to write, in a directory they all write. A hard link
  is not a symbolic link, and refusing links does not stop it: a user could remove a ledger file and
  give its name to a file of somebody else's, for whoever opens the ledger next to write in. Linux
  refuses such a link with `fs.protected_hardlinks = 1` (the setting of the common distributions), and
  FORJEN follows a machine file only there: on a Linux without it, and on macOS, the declaration stops
  every command that needs the queue and says why, and without the declaration each user has a queue
  of their own. A ledger file that has a second name anyway is not opened.
- **What is in a shared queue, and with which permissions**, whatever the umask of the process:

  | What | Mode | Why |
  | --- | --- | --- |
  | The queue's directory | `755`, root's | only the administrator decides what it holds |
  | `ledger/` | `2770` | every user writes the ledger; not sticky (above) |
  | The ledger and its `-wal` and `-shm` files, in `ledger/` | `660` | every user writes it |
  | `logs/` and `tmp/` | `3770` (sticky), root's | every user makes things there, and nobody removes or renames what another made |
  | The log directory of a run, `logs/<id>/` | `2750` | its user writes it, the group reads it |
  | The files of a run's log | `640` | same |
  | The temporary directory of a run | `700` | only its user |

  Nothing in the queue is written, created, read or removed through a symbolic link. The queue's
  directory is held open and each level is entered by name without following links, files are opened
  with `O_NOFOLLOW`, and SQLite opens the ledger refusing links. A link left where an area, a log or a
  ledger file should be is an error for that step, or no log at all for a reader, never a path to
  somewhere else. Removing a run's directory has no limit of depth, and what cannot be removed in it
  does not keep the rest.

  Up to 0.14.0, included, a shared queue kept a run's log in `logs/<2 hex>/<id>/`, and the user who made that
  directory for a run of theirs could move the logs others kept in it. The administrator has nothing to
  do: what is there is still read, and retention removes it when its time comes. Until it does, a log
  left there keeps the old weakness, and a user can also put another in front of it (`logs/<id>/` is
  read first). 0.14.0 and earlier, on the same queue, do not find the logs of newer runs: they report no
  output, and their retention marks such a log expired, or drops the record at the end of the history,
  without removing the files. Versions may be mixed all the same: whenever a newer one applies retention,
  each user's own logs in `logs/<id>/` that are expired are removed, and so are those no record names once
  nothing in them was written for `history_days`; one an older version wrote down as none, though its run
  left output, is kept and counted again. A user who
  never runs a newer version again leaves theirs.

  The ledger file is its users' to write, so nothing in it is taken for part of the program: on every
  connection triggers and views are off (FORJEN makes none), the schema is not trusted, and SQLite's
  defensive mode is on.
- **The settings of the machine's queue** are read only from `/etc/forjen/config.toml`, beside the machine
  file. The same conditions apply as for the machine file: root owns it, nobody else can write it, its
  directory is root's too, and it is opened without following a link; if not, nothing runs. The users of
  a shared queue can write inside its directory, and the settings name commands every one of them runs
  (resource probes, remotes), so a `config.toml` inside the shared queue is not read. `forjen doctor`
  reports one as a problem. This holds for whoever comes to that directory, however: a queue apart that
  is pointed at the directory of a shared queue reads the machine's settings too.
  `FORJEN_ENGINE_ROLE` is ignored there, because the environment of one user must not set the role of a
  queue shared with others.
- **The settings of a user's own queue, and of a queue apart**, are `<queue>/config.toml`, under the
  same rule with the user in the place of root: the file belongs to the user running the command and
  neither its group nor others can write it, its directory is that user's and nobody else can write in
  it, and it is opened without following a link. If not, nothing runs and the message says which of the
  two is wrong (`chmod go-w` is the usual cure). Settings name commands, and a file somebody else could
  have written is somebody else's commands.
- **A queue apart** is for the tests of FORJEN itself and for containers and sandboxes that are a machine
  of their own. It is said on standard error at every run (`queue apart at DIR (FORJEN_ISOLATED_ENGINE):
  this machine's other runs are not counted, and do not count this one`), and `forjen doctor` says so.
  Where the machine has declared its queue it is refused unless the machine file says
  `isolation = "allow"`: the default there is deny, because a declared queue means that every run goes
  through it. Where there is no machine file it is allowed. Memory is still measured for real there, so an
  overloaded machine still makes that queue wait; the reservations are what the other queues cannot see.
  A command a queue apart supervises receives `FORJEN_ISOLATED_ENGINE` with that directory, so the runs it
  starts queue in the same place; its supervisor is marked so that other queues do not wait for it.
- **A queue belongs to one machine.** The first supervisor that opens a queue writes the machine's
  identifier into it (`/etc/machine-id` or `/var/lib/dbus/machine-id` on Linux, `kern.uuid` on macOS). A
  machine that has no identifier (many containers) is not checked. A directory reached from a second
  machine, as a shared or mounted home would be, is refused while the first machine has runs open in it:
  the supervisor prints why and exits `125`, because each machine would close the other's runs as dead.
  With no run open the queue is taken over and an incident `queue-moved` is recorded. If the first machine
  is gone with runs open, `forjen engine reconcile --adopt` closes them as `abandoned` and records
  `queue-adopted`; it is for an operator who knows that machine no longer uses the directory.
- **Another FORJEN queue on the same machine.** Declaring one queue is the cure; this is the net for what a
  declaration does not cover (two users who each have a queue of their own because the machine declared
  none). Before admitting, a supervisor looks for supervisors of
  other queues in the process table, at most every five seconds. If one has its command running, nothing is
  admitted, for any profile that waits for room, until it ends (the reason names its process: `another
  FORJEN queue has a run going on this machine (supervisor N)`), and `forjen doctor` reports each such run
  with its user and how to make them one queue. A supervisor that is still waiting holds nothing and is not
  waited for, because two queues waiting for each other's waiting would never move. A queue apart, and a
  queue whose `config.toml` declares `[[engine.peers]]` (it has said how others are counted), do not look.
  The check reads the process table. A process is taken for a supervisor of another queue only if its
  command line is exactly `forjen __supervise --queue <16 hex digits> [--isolated]`, or the bare
  `forjen __supervise` of a FORJEN from before queues had names (it counts as another queue). A process
  that merely carries those words among other arguments is not one. It is a net for honest mistakes, not a
  security boundary. On a Linux machine that mounts `/proc` with `hidepid`, a user cannot see the
  processes of others, so the check cannot see another user's queue; `forjen doctor` warns about that on a
  user's own queue, and the cure is the declaration.
- **People in one shared queue** read each other's runs and logs and can cancel each other's runs through
  the ledger, which is what the group-writable directory is for. They write one ledger, so each can also
  misreport the others' runs or withhold history: the group is trusted with that, and no more. What a
  member cannot do is make another user's FORJEN run a command, write or remove outside the queue, or
  signal a process that does not name the run. See [the threat model](threat-model.md).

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
| `infrastructure` | The environment failed: the command could not start (126, 127), the supervisor was lost, or the run gave way to memory pressure |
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
wait (or the run was stopped to give way to memory pressure, see [Pressure while runs are
going](#pressure-while-runs-are-going)), `124` stopped by a time limit, `125` rejected or lost, `126`
could not start, `143` cancelled, `130` interrupted from the terminal.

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

Room is counted in three dimensions, each against its own measurement and never added to another:

| Dimension | What is promised | Counted against |
| --- | --- | --- |
| memory | the `memory_mb` of the profile and its `worker_memory_mb` per worker; the `--memory-mb` of registered resources | available memory, less the floor |
| disk | the `disk_mb` of the profile; the `--disk-mb` of registered resources | free disk, less `min_disk_free_mb` |
| tmpfs | the `tmpfs_mb` of the profile; the `--tmpfs-mb` of registered resources | memory, once (tmpfs is storage that lives in memory), and the share of memory in tmpfs and shared segments |

A megabyte of database is storage and a megabyte of a container is memory: one is never subtracted from
the other. A dimension a profile or a resource does not name reserves nothing. What a run's profile
reserves in disk and tmpfs is held whole until it ends, because the engine measures a run's processes and
not what they write; what a registered resource occupies is measured by its adapter, and only that part
stops being counted as promised.

The checks, in order. The first that applies gives the answer.

| # | Condition | Answer |
| --- | --- | --- |
| 1 | A required reading is missing | reject |
| 2 | The profile's memory plus its tmpfs plus the floor exceeds the machine's total | reject: it can never fit |
| 3 | The kernel was seen to kill for memory less than `oom_cooldown_secs` ago (120) | wait, every profile |
| 4 | Memory pressure is at `pressure_limit` (1.0: critical) or more | wait, every profile |
| 5 | Load average above twice the cores | wait, every profile |
| 6 | Free disk, less the disk already promised and not yet written, is below `min_disk_free_mb` plus the profile's `disk_mb` | wait, every profile |
| 7 | Swap in use above `swap_limit` of total memory | wait, background profiles |
| 8 | No CPU reading yet for a machine that has a CPU counter | wait, background profiles |
| 9 | Another engine of the machine did not report what it holds | wait |
| 10 | A run of another FORJEN queue has its command going on this machine | wait, every profile that waits for room ([why](#one-queue-per-machine)) |
| 11 | tmpfs and shared memory, plus the tmpfs promised and what this profile adds, above `shared_memory_limit` (35 %) and a run is going | wait: one at a time |
| 12 | Available memory, less what is promised (tmpfs included), below the floor plus the reservation (the profile's tmpfs included) | wait |
| 13 | No worker left by the CPU reservations or by the measured CPU use | wait |

Then the queue: runs are ordered by priority (one level outranks any waiting time), then by the
moment they asked, interactive work thirty seconds ahead. A run starts when it is the first that can.
One that cannot start is skipped, so a small run is not held by a large one, with one protection
against starvation: a background run that has waited two minutes and would fit once the running
background work ends makes newer background runs wait for it. Background runs are also limited to
the machine's **slots** (one per four cores and per eight gigabytes, between 1 and 8, unless set), and
runs that name the same `--exclusive` group never overlap.

What "promised" means: an admitted run holds the reservation of its profile until it ends. As its
processes actually occupy memory, that part moves from "promised" to "measured as used", so nothing is
counted twice. Resources a run registers (a container, a database) are counted the same way, dimension by
dimension: what an adapter measured in a dimension is subtracted from what was registered in that
dimension only. `forjen engine status` shows the memory promised to runs, to resources and to other
engines, and, when there is any, the disk and tmpfs promised and not yet written; the same figures are in
`capacity` of the snapshot (`resources_mb` includes the tmpfs of resources; `disk_promised_mb` and
`tmpfs_promised_mb` are the storage figures).

Memory pressure is read on one scale from 0 to 1, where 1 is critical. On Linux it is the share of
the last ten seconds in which every task was stalled on memory, with a tenth of the time already
critical, and it is the worse of two readings: the machine's (`/proc/pressure/memory`) and that of the
memory cgroup where a memory limit applies (its `memory.pressure`), because tasks inside a limit stall
against it long before the whole machine does. On macOS it is the level the system reports: normal 0,
warning 0.5, critical 1. The default limit holds work only at critical; set `pressure_limit = 0.5` to also
wait at the macOS warning level.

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

The built-in profiles reserve no disk and no tmpfs. A profile is data: `admitted`, `interactive`,
`min_workers`, `max_workers`, `memory_mb`, `worker_memory_mb`, `disk_mb`, `tmpfs_mb`, `nice`,
`stall_timeout_secs`, `run_timeout_secs`, `worker_env`. `disk_mb` is storage the run is expected to write
on disk and `tmpfs_mb` storage it writes to tmpfs (counted against memory too); both are 0 unless the
profile says. The machine changes these and adds its own under `[engine.profiles.<name>]`. The command
receives the width it was admitted with in `FORJEN_WORKERS` and in every variable the profile lists in
`worker_env`, so a test runner or a compiler starts that many workers and no more.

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

Where somebody else may write the ledger, that is not enough: what it records about a process is a
claim. That is every queue the machine shares, and any queue whose ledger is in a directory that is not
the user's alone (a queue apart placed in a directory a group writes). There a recorded process is
signalled only if the process itself names the run: its environment contains `FORJEN_RUN_ID` with that run's identifier, which only its user
(or root) can read, in `/proc/<pid>/environ`. A process that does not, or whose environment cannot be
read, is reported as an `unproven-processes` incident and left running, and the run is left `orphaned`
instead of closed. On macOS there is no such file to read, so a queue whose ledger others may write
never signals a process there: it only reports (and no queue is shared there at all, see [One queue
per machine](#one-queue-per-machine)). The consequence is that each user's own maintenance (or root's) closes that
user's orphans; another user's maintenance reports them and leaves them alone.

### Pressure while runs are going

Pressure used to be a condition for starting a run and nothing once it was going. Each supervisor now
follows the memory pressure it reads (the scale and the sources are under [Admission](#admission))
for as long as its run lasts. It counts as pressure when it reaches `pressure_limit` (1.0, critical, by
default).

- **It is recorded.** The start of an episode is an event `pressure` on the run (the level and the
  machine's available memory), its end is `pressure-over` (how long it lasted), and the time spent under
  it accumulates in `usage.pressure_seconds` of the run (absent when there was none). The machine's own
  record gets an incident `pressure-while-running`, with the runs that were going, at most once a minute
  however many runs see the same episode.
- **Nothing is stopped by default.** `under_pressure = "report"` only writes the above.
- **`under_pressure = "shed"` is opt-in.** When pressure has lasted `pressure_grace_secs` (20), more
  than one background run is going and this run is the last of them to have started, it gives way: it is
  stopped as `interrupted`, class `infrastructure`, exit `75`, with a reason that says it was the last run
  to start and the machine could not hold them all. Only one run gives way per grace period, so that the
  pressure can be seen to ease before another does, and runs of the interactive lane are neither stopped
  nor counted as candidates. A run that is the only background run going is never stopped. The stop is
  of the machine's making, so `forjen run --retries` tries it again. The choice is a policy of least
  lost work; it does not know which run caused the pressure, and it does not replace the kernel's own
  killer if memory runs out faster than the grace period.
- **A run over its reservation** is reported once. A run of a profile that reserves memory, whose
  processes hold more than a quarter over what it reserved, plus 256 MiB, records an incident
  `over-reservation` (the profile, what it reserved, what it held). It was admitted on a figure that was
  wrong, and the report is there so that the profile gets corrected. Admission is not fooled meanwhile: what
  the run holds is already missing from the machine's available memory. Nothing is stopped for it.

### Periodic maintenance

Supervisors reconcile while they wait for room, so a run left by a dead supervisor is closed by the next
run that asks. On a machine where nothing asks, it would stay open, and its resources would stay
registered, until someone looked. `forjen engine maintain` does all the periodic work in one pass and is
safe to run at any moment and by several processes at once:

- it closes the runs whose supervisors died and releases what they provably left (the same as
  `forjen engine reconcile`, which also lists what nobody registered),
- applies the retention of the machine (as `forjen runs prune`),
- and folds the ledger's write-ahead log back into the ledger, so that a queue nobody writes to does not
  keep a journal as large as its busiest moment.

`--quiet` prints nothing when there was nothing to do; `--json` prints the pass as a document;
`--every SECS` records in the queue that something calls maintenance that often, which is what lets
`forjen doctor` tell a machine nobody scheduled from one whose schedule stopped.

FORJEN has no daemon of its own to call it. `forjen engine schedule` hands the call to the scheduler the
machine already has:

| Command | Does |
| --- | --- |
| `forjen engine schedule install [--every 300] [--binary PATH] [--user NAME]` | writes the unit and starts it. `--every` is in seconds, from 60 to 86400. `--binary` is what the scheduler calls, by default the binary running the command: give a path that outlives upgrades |
| `forjen engine schedule status [--user NAME]` | says whether the unit file is present and when maintenance last ran; exit `1` when a schedule exists and maintenance is late |
| `forjen engine schedule remove [--user NAME]` | stops and deletes the unit and records that nothing is scheduled |

The binary and the user name go into a file the scheduler reads again, so they are checked, not
escaped. `--binary` must be a full path without quotes, `%`, `$`, a backslash or control characters;
`--user` must be a plain user name (letters, digits, `_`, `.` and `-`, not starting with `-`). Anything
else is refused before a file is written.

| | macOS | Linux |
| --- | --- | --- |
| Unit | LaunchAgent `dev.forjen.maintain` in `~/Library/LaunchAgents`: runs at load and every `--every` seconds, as a background process | `forjen-maintain.service` (one-shot, `Nice=10`) and `forjen-maintain.timer` (60 s after boot, then every `--every` seconds) |
| As a user | the agent of that user | units in `~/.config/systemd/user`, driven with `systemctl --user` |
| As root | no separate case: the agent goes in the home of whoever runs the command | system units in `/etc/systemd/system`, named after the user: `forjen-maintain-NAME.service` and `.timer`, one pair per user; needs `--user NAME`, a user that may write the machine's queue, because maintenance does not run as root |

A user's own unit is found from the home the user database gives, as the queue is. As root,
`schedule remove --user NAME` removes that user's unit and does not open any queue, since the machine's
queue is not root's to write. Each user of a shared queue should have a unit of their own: the
maintenance of one user closes that user's orphans and removes that user's logs, and not another's
(see [When a supervisor dies](#when-a-supervisor-dies) and [History](#history-logs-and-what-a-run-used)).

The command the unit runs is `forjen engine maintain --quiet --every N`. `forjen doctor` and
`schedule status` call maintenance **late** when three periods pass without a pass (one missed tick is a
sleeping laptop, three is a broken timer), say how long ago it last ran or that it never did, and
`doctor` exits `1`. With nothing scheduled they only say so: that is not a problem. The text of the units
is covered by unit tests; writing and starting them on a real launchd or systemd is what `schedule
install` does on the machine of the operator who runs it.

## Resources

What a run creates outside its own processes does not die with them: a container, a temporary
database, a volume, a build directory. These are **resources**, and the contract is the same for all:

1. **Register**: `forjen resource register --kind K --name N [--memory-mb M] [--disk-mb D] [--tmpfs-mb T]`
   puts it on the books of the run and prints a token. Each figure is a different thing: `--memory-mb` is
   what its processes will hold, `--disk-mb` the storage it will take on disk, `--tmpfs-mb` the storage it
   will take in tmpfs. Say each in the dimension it is; a figure left out reserves nothing.
2. **Mark**: the creator stores the token on the resource itself (a label, a comment, a marker file).
3. **Count**: while it lives, each of its figures counts like a reservation, against its own measure:
   memory against memory, disk against free disk, tmpfs against memory (see [Admission](#admission)).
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
| `usage` | Print what it occupies now, each figure with its dimension: `memory N`, `disk N`, `tmpfs N`, in megabytes |
| `list` | Print everything of this kind on the machine, one per line: name, a tab, its sizes in the same form |

A size always says what it is a size of. `usage` prints one figure per line or several on a line, with a space
or `=` between the dimension and the number (`memory 512`, `disk=2048 tmpfs=256`); a dimension the adapter
cannot measure is left out (a printed `0` is a measurement of zero); each dimension may appear once. A bare
number (the form of 0.2.0-rc.1), an unknown dimension, a repeated one or a figure that is not a whole number
is refused: that answer is not read as a measurement, and what was last measured stays. In `list` a size that
cannot be read leaves the name listed without a size. The resource's record (`forjen resource list`, the run's
detail) carries what was registered (`memory_mb`, `disk_mb`, `tmpfs_mb`) and what was measured
(`used.memory_mb`, `used.disk_mb`, `used.tmpfs_mb`); a dimension that was never measured is absent.

What `list` shows and no run registered is **unowned**: it is put on record once, with its size,
shown by `forjen engine reconcile`, and never removed. This is how a leak that nobody registered
becomes visible instead of filling a disk silently.

The engine itself knows one kind, `tempdir` (`forjen resource tempdir`: a private directory under the
queue's `tmp/`, removed with the run). The run is given it by its path, so it is made only where that
path stays the run's own: the queue's directory belongs to the user or to root and nobody else writes in
it, and `tmp/` is the user's or root's. In a queue's directory that a group can write, the command says
so and makes nothing. Whether it is still the run's is asked by entering it by name, never through a
link. Two adapters ship as plain scripts outside the engine, in `adapters/`:
`docker-container.sh` (the token is a label; any client with the same commands works; its `usage` is
`memory` only: the writable layer and volumes are not measured) and `postgres-database.sh` (the token
is the database's comment; `DROP DATABASE` without `FORCE`, so a database in use stays until its sessions
leave and is tried again at the next sweep). The size of a database is storage, and what it costs the
machine depends on where the server keeps its data, which only whoever set the server up knows:
`FORJEN_PG_STORAGE=disk` (the default) reports `disk N`, `FORJEN_PG_STORAGE=tmpfs` is for a disposable
server whose data directory is a tmpfs and reports `tmpfs N`; any other value is refused (exit 2). Register
the database the same way (`--disk-mb` or `--tmpfs-mb`). A Redis server, a volume or a service is one
more adapter of the same four commands.

## History, logs and what a run used

The ledger keeps every run: who asked (a person, an agent and a digest of its session, a CI job), for
what (label, check, profile, priority, attempt, the run it retried, the run that asked for it), on
what code (repository, worktree, branch, commit, and a digest of the uncommitted changes), with which
FORJEN, on which machine, and how it went (times, width, exit, class, reason, cleanup). With it: its
**events** in order, **samples** of what it and the machine used every two seconds (at most 512 per
run: past that, one in two goes and the pace halves), its **resources**, and **incidents** (a kill
for memory seen by the kernel, processes that could not be killed, a lost log, an unowned resource, a
run that held well over its reservation, memory pressure while runs were going).
At admission and at the end the run records the machine's readings (available memory, swap, load,
CPU, pressure, shared memory, kills for memory counted, other runs holding room).

The command line and its environment are **not** stored: they are where secrets live. A run is
described by its label, its check and its profile. Session identifiers are stored as digests.

`forjen runs explain RUN` answers why a run ended as it did, from the ledger alone: the verdict, the
evidence as sentences (how long it waited for each reason, its peak against its reservation, how low
the machine's memory went, what changed between its admission and its end, who else held room, which
resources of other runs existed meanwhile), and, apart, **what is not known**. It never guesses.

**Logs** are files, not rows: `logs/<id[0..2]>/<id>/NNNNNN.log` (`logs/<id>/NNNNNN.log` in a queue
several users share), one record per line with the stream and the time, compressed when a segment is
closed. `forjen runs logs RUN` reads them while the run is still going (`--follow`), partially (`--tail`),
or as JSON records.

- **Redaction** happens before anything is written: tokens of known shapes, values of sensitive
  assignments, private keys, credentials in URLs, plus the patterns in `[engine.logs] redact`.
  The ledger's reasons pass through the same filter.
- **Caps**: one run keeps at most `max_run_mb` (64). Past it the middle is dropped and the beginning
  and the end stay, with a marker of the gap. All logs take at most `max_total_mb` (4096): past it
  the oldest finished runs lose theirs first. An open run always keeps its own.
- **Retention**: logs `keep_days` (30), runs `history_days` (365, 0 keeps everything). Applied at
  most once an hour by whichever supervisor notices, or now with `forjen runs prune` or
  `forjen engine maintain`. Incidents on the machine's own record and operator operations older than
  `history_days` go with the runs. A run whose log was removed says `expired`, not nothing. A log directly
  in `logs/` that no record names is removed only when nothing in it was written for `history_days`
  (never when that is 0), and an expired one only when nothing in it was written after its run ended: a
  ledger that was started again, or an older copy put back, does not know of runs whose logs are there.
  Until then such a log takes room that `max_total_mb` does not count.
- **A disk that fills** is not silent: a log that cannot be written is recorded on the run
  (`log: lost`, incident `log-lost`), the run goes on, and admission holds new work below the disk
  floor.
- **Permissions**: a user's own queue is private to the user, logs and temporary directories included
  (`700` and `600`). In a queue the machine shares, the modes are the ones in
  [One queue per machine](#one-queue-per-machine): one member can read another's logs (already
  redacted), but a run's log is written only by its user, and nobody can remove or rename what another
  user made in the areas. The ledger is writable by the whole group.
- **Whose maintenance removes what.** In a shared queue a user can remove only the logs of their own
  runs. A log this user cannot remove (it is another user's) keeps its record: the run is not marked
  `expired` and its row is not pruned from the history until its owner's maintenance, or root's, removes
  the log. So history past its limit can stay for as long as that user does not run maintenance.

History belongs to the machine, not to the working tree: removing a worktree, a branch or an agent
session removes nothing from it.

### One history across machines

Each machine keeps its own ledger. `forjen runs export` writes finished runs as JSON lines, and
`forjen runs import` merges an export into another machine's history: runs keep their identity and
their machine of origin, importing twice adds nothing, and logs stay where they were written (an
imported run says its log is `remote`). That gives one logical history, queryable anywhere, without a
service in the middle.

A queue can also name the machines it reaches, and then neither the export nor the transfer is done by
hand. In the settings of the queue (its `config.toml`, or `/etc/forjen/config.toml` for the machine's
queue):

```toml
[engine.remotes.builder]
command = ["ssh", "-o", "BatchMode=yes", "builder"]   # runs one shell line on that machine
binary = "forjen"         # FORJEN there; "forjen" if absent
origin = "builder-host"   # what that machine calls itself in its runs (their `origin`, its host name)
timeout_secs = 120        # for `runs sync` only; default 120
```

The name is lowercase letters, digits and dashes, and `command` is required. FORJEN does not open a
connection of its own: it runs `command` with one more argument, the line `'BINARY' 'ARG' …` with every
word quoted for a POSIX shell, so `command` has to end in something that gives that one argument to a
shell on the other machine (`ssh` does). What is typed here is read there exactly as typed; nothing of it
is run by the shell there.

- **`--remote NAME`**, before or after the subcommand, sends a command to that machine's FORJEN: `runs
  list`, `show`, `logs`, `explain`, `export`, `cancel` and `engine status`, `snapshot`, `profiles`,
  `operate`, `pause`, `resume`. The output, the errors and the exit code are that machine's, and the
  answer has no time limit. Any other command is refused (exit `126`): the rest is about the machine and
  the code it is typed on. A name this queue does not declare is said, with the names it does. Cancelling
  or pausing there is written in that machine's ledger and carried out by that machine's supervisors.
- **`forjen runs sync [NAME…] [--since HOURS]`** brings the finished runs of those machines (with no
  name, every declared machine) into this ledger by asking each for a `runs export`. The first time it
  asks for everything; afterwards it asks from the time of the last sync, minus a day, because a run that
  was still going then is only exported once it ends. `--since` chooses how far back. Merging a run twice
  adds nothing, and each machine prints `NAME: N run(s) added, M already here or not finished there`. A
  machine that does not answer (or answers with a failure, or takes longer than `timeout_secs`) is
  reported on standard error and does not keep the others from arriving; the exit code is `1` if any
  failed.
- **Logs stay on the machine that wrote them**: capped, compressed, expired and with their secrets
  masked there, before they were written. A run brought by `sync` has `log: remote`. `runs logs RUN` for
  such a run reads it from the machine that declares that run's `origin` as its own, when exactly one
  does; otherwise it says on which machine the log is (`runs logs RUN --remote NAME`) and exits `1`.
- **Who may ask** is whoever the reaching command lets in. FORJEN adds no listener, no credential and no
  service: the other machine's FORJEN runs as the user the command logs in as, with that user's access to
  its queue.

Reaching a machine does not make the two queues one: each admits only on its own machine, and what is
promised there is not counted here.

An export is read as data from somewhere else, not as this machine's own ledger. Every run it names
must have a run identifier (nothing else is ever turned into a path under the home), a line may
carry only the records of its own run, a line is refused past 32 MiB, and a refused line leaves
nothing behind. What a machine imports can never be signalled, released or waited for here. A
finished time ahead of now is clamped to now, so that a run cannot outlive every retention. Two limits
apply to what a remote sends: an answer larger than 256 MiB is refused (ask for less with `--since`),
and `runs sync` imports only runs whose `origin` equals the `origin` declared for that remote, when one
is declared; a run that claims another origin makes the import fail. A plain `runs import FILE` does
not check the origin.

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

A machine should be moved to one engine in one step; this is for the time in between. A queue that
declares `[[engine.peers]]` has said how the others are counted, so it does not look for runs of other
FORJEN queues (see [One queue per machine](#one-queue-per-machine)).

## Configuration

The settings are a TOML file, and which one depends on the queue ([One queue per
machine](#one-queue-per-machine)):

| Queue | Settings file |
| --- | --- |
| A user's own | `config.toml` in the queue's directory, `~/.local/state/forjen/config.toml` of the home the user database gives |
| A queue apart | `config.toml` in that directory |
| The machine's | `/etc/forjen/config.toml` only, root's, with the conditions of the machine file |

Unknown keys are an error. It is written by a person or by the machine's provisioning; a repository
cannot change it. In the machine's queue it holds the settings of every user of it and nobody but
the administrator can change it.

```toml
[engine]
enabled = true            # false: runs are supervised and recorded, nothing waits for room
role = "workstation"      # or "ci". FORJEN_ENGINE_ROLE overrides it, except in the machine's queue
# slots = 4               # background runs at once; sized from the machine when absent
memory_floor_mb = 4096    # stays free for everything else (never more than an eighth of the machine)
interactive_floor_mb = 3072
swap_limit = 0.5
pressure_limit = 1.0      # 1 is critical; 0.5 also waits at the macOS warning level
under_pressure = "report" # or "shed": the last background run to start gives way under pressure
pressure_grace_secs = 20  # how long pressure must last before "shed" stops a run; at least 1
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
disk_mb = 2048            # storage the run writes on disk
tmpfs_mb = 512            # storage it writes to tmpfs (counted against memory too)
worker_env = ["E2E_WORKERS"]

[engine.resources.container]
probe = ["/path/to/adapters/docker-container.sh", "probe"]
release = ["/path/to/adapters/docker-container.sh", "release"]
usage = ["/path/to/adapters/docker-container.sh", "usage"]
list = ["/path/to/adapters/docker-container.sh", "list"]

[engine.remotes.builder]  # another machine, reached with a command (see One history across machines)
command = ["ssh", "-o", "BatchMode=yes", "builder"]
```

What decides where the queue is lives outside this file, in `/etc/forjen/engine.toml`, owned by root (for
the machine's queue this file is `/etc/forjen/config.toml`, beside it):

```toml
authority = "/var/lib/forjen"   # laid out by root: see "The directory it names" above
isolation = "allow"             # or "deny" (the default when absent): whether a process may ask for a queue apart
```

The labels `session`, `agent`, `task`, `plan`, `workflow`, `deploy` and `worker` can also be declared
by whoever starts the run, as `FORJEN_TASK`, `FORJEN_PLAN` and so on: a declared label wins.

## The ledger's versions

The file name carries the generation of the layout (`ledger-v1`). Within a generation changes are
additive, and details live in JSON columns that old readers ignore. Inside the file the tables carry a
version number (SQLite's `user_version`). A FORJEN that finds an older version brings it forward in place,
one step at a time, inside the transaction that opens it; nothing is dropped or rewritten. A FORJEN that
finds a version written by a newer one refuses it and says so; it never guesses at a layout it does not
know.

| Version | FORJEN | What it added |
| --- | --- | --- |
| 1 | 0.2.0-rc.1 | The first layout of the engine |
| 2 | 0.2.0 | The three storage dimensions of resources: `tmpfs_mb` reserved, and what was measured in memory, disk and tmpfs. The single `usage_mb` of version 1 is kept in its column but is not read as any dimension: it said megabytes of nobody knows what |

A binary of 0.2.0-rc.1 refuses a ledger at version 2, so a ledger opened by 0.2.0 is not going back.
A change of generation uses a new file and leaves the old one where it is, so the previous FORJEN keeps
working with its own; history moves between them with `runs export` and `runs import`, whose line
format is the stable one.

## Platforms

| | Linux | macOS |
| --- | --- | --- |
| Memory, swap, load, disk | `/proc`, `statvfs` | `sysctl`, `vm_stat`, `statvfs` |
| Limits of a container or VM | cgroup v2 (and v1 memory): the limit is the machine | not applicable |
| CPU in use | measured between two samples | **not measured: the load average is used** |
| Memory pressure | pressure stall information, when the kernel has it: the worse of the machine's and the memory cgroup's own | the system's level |
| Machine identifier (a queue belongs to one machine) | `/etc/machine-id`, else `/var/lib/dbus/machine-id`; none in many containers | `kern.uuid` |
| Supervisors of other queues | read from `/proc/*/cmdline` | read from `ps` |
| One queue for several users | with `fs.protected_hardlinks = 1` | **not available: each user has a queue** |
| Periodic maintenance | systemd service and timer | launchd LaunchAgent |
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
- **It is not a boundary against the user.** Where there is no machine file, a process that sets
  `FORJEN_ISOLATED_ENGINE` gets a queue apart; where the machine declares its queue, only if the file says
  `isolation = "allow"`. Memory is still measured for real there,
  so an overloaded machine still makes that queue wait, but its reservations are invisible to the
  others. The environment variables `FORJEN_HOME`, `HOME` and `XDG_STATE_HOME` do not move the queue.
- **It is not a boundary between the members of a shared queue.** The group that may write the machine's
  queue directory can read each other's runs and logs, cancel, pause and misreport each other's runs, and
  withhold history, because it writes one ledger. It cannot change the queue's settings, make another
  user's FORJEN run a command, write or remove outside the queue, or signal a process that does not name
  the run.
- **It cannot prove that two queues are the same machine's.** The check for runs of another queue reads the
  process table and recognizes a supervisor by its exact command line. It sees only supervisors whose command
  has started, cannot see other users' processes where `/proc` is mounted with `hidepid`, does not look from a
  queue apart or from a queue that declares `[[engine.peers]]`, and is a net for honest mistakes, not a
  defence against a process that hides or imitates one.
- **`shed` is a policy, not a guarantee.** It is off by default. It gives way with the last background
  run to start, one run per grace period, and only while another background run keeps going; it does not
  find the run that caused the pressure and cannot act faster than the kernel's own killer.
- **It does not measure what a run writes.** The disk and tmpfs a profile reserves are held whole for the
  run, and only registered resources are measured, by their adapters, in the dimensions the adapter
  names.
- **Maintenance is only as regular as the scheduler.** With no `schedule install`, what a dead run left on
  a machine nobody asks is closed when the next run asks for room. The units are tested as text; real
  installation is a step of the operator.
- **Reaching another machine is not joining its queue.** `--remote` and `runs sync` read history and logs
  and send operations to the queue over there; admission on each machine counts only that machine, and
  FORJEN offers no network service for it.
- **It does not confirm a kill it cannot see.** Without a readable kernel log, or with a user-space
  killer, a kill is `killed-unknown` with the counters that were read.
- **On macOS, CPU room follows the load average**, which lags about a minute and counts threads
  waiting to run. Admission there is conservative after a burst and can be late to notice one.
- **It cannot re-run a run for you.** The command line is not stored, so retrying is done by whoever
  knows the command (`--retries` does it while the client is alive).
- **`runs logs --follow` polls.** It reads the log again at each step; it is meant for a person
  watching one run.

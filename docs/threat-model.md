# Threat model

## What is protected

| Asset | Why it matters |
| --- | --- |
| The developer's machine and credentials | FORJEN is pointed at repositories whose content the developer has not read |
| The integrity of a verdict | A pass is acted on: merged, certified, reused |
| The developer's files | FORJEN writes into repositories that hold other people's work |
| The policy | It is the definition of "worse" |

## Who can attack

1. **The author of a repository or of a change** (a person or an agent): controls every tracked file,
   including the profile, instruction files, source, manifests and CI definitions.
2. **Content an agent reads**: instruction files, comments, issue text, tool output: can try to steer
   the agent, and through it FORJEN's invocation.
3. **A pack's author**: controls data FORJEN loads.
4. **Another process on the same machine** owned by the same user: can read and write FORJEN's state.
5. **Another user of the same machine who shares its queue** (a member of the group of the directory
   `/etc/forjen/engine.toml` names): can read and write the queue, and so the ledger.
6. **Another machine that this one reaches** (`--remote`, `runs sync`): its FORJEN answers with its history
   and its logs.

Out of scope: an attacker with the user's shell, with write access to `.git/config` or `PATH`, or with
root. They need no help.

## Threats and what answers them

| # | Threat | Answer | Residual risk |
| --- | --- | --- | --- |
| T1 | Reading a repository executes its code (git hooks, `core.fsmonitor`, `diff.external`, pagers, package manifests, `conftest.py`, build scripts) | The static crate spawns only `git`, read-only, with those settings neutralized (and, where uncommitted files are counted, the repository's own `filter.*` programs); discovery reads manifests as text and never invokes a package manager | A bug in `git` or in a tree-sitter grammar on hostile input |
| T2 | A profile makes FORJEN run an arbitrary command | Consent per machine, bound to the hash of the exact command set and shown before approval. The approval is a person's: a session an agent drives is refused whatever it passes, a session without a terminal can only present the fingerprint a person pinned after reading, and every approval, withdrawal and refused attempt is journaled (`approvals.jsonl`) | A person approving without reading. An agent that runs with the person's permissions can still remove its own marker or write the approval file: the journal and the marker make that a deliberate, traceable act instead of a silent one, not an impossible one. Where that is not enough, run the commands only in a pipeline whose definition the agent cannot change |
| T3 | Path traversal or symbolic links make FORJEN read or write outside the repository | One resolver for every path: no `..`, no absolute path, no link along the way; writes are atomic renames inside the root | Race between check and use on a file system an attacker also controls |
| T4 | A forged or edited lock makes `uninstall`/`update` delete or overwrite other files | Ownership needs the content hash to match *and* the path to resolve safely; anything else is kept and reported | None known |
| T5 | Resource exhaustion (huge files, deep nesting, pathological patterns) | Size, depth and time limits on parsing; a linear-time regex engine with a compiled-size limit; bounded output capture; command time limits with process-group termination | Slow but bounded work on very large repositories |
| T6 | Prompt injection through repository content | FORJEN interprets no natural language. Instruction files are scanned for hidden Unicode and reported. The harness block tells agents that policy is not theirs to edit | The agent itself may still obey injected text in other ways |
| T7 | A change weakens the policy to pass | The base's policy governs; deltas are classified; a loosening passes only alone, with an audit entry | A reviewer approving a loosening without reading it |
| T8 | A change hides debt (moves code to excluded or test paths, marks it generated, splits it) | Scope-escape detection; lineage through moves and splits; group accounting for splits | New evasion patterns: each becomes a conformance case |
| T9 | A check that proves nothing reports success | Signature, canary in a disposable copy, or an explicit, reported acceptance; otherwise `insufficient` | A check that is effective for the canary and blind elsewhere |
| T10 | Stale or forged evidence is reused | Keys cover command, environment, lockfiles, tool version and content; evidence lives outside the working tree; certification is by tree id | Same-user tampering with the state directory (see T12) |
| T11 | A partial run is presented as full | Scope is part of the report; only a full run on a clean commit certifies; `unable` has its own exit code | Consumers that read only "exit code is not 1" |
| T12 | Another local process edits consent, evidence or the queue | Files are user-private (in a user's own queue the directory is `700` and the files `600`); nothing there grants more than the user already has. In a queue the machine shares the ledger belongs to the group and what a run writes to its user: see T19 | By design not a boundary between processes of one user |
| T13 | A malicious pack | Packs are data only: definitions, guides, texts. File names are allow-listed, each file is parsed against its schema, nothing is executed. The lock records each pack's hash. Skills and rules of a pack are refused when they hold characters a reviewer cannot see, are listed in the plan before they are written, and cannot take the names of the tool's own | A pack's `stacks` propose commands; they still need consent. A pack's guides, skills and rules are **instructions agents will read**: adding a pack is trusting its author with them, as with any `AGENTS.md`. Read a pack before adding it (`forjen pack show`) |
| T14 | Secrets leak into reports, logs or evidence | Environment values enter keys only as hashes; output tails are bounded and stay local; nothing is sent anywhere | A project command that prints a secret: its tail is stored locally |
| T15 | FORJEN harms other work on a shared machine | It signals only process groups it created; admission never stops a foreign process; waiting times out into "not run" | A heavy command starved by processes outside FORJEN |
| T16 | History from another machine, or a report from another system, makes this machine delete, signal or wait | An export names runs by identifier only, and nothing else becomes a path; a line carries only its own run's records; imported and observed runs are never signalled, never hold room and never wait in the queue; a resource of another machine claims nothing here | None known. An export is trusted for what it *says* happened elsewhere: FORJEN cannot check another machine's history |
| T17 | The baseline moves to a commit that failed: a push over a red run is compared with it, and what it let in becomes existing debt | The action compares with the newest ancestor whose run of the same workflow passed, never with a red tip; a pull request is never compared with a run of its own branch, which executes the workflow its author pushed; without permission to list the runs it stops (126) instead of falling back | A branch that never had a passing run is compared with its previous tip, and says so in a warning. A push that itself removes the gate from the workflow of a branch passes unjudged and becomes the baseline: the workflow file needs the protection of the hosting service (a required workflow, review of its changes), and a `[[protected]]` entry on the step makes the edit a finding for whoever still runs the gate |
| T18 | The date is moved back so that an exception that ended applies again | A run with a given date (`FORJEN_TODAY`) says so in its verdict and certifies nothing; the action unsets it | Locally the pass is still printed: the control is the pipeline |
| T19 | A member of a shared queue acts on another member's runs or state | The queue is declared by root: `/etc/forjen/engine.toml` must belong to root, not be writable by group or others, sit in a directory that is root's and not be a link; a file that is not right stops every command that needs the queue instead of being skipped. The queue's directory is laid out by the administrator and only root writes in it: its users write in `ledger/` (`2770`, the group's, not sticky), `logs/` and `tmp/` (`3770`, sticky), so none of them can put another directory or a link where the ledger, the logs or a run's temporary files are; any other layout is refused. A queue is shared only where the system refuses a second name for another user's file (Linux with `fs.protected_hardlinks = 1`; never on macOS), because a hard link to somebody's file in the place of a ledger file would be written by whoever opens the ledger next; a ledger file with a second name is not opened. The queue's settings, which name the commands that adapters and `--remote` run, are read only from `/etc/forjen/config.toml` under the same conditions; nothing inside the shared queue is read as settings, and `forjen doctor` reports a `config.toml` left there; a user's own queue reads its `config.toml` only when the file and its directory are that user's and nobody else can write them. Nothing is written, created, read or removed through a symbolic link: directories are held open and entered by name, files are opened with `O_NOFOLLOW`, the ledger is opened refusing links, with triggers and views off and SQLite's defensive mode on, so nothing a member plants in the file runs in another's hands. What a run writes is its user's: its log directory is `2750`, its files `640`, its temporary directory `700`, and both are made directly in `logs/` and `tmp/`, which are sticky and root's, because the owner of a directory can rename what others keep in it whatever its mode; a temporary directory is made only where its path cannot be made to lead elsewhere. Where somebody else may write the ledger, reconciliation signals a process only if the process names the run in its own environment (Linux); otherwise it reports it and leaves the run `orphaned`. Users outside the group have only the access the administrator gave the directory | Members share one ledger, so they can operate the queue and forge it: cancel and pause each other's runs, misreport them, and withhold history. They cannot make another user's FORJEN run a command, write or remove outside the queue, signal a process that does not name the run, or read another run's temporary directory. Residual risks that remain: a member can deny service to the others (fill the disk, hold the slots, flood the ledger); the logs and the history of the queue are only as true as its least trusted member; a member can take the place of the log of a run that is still waiting, whose log is then recorded as lost; a log kept in `logs/<2 hex>/` by 0.14.0 or earlier can be moved by the owner of that directory, or hidden behind another, until retention removes it; on a machine that mounts `/proc` with `hidepid` another user's queue and processes are invisible (`doctor` warns on a user's own queue); on a system that is not Linux a shared queue can only report orphans, never stop them; an adapter's `release` receives the name the ledger recorded, which a member can write, so an adapter must prove what it removes with the token kept in the resource and treat the name as data; and the check of a process before a signal is repeated, not atomic. It is not a boundary between members: use a queue for each user, or separate machines, where that is not acceptable |
| T20 | A process leaves the machine's queue to avoid waiting (`FORJEN_ISOLATED_ENGINE`, or moving `FORJEN_HOME`, `HOME` or `XDG_STATE_HOME`) | The environment variables that used to place a queue place nothing. A queue apart has to be asked for by name, is announced on standard error at every run, is marked in the process table, is reported by `forjen doctor`, and where the machine declares its queue it is refused unless `/etc/forjen/engine.toml` says `isolation = "allow"` (the default there is deny). A queue of another user that has a run going makes this one wait (`another FORJEN queue has a run going on this machine`); a supervisor is recognised only by its exact command line | Not a boundary against a user: where there is no machine file, or it allows isolation, a queue apart is deliberate, and a user can run work outside FORJEN altogether. The detection of another queue reads the process table, sees only supervisors whose command has started, cannot see other users' processes under `hidepid`, and does not look from a queue apart or from a queue that declares `[[engine.peers]]` |
| T21 | A reached machine, or the command that reaches it, makes this machine run or reveal what it should not | FORJEN adds no listener, credential or service. The machines and the commands that reach them are declared in the queue's own settings (`config.toml`, or `/etc/forjen/config.toml` for the machine's queue, root's), never by a repository or by a member of a shared queue. The line sent is quoted word by word, so the shell on the other machine reads what was typed here and runs nothing of it. An answer larger than 256 MiB is refused. A log is read where it was written, so its redaction, cap and expiry were applied there. `runs sync` merges through the same import as an export (T16), accepts only runs whose `origin` is the one declared for that machine, and clamps a finished time ahead of now | Whoever the reaching command lets in may ask that machine's FORJEN, as the user it logs in as, with that user's access to its queue; the one who writes the settings chooses what runs. The other machine's history and logs are trusted for what they say; an exported run is trusted for what it says happened elsewhere (T16). When no `origin` is declared for a machine, its runs are not checked against one |
| T22 | An organization's harness is used to make FORJEN run or reveal what it should not: a workspace with a script, a hook or a link planted in a repository; a credential in an agent file; one organization's state read or written as another's | Discovery and import read text and run no script, hook, build or network, follow no symbolic link, read to a bounded depth and never write to the repositories. Hooks, MCP, settings and scripts are classified `adapter` and never imported; a file with a credential is `secret-bearing`, refused by path and line, its value never shown. The state of each organization is under `$FORJEN_HOME/orgs/<org>/`, and sources that name different organizations stop the command (exit 126) before anything is read or written. `update` commits, pushes and fetches nothing | A namespace is a directory, not a boundary: whoever can read the user's `FORJEN_HOME` reads every organization's state. Classification is by name and text, so a pack item must still be reviewed before it is distributed. Identity is the root commit and is not a proof of origin |

## Explicit non-goals

- Sandboxing approved commands.
- Being a boundary against the user who owns the working tree. **A local hook can always be bypassed.**
  Enforcement belongs where the author of a change has no write access.
- Telling a script a person wrote from a script an agent wrote. An agent's session is refused by its
  marker. A script without that marker that reads the fingerprint (`forjen trust --json`) and presents
  it (`--fingerprint`) approves, exactly as a person's pipeline does: the journal records it, and
  nothing prevents it. Only a fingerprint pinned where the agent cannot write is a person's approval.
- Being a boundary between the members of a shared queue, or against whoever administers the machine and
  the queue's directory. The group that shares a queue is trusted with the ledger, and with nothing outside
  the queue (T19).
- Isolation between crates. They are one process.
- Detecting malicious code. FORJEN measures structure; it is not a malware scanner or a SAST tool, though
  it can ratchet the findings of one.

## How this is checked

Every row with a test has it in `crates/forjen-cli/tests/adversarial.rs` (T1, T3, T4, T5, T6, T2),
`crates/forjen-cli/tests/cli.rs` (T2, T7, T9, T10, T11), `crates/forjen-cli/src/materialize.rs` (T3, T4),
`conformance/ratchet/` (T7, T8) and `crates/forjen-engine` (T15, T16). For the shared queue (T19, T20):
the unit tests of `crates/forjen-engine/src/authority.rs` (who may declare the queue, what the environment
cannot move, a declaration that is not root's, `isolation` allowed or not, a queue directory laid out
any other way than its administrator's), the unit tests of `sys.rs`, `config.rs`, `procs.rs`, `logs.rs`,
`resources.rs`, `reconcile.rs` and `store.rs` (links are not followed to write, read or remove, the
settings are root's or the user's own, a temporary directory is made only where its path stays the
run's, a ledger somebody else may write is not taken at its word, what is planted in the ledger does not
run, a supervisor is recognised only by its exact command line),
`crates/forjen-cli/tests/engine.rs`, and `scripts/evidence/shared-queue.sh`, which was run on a Linux
kernel in a container with two real users and passed at the commit that carries this text. No pipeline
run of it is cited here. For
reaching another machine (T21): `crates/forjen-cli/src/remote.rs` (what travels is read there as it was
typed) and `crates/forjen-cli/tests/engine.rs` (history, logs and a cancellation reached through a shell
command, and what is refused). Real `ssh` between two machines is not exercised by a test. A new evasion
found in the field is first written as a failing case.

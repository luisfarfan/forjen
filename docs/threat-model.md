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

Out of scope: an attacker with the user's shell, with write access to `.git/config` or `PATH`, or with
root. They need no help.

## Threats and what answers them

| # | Threat | Answer | Residual risk |
| --- | --- | --- | --- |
| T1 | Reading a repository executes its code (git hooks, `core.fsmonitor`, `diff.external`, pagers, package manifests, `conftest.py`, build scripts) | The static crate spawns only `git`, read-only, with those settings neutralized; discovery reads manifests as text and never invokes a package manager | A bug in `git` or in a tree-sitter grammar on hostile input |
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
| T12 | Another local process edits consent, evidence or the queue | Files are user-private; nothing there grants more than the user already has | By design not a boundary between processes of one user |
| T13 | A malicious pack | Packs are data only: definitions, guides, texts. File names are allow-listed, each file is parsed against its schema, nothing is executed. The lock records each pack's hash. Skills and rules of a pack are refused when they hold characters a reviewer cannot see, are listed in the plan before they are written, and cannot take the names of the tool's own | A pack's `stacks` propose commands; they still need consent. A pack's guides, skills and rules are **instructions agents will read**: adding a pack is trusting its author with them, as with any `AGENTS.md`. Read a pack before adding it (`forjen pack show`) |
| T14 | Secrets leak into reports, logs or evidence | Environment values enter keys only as hashes; output tails are bounded and stay local; nothing is sent anywhere | A project command that prints a secret: its tail is stored locally |
| T15 | FORJEN harms other work on a shared machine | It signals only process groups it created; admission never stops a foreign process; waiting times out into "not run" | A heavy command starved by processes outside FORJEN |
| T16 | History from another machine, or a report from another system, makes this machine delete, signal or wait | An export names runs by identifier only, and nothing else becomes a path; a line carries only its own run's records; imported and observed runs are never signalled, never hold room and never wait in the queue; a resource of another machine claims nothing here | None known. An export is trusted for what it *says* happened elsewhere: FORJEN cannot check another machine's history |
| T17 | The baseline moves to a commit that failed: a push over a red run is compared with it, and what it let in becomes existing debt | The action compares with the newest ancestor whose run of the same workflow passed, never with a red tip; a pull request is never compared with a run of its own branch, which executes the workflow its author pushed; without permission to list the runs it stops (126) instead of falling back | A branch that never had a passing run is compared with its previous tip, and says so in a warning. A push that itself removes the gate from the workflow of a branch passes unjudged and becomes the baseline: the workflow file needs the protection of the hosting service (a required workflow, review of its changes), and a `[[protected]]` entry on the step makes the edit a finding for whoever still runs the gate |
| T18 | The date is moved back so that an exception that ended applies again | A run with a given date (`FORJEN_TODAY`) says so in its verdict and certifies nothing; the action unsets it | Locally the pass is still printed: the control is the pipeline |

## Explicit non-goals

- Sandboxing approved commands.
- Being a boundary against the user who owns the working tree. **A local hook can always be bypassed.**
  Enforcement belongs where the author of a change has no write access.
- Telling a script a person wrote from a script an agent wrote. An agent's session is refused by its
  marker. A script without that marker that reads the fingerprint (`forjen trust --json`) and presents
  it (`--fingerprint`) approves, exactly as a person's pipeline does: the journal records it, and
  nothing prevents it. Only a fingerprint pinned where the agent cannot write is a person's approval.
- Isolation between crates. They are one process.
- Detecting malicious code. FORJEN measures structure; it is not a malware scanner or a SAST tool, though
  it can ratchet the findings of one.

## How this is checked

Every row with a test has it in `crates/forjen-cli/tests/adversarial.rs` (T1, T3, T4, T5, T6, T2),
`crates/forjen-cli/tests/cli.rs` (T2, T7, T9, T10, T11), `crates/forjen-cli/src/materialize.rs` (T3, T4),
`conformance/ratchet/` (T7, T8) and `crates/forjen-engine` (T15, T16). A new evasion found in the field is
first written as a failing case.

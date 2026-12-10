# FORJEN Product Constitution

This is the canonical statement of what FORJEN is for and what it is not. Every change, every review
and every plan is judged against it. It is short on purpose: a rule that cannot be checked in review
does not belong here.

**Authority.** Only a person changes this document, in a pull request that changes nothing else.
Agents read it, cite it and apply it; they never edit it, and they never widen what FORJEN does on
their own judgement. A change of scope (a new command family, a new kind of document, a new class of
thing FORJEN manages) needs a person's explicit approval in the pull request that introduces it. No
tool, rule or engine governs this document: review does.

## Mission

FORJEN is a continuous engineering engine for people and AI agents: it sets the standard a codebase
is held to, assures that no change makes it worse, makes the work of verifying cheaper, and improves
that standard only on evidence. One native binary, no server, no telemetry.

## The four pillars

Every capability belongs to exactly one pillar. A capability that belongs to none does not belong in
FORJEN.

| Pillar | What it does | Today |
| --- | --- | --- |
| **Foundation** | Sets the standard: what a repository and an organization agree to, distributed and kept in step. | profiles, packs, `init`/`update`/`rollback`, `harness`, `fleet`, contracts and schemas |
| **Assurance** | Proves the change did not make things worse, on the exact tree. | `verify`, the ratchet, proven checks, `certified`, `mutate`, `backtest` |
| **Efficiency** | Makes verifying cheaper and safer to run on a shared machine. | `run`/`engine` admission, reuse of a proof on the same content, `self` and `tools` life cycle |
| **Evolution** | Changes the standard only on measured evidence, reviewed by a person. | `lab`, `pipeline discover`, proposals published into a pack's source |

## The admission test

A capability enters FORJEN, and stays in it, only if the pull request answers each question with
evidence. "Probably", "might be useful" and "for completeness" are not answers.

1. **Mission.** Which pillar does it serve, and how does it directly make a codebase hold its standard,
   prove a change, cost less to verify or improve on evidence?
2. **Universal.** Would an unrelated organization with another stack use it unchanged? Anything that
   names one adopter (its repositories, services, machines, products or people) stays in that adopter's
   harness, as configuration, a pack or an adapter.
3. **Native First, KISS, YAGNI, Lean.**
   - *Native First*: what git, the shell, the operating system or an existing FORJEN command already does
     is composed, not rebuilt. A new dependency, process or file format is a cost to justify.
   - *KISS*: the simplest thing that is correct. Fewer states, fewer options, fewer documents.
   - *YAGNI*: only what a present, named need asks for. No flag, mode or extension point for later.
   - *Lean*: no work that changes nothing. A rerun with nothing to do writes nothing, starts no process
     it does not need and reaches no network.
   - *Single Source of Truth*: each fact has one owner, the file that declares it. What FORJEN derives
     from it (an inventory, a report, a digest) names that file and its hash, can be rebuilt from it, and
     is never edited in its place.
4. **No overlap.** Which tool already does this job (a package manager, a CI system, a secrets store, an
   agent runtime, another FORJEN command)? If one does, FORJEN reads its output or names it; it does not
   become it.
5. **Evidence.** What measurement, reproduced defect or field use shows the benefit, and how will the
   pull request show it (a test, a `lab` comparison, a before/after number)?
6. **Less total complexity.** What does it remove, here or in an adopter? Report the net change: lines,
   commands, options, documents, schemas. A capability that only adds must be worth more than it costs,
   and the pull request says why.
7. **Performance, security, maintainability.** What does it cost at run time on a no-change rerun? What
   does it read, write, run or fetch, and is each of those bounded, confined to its root and refused when
   unsafe? Who can change it without the author?

A pull request that fails a question is reshaped or closed. Removing a capability that fails the test
needs no other justification than this document.

## What FORJEN is not

FORJEN does not manage infrastructure, CI/CD pipelines, secrets, dependencies or agents. It reads what
they declare (`pipeline discover`, `tools check`) and names the command that changes them; it never
installs, deploys, schedules, stores credentials for, or orchestrates them. Not a hosted service, not
telemetry, not a single quality score, not a rules marketplace.

An adopter's knowledge, policy, configuration and adapters live in that adopter's harness. FORJEN gives
it generic mechanisms (packs, profiles, fleets, organization namespaces, journals, locks) and nothing
that knows its name.

## Two boundaries

- **Universal Engine, Local Solutions.** FORJEN provides mechanisms that hold for any organization. An
  optimization for one organization, repository or pipeline (a faster suite, a cache, a split job, a
  limit) is implemented in the repository that owns it: its code, its configuration, its harness or its
  pack. FORJEN measures the optimization and certifies the change; it never carries it. A finding that can
  only be fixed by changing FORJEN for one adopter is a missing mechanism, proposed as such.
- **Deterministic First, AI on Demand.** Every FORJEN command works, and gives the same answer on the
  same inputs, with no model, no agent and no network. Agents (Claude Code, Codex and others) investigate
  and implement, invoked by a person or a person's automation; FORJEN observes, measures and certifies what
  they did. FORJEN embeds no model, runs no agent, and keeps no parallel engine, server or store beside the
  files it already owns.

## How every mechanism behaves

These hold for every command that changes files or state:

- **Plan and check write nothing.** `plan`, `status`, `check`, `validate`, `--dry-run` and every
  read-only command create no file, directory, lock or cache entry in a repository, and start no
  process of the repository.
- **Incremental and idempotent.** A second run with nothing changed reports `Nothing to do` and writes
  nothing.
- **Safe under concurrency.** Each repository and each pack store is changed under its own turn; two
  runs at once never interleave writes.
- **Reversible.** Each change is journaled and undone by `forjen rollback`; a pack by
  `forjen pack rollback`; the binary by `forjen self rollback`. A person's deliberate rollback of a pack
  is respected: nothing automatic moves it forward again. (A repository's `forjen rollback` is not yet:
  the next `update` or `fleet apply` reapplies; see `docs/limitations.md`.)
- **A person's work wins.** A file a person edited is kept and reported, never overwritten. Active
  worktrees and uncommitted work are never touched without being named.
- **No hidden reach.** Nothing is committed, pushed or fetched. The network is reached only when a
  person asks for it: `forjen self` and `forjen tools check --online`.

## Certification vocabulary

Reports of readiness use three words and no others:

- **PASS**: verified by a command whose output is recorded, on the exact tree or machine named.
- **PARTIAL**: verified in part; the report names what was not verified and why.
- **BLOCKED**: could not be verified; the report names what blocks it and who can unblock it.

Exit 126 from `forjen verify` is BLOCKED, never PASS.

## Reviewing against this document

The pull request template asks the admission test's questions. A reviewer, human or agent, checks the
answers against the diff and cites the section of this document a change conflicts with.

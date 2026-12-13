# 0004 — What is being developed now, read from records that exist

Date: 2026-12-13 · Status: accepted

## Authorization

The owner authorized this widening of scope in writing on 2026-12-12: FORJEN and FORJEN Desktop show a
live, graphical view of the development cycle, within the limits of the constitution and without changing
it. No other responsibility is added: FORJEN observes, correlates and certifies; it does not orchestrate
agents, manage git or projects, run pipelines or deploy.

## Question

`lab flow` says what verifying cost, `pipeline discover` what CI declares, `harness checkouts` which
working trees exist. None says what is under way now: which sessions and agents work where, what they
committed, what waits, fails or is blocked, and whether what was integrated is released, deployed and
served. Where does that come from, who joins it, and what does it cost the agents?

## Decisions

1. **One authority.** The engine reads and joins; `live-flow` is one document for an organization, a
   repository or a session. Desktop draws it and derives nothing: it opens no transcript, ledger, git
   repository or provider.
2. **No hook, no event of our own.** Claude Code registers its open sessions with their state and keeps a
   record of each agent it starts; Codex writes when a turn starts and ends; git keeps a reflog per working
   tree; the ledger, REIN's ship states and Orca's own command hold the rest. A hook would add a process
   to every step of every agent to learn what is already on disk. Refuted by measurement, not taste: from
   a write to the document that says it, p95 is under a second (`docs/evidence/live-flow.md`).
3. **A command that takes long, not a service.** `lab live --follow` compares sizes and times of files
   twice a second, reads what changed and prints only what says something new. It ends with whoever
   started it and keeps nothing.
4. **Exact identifiers only.** A directory inside a working tree; a full commit in a history; a session's
   digest in a run; a patch identifier for a rebase or cherry-pick; the merge commit a provider names for
   a squash; the address of a job. Never a time, a branch's name or a likeness. Each relation carries its
   basis and its source, and what is not known is said with why.
5. **Who asks a provider is not FORJEN.** `lab observe` keeps `delivery-observation` lines somebody else
   wrote. The scripts in `adapters/` write them with `gh`, `glab` or a plain request, with the session of
   the person who runs them. No hidden request, no credential.
6. **What refs mean is the organization's.** `[flow]` in `harness.toml` names the refs of candidates,
   queues and turns. FORJEN knows no convention by itself.

## Discarded

- A store of events beside the ledger: it would answer "what happened" a second time, and drift.
- Joining a commit to the session that made it by the time of both: two sessions in one tree make it a
  guess. The commit belongs to the tree; the document says so.
- Reading Orca's database: its command answers the same and is its contract.

## Consequences

Agents are not told anything and spend nothing. A machine sees itself: what is open on another is not
in the document. A provider's answer is as old as the last time somebody asked, and says when.

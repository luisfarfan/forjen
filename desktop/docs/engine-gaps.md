# What the engine does not offer yet (FORJEN 0.11.1)

The desktop's redesign around the four pillars (Desktop 0.5.0) needed nothing changed in FORJEN. These are
the places where a question a person asks has no versioned document to answer it. The desktop says so
on the screen (an unknown is never drawn as 0) and does not work around it: no reading of FORJEN's
files, no parsing of text that is not a contract, no logic copied from the core. Each is a proposal for
the engine, decided by a person in its own change; none names an adopter.

Each was checked against `forjen --help`, `forjen <command> --help` and `schemas/*.v1.json` of 0.11.1.

| # | Question | What exists | What is missing | Desktop meanwhile |
|---|---|---|---|---|
| 1 | Which organizations are there? | `FORJEN_ORG`, `harness.toml` per root | a command that lists the organizations a machine knows (their roots) | the desktop asks `harness status` of each project in the run history (main checkout of a worktree) and adopts the ones that name an organization; a harness never run on this machine is named in Settings or chosen from the sidebar |
| 2 | Which planner gate is which engine run, which CI run? | `flow-report` counts each apart and says no identifier joins them | an identifier shared by a gate, the run it started and the CI job of the same tree | the three are counted apart, never added; the screen says why |
| 3 | Which agent session started which subagent, and which runs belong to each? | `lab-session.subagents` (a count), `runs list --session ID`, `runs list --parent RUN` | a session's parent session id in a printed document (no command prints `lab-session`) | Agents shows models, tokens and tools per requester; no tree is drawn |
| 4 | What does a shared run cost each agent? | `run.requester`, `run-list.parent` | attribution of one run to several requesters | the cost stays with the run's requester; nothing is split |
| 5 | What would fixing a bottleneck cost or save? | `bottleneck-report` says it is not measured | an estimate with its basis | "not measured", said in FORJEN's words |
| 6 | Is each repository of a harness certified, in one read? | `certified -C REPO [REV] [--remote M]`, one repository per process | a harness-wide certification (`harness status` with each repository's HEAD certification, or `certified` over a fleet) | one `certified` per repository, in turn, ~20 ms each, at most 200 |
| 7 | Was this tree certified on any machine of the fleet? | `certified --remote MACHINE` per machine | one answer across the machines a queue declares | asks this machine's ledger; says "on this machine" |
| 8 | Is an experiment's verdict better or worse? | `ExperimentVerdict`: `lower`, `higher`, `insufficient-evidence` | the direction that counts as better for the experiment's metric | the verdict is shown in FORJEN's word; never coloured as good or bad |
| 9 | Which machine is which in the performance report? | `perf-report` names each machine by a one-way digest of its name | the machine's name, or its engine's, beside the digest | the digests are shown as they are, and the screen says it cannot tell which is which |
| 10 | Was a change integrated, and which CI run and release carry it? | `flow-report` links `integration`, `ci`, `release`, `production` with their reason when unknown | the integrated commit in the planner's record (REIN), which then joins CI, release and deployment | Engineering Flow draws the process step by step with how many changes each step is known in, and FORJEN's reason where it is not |

Scope the desktop follows, not a gap: `lab analyze`, `lab opportunities`, `lab flow` and `lab bottlenecks`
answer for the organization in `FORJEN_ORG` (sessions, changes and bottlenecks of another organization are
not counted), and the desktop reads them as the organization chosen; with "This machine" chosen, the
screens that need an organization (Harness, Bottlenecks, Experiments) ask for one. `lab perf` and the run
history are the machine's, whichever organization is chosen, and are labelled so.

Not engine gaps, recorded where they belong:

- The window exposes no accessibility tree to macOS (VoiceOver, automation) for GPUI's custom elements:
  PRISM and GPUI Kit, `docs/prism-upstream.md`.
- Overview's last 24 hours are a floor ("≥") when the history read (Settings → history limit) ends inside
  the day: `runs list --since 24` exists; the desktop pages the history instead (Runs → Load older).

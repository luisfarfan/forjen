# What the engine does not offer yet (FORJEN 0.12.0)

The desktop's redesign around the four pillars (Desktop 0.5.0) needed nothing changed in FORJEN. These are
the places where a question a person asks has no versioned document to answer it. The desktop says so
on the screen (an unknown is never drawn as 0) and does not work around it: no reading of FORJEN's
files, no parsing of text that is not a contract, no logic copied from the core. Each is a proposal for
the engine, decided by a person in its own change; none names an adopter.

Each was checked against `forjen --help`, `forjen <command> --help` and `schemas/*.v1.json` of 0.11.1, and
again on 0.12.0 for Desktop 0.6.0: 0.12.0 closes none of them.

| # | Question | What exists | What is missing | Desktop meanwhile |
|---|---|---|---|---|
| 1 | Which organizations are there? | `FORJEN_ORG`, `harness.toml` per root | a command that lists the organizations a machine knows (their roots) | the desktop asks `harness status` of each project in the run history (main checkout of a worktree) and adopts the ones that name an organization; a harness never run on this machine is named in Settings or chosen from the sidebar |
| 2 | Which planner gate is which engine run, which CI run? | `flow-report` counts each apart and says no identifier joins them | an identifier shared by a gate, the run it started and the CI job of the same tree | the three are counted apart, never added; the screen says why |
| 3 | Which agent session started which subagent, and which runs belong to each? | `lab-session.subagents` (a count), `runs list --session ID`, `runs list --parent RUN` | closed by `live-flow` (0.13) for the sessions of its window: who started which agent, what each worked in. Past sessions still have only counts | Live draws the tree; Agents shows models, tokens and tools per requester |
| 4 | What does a shared run cost each agent? | `run.requester`, `run-list.parent` | attribution of one run to several requesters | the cost stays with the run's requester; nothing is split |
| 5 | What would fixing a bottleneck cost or save? | `bottleneck-report` says it is not measured | an estimate with its basis | "not measured", said in FORJEN's words |
| 6 | Is each repository of a harness certified, in one read? | `certified -C REPO [REV]`, one repository per process | a harness-wide certification (`harness status` with each repository's HEAD certification, or `certified` over a fleet); and the trees a person verifies are usually a worktree's or a branch's, which the main checkout's HEAD never is | one `certified` per repository's main checkout, in turn, ~20 ms each, at most 200; the screen says a worktree's pass is its branch's tree and does not carry over a merge |
| 7 | Was this tree certified on any machine of the fleet? | `certified --remote MACHINE` per machine | one answer across the machines a queue declares; and `certified --remote` refuses with exit 126 ("this command only works where it is typed") although its `--help` offers it | asks this machine's ledger; says "on this machine", and that a pass from another machine or from CI is not reused |
| 8 | Is an experiment's verdict better or worse? | `ExperimentVerdict`: `lower`, `higher`, `insufficient-evidence` | the direction that counts as better for the experiment's metric | the verdict is shown in FORJEN's word; never coloured as good or bad |
| 9 | Which machine is which in the performance report? | `perf-report` names each machine by a one-way digest of its name | the machine's name, or its engine's, beside the digest | the digests are shown as they are, and the screen says it cannot tell which is which |
| 10 | Was a change integrated, and which CI run and release carry it? | `flow-report` links `integration`, `ci`, `release`, `production` with their reason when unknown | nothing in FORJEN: REIN 3.2 writes `integrated` on `rein done`, and the records here predate it (0 of 101 archives carry it on this machine), so every later step is "not joined" until changes finish under 3.2 | Engineering Flow draws the process step by step with how many changes each step is known in, and FORJEN's reason where it is not |
| 11 | How many runs did one organization's sessions ask for? | `lab-report.totals.runs` | the runs of the organization in `FORJEN_ORG`: `lab analyze` counts the machine's runs whichever organization is set (the sessions are the organization's) | Agents labels the figure "runs on this machine, every organization" beside the organization's sessions |
| 12 | How many sessions does the lab have a transcript for? | `lab-report.sources` (`skill-events` counts sessions known only from skill logs) | a transcript count, or zero-token sessions marked as not observed | Agents shows sessions minus `skill-events` as "with a transcript" and names the rest |
| 13 | How long do a repository's changes spend in gates? | `velocity-report` `verification-minutes-per-change` | absent with its reason when no planner gate is recorded in the repository: 0.12.0 writes `0.0` (with `count` = the changes landed), which the contract's "never zero for unknown" forbids | Delivery shows it as "not on record" with the reason, never as 0 minutes |
| 14 | Did a proposal's evaluation pass, and what does the proposed skill say? | `lab proposals --json` says `evaluated` whether it passed or failed; the verdict and the text are only in files of the lab | a document with a proposal's evaluation (verdict, evidence level, what failed) and its files, read by id | Skill proposals says that FORJEN approves only what passed; the brief has the agent show the text and the verdict |
| 15 | Which of an opportunity's sessions are the latest? | `lab-opportunities.evidence` names at most ten, the first by id | the ten latest | the ten are ordered by date with `lab export`, and the screen says how many of the total they are |
| 16 | Is a proposal's change already in the pack? | `lab-proposal` has the digest of what it writes and removes (`candidate`) and stays `evaluated` when the change reached the pack by a commit, not by `lab publish` | a document that says of each open proposal whether its pack already holds exactly what it would leave, compared by that digest and its `entries` | Skill proposals still asks for a decision on it: no versioned document gives the pack's contents |
| 17 | What work hides behind a name such as `python3`? | `bottleneck-report` says in `measure`, as prose, how many different commands share the name. The runs of `evidence` have `command` (a digest), `label` and `requester.ci.job`, but they are the ten longest, a small part of the hours, and a real check run with other arguments has as many digests as a generic name | in each bottleneck, `commands` (the count the engine already computes) and `parts`: its time split by what the runs record (the CI workflow and job, else the declared check or label of the parent, else the command's digest), the first five with `name`, `basis`, `hours` and `runs`, and the hours of the rest | the name as FORJEN gives it; the first view does not say what it groups, and FORJEN's sentence is whole under "Every measure" |
| 18 | How long did a check keep a machine busy, without counting twice the runs made at once? | the engine computes it and writes it only inside `measure` | `elapsed_hours` beside `hours` in `bottleneck-report` | the screen says the hours add runs made at the same time |
| 19 | How much time did an organization's runs wait for a turn in all? | `waiting` per check in `bottleneck-report`; `perf-report` is the machine's, every organization | `waited_hours` and `ran_hours` of every run read, at the top of `bottleneck-report` | the biggest wait is told, beside the time the same check ran; no total |
| 20 | Did a listed check also fail, wait or repeat? | the list stops at 30 measures, so a check's `slow` can be there while its `failing` was left out | the measures of a listed check kept together, or how many were left out | the screen says what is listed and nothing about the rest |

Scope the desktop follows, not a gap: `lab analyze`, `lab opportunities`, `lab flow` and `lab bottlenecks`
answer for the organization in `FORJEN_ORG` (sessions, changes and bottlenecks of another organization are
not counted), and the desktop reads them as the organization chosen; with "This machine" chosen, the
screens that need an organization (Harness, Where time goes, Experiments) ask for one. `lab perf` and the run
history are the machine's, whichever organization is chosen, and are labelled so.

Not engine gaps, recorded where they belong:

- The window exposes its controls to macOS accessibility but not its text, tables or cards: PRISM and
  GPUI Kit, `docs/prism-upstream.md` (13).
- Pack names are the organization's: `pack list`, `pack history` and `lab opportunities` answer with the
  names of the organization in `FORJEN_ORG`, so the desktop reads all three as the organization chosen.
- Overview's last 24 hours are a floor (said once beside the title) when the history read (`history_limit` in the desktop's settings file) ends inside
  the day: `runs list --since 24` exists; the desktop pages the history instead (Runs → Load older).

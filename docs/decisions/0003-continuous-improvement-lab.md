# 0003 — An improvement lab that measures, proposes and never adopts

Date: 2026-12-08 · Status: accepted

## Question

An engineering repository (PROXIMA Engineering) grew its own Python tools around the agents of its
repositories: a registry of capabilities and who receives them (`capabilities.py`,
`policy/capabilities.json`, `catalog.txt`), a materializer with ownership, drift and rollback
(`harness-sync.py`), a linter of skills and rules (`harness-lint.py`), a hook that logs each use of a
skill (`log-skill-use.py`) and two readers of that log and of agent usage (`skill-usage.py`,
`agent-usage.py`), and an evaluation bench with its statistics (`bench-lab.py`, `bench-capabilities.py`).
FORJEN already had a materializer, packs, an engine with a history of runs and a redactor. Which of those
tools belong in FORJEN, how, and how far may a loop that improves skills go by itself?

## Decisions

1. **One distribution mechanism.** Engineering's registry and materializer become what FORJEN packs
   already are, extended: skills with the files beside them, rules and commands; per item, who receives
   it (repository names or tags, required and excluded tags, agents), its status (active, under review,
   retired), its owner and the decision behind it; per pack, an owner and session budgets. A tag that
   contradicts an entry is an error, never a silent skip (Engineering's rule). Versions are kept by the
   machine (`pack history`, `pack rollback`); a pack's contents cannot change under the same version.
   `forjen fleet` replaces the drift report across repositories. No second materializer, no second lock.
2. **Observe from what agents already write.** Engineering logs skill uses with a hook. FORJEN reads the
   transcripts Claude Code and Codex keep anyway, which hold more (tokens, models, commands, errors,
   outcomes), and imports Engineering's log as one more source. No hook is added: a new hook would
   change every consumer's harness while another adoption is in progress, and the materializer gives a
   hook no matcher.
3. **Keep shapes, not text.** A session keeps numbers, names of tools and skills, and command shapes.
   Prompts, outputs, paths, values and branch names never reach the store; redaction runs again over
   what is kept. The cost: the lab cannot replay a session, and cannot tell what a command was about.
4. **Say what is measured and what only goes together.** Every finding is `measured` or `association`;
   associations come with "not shown to cause". Remedies are fixed texts, tested never to weaken a
   control: the lab never proposes to run fewer checks to save time.
5. **Proposals are never adopted by the loop.** A proposal lives in the lab, touches only its own skills'
   directories, is judged by suites a person wrote and keeps outside every pack (so a proposal cannot
   change its evaluator), is reviewed by a person who is not its author and is not an agent, and is
   published only into a pack's source, under a new version, never into what is installed. Each step pins
   the digests the next one checks.
6. **Statistics from the bench, in Rust.** Engineering's bench compares a baseline and a candidate with a
   bootstrap interval (4000 resamples, seed 7) and an exact sign test. The lab does the same in
   `forjen-lab::stats`, deterministically, and fails any candidate that gets worse on a case.
7. **External optimizers are optional extensions, one per stage.** SkillOpt-Sleep (the `skillopt_sleep`
   package of microsoft/SkillOpt) is the extension for changing a skill: it gates on held-out cases with
   no regression, works offline with its `handoff` backend, and reads a tasks format the lab can write
   from a reviewed suite. SkillLens is the extension for creating skills from a body of work: it always
   needs a model, so it is never on the default path. SkillOpt's trainer is not used: it needs a training
   loop over a model and duplicates the lab's evaluation. An extension runs as a job of the engine (queue,
   timeout, ledger), on copies, with an empty environment but what it is given; what it proposes is judged
   again.
8. **A crate of its own.** `forjen-lab` holds collection, analysis, opportunities, evaluation and the
   extension formats, as pure functions over strings and contract types: no file system, no process.
   `forjen-cli` reads files, keeps the store and runs extensions. The contract types (`lab-session`,
   `lab-report`, `lab-proposal`, `lab-evaluation`, `lab-review`) are versioned schemas like every other.
9. **Governance is the pack's, and the lab writes it.** (Added in hardening.) A proposal carries the
   entries of `pack.toml` it will write, and its evaluation checks them again: a new skill goes to the
   repositories named, never to all by default; a retired skill keeps its entry as `retired`, so each
   repository loses it on the next update; a merge takes the union of consumers and the intersection of
   requirements; a `critical` skill, or one an active item uses, is not retired; a `vendored` or
   `third-party` skill is not rewritten by the lab. Proposals can work on a pack's source directory
   that is not installed.
10. **Three levels of evidence, and each kind needs its own.** (Added in hardening.) `structural` (the
    candidate is well formed and holds no hidden characters, credentials or broken budgets),
    `no-regression` (no case it held is lost) and `improvement` (cases gained, or replayed answers better
    with an interval above zero and p < 0.05). A retirement needs `structural`; every other kind
    `no-regression`. The evaluation pins the digests of the candidate, the whole pack, the suites and the
    evidence, and the review records the level it approved.
11. **Usage is not usefulness, and performance is observed before it is optimized.** (Added in
    hardening.) A skill never invoked where it was available is shown, never called useless, and is only
    a question for a person. The performance lab groups and compares runs; it changes no pipeline, and an
    experiment with too few runs says *insufficient evidence*.

## Alternatives not taken

- **Port the Python scripts.** They are tied to one repository's layout and duplicate FORJEN's
  materializer and lock. Their responsibilities are kept; their code is not translated.
- **Let a model judge candidates.** It would spend tokens on every evaluation and make verdicts
  irreproducible. Model-written candidates are welcome through an extension; their judgement is FORJEN's.
- **Adopt a candidate when its score improves.** A score from cases the candidate's author could see is
  not independent, and a skill in use changes what every agent does. A person decides.
- **Keep full transcripts for later analysis.** The store would hold secrets and personal data that no
  finding needs.

## Consequences

- Engineering keeps its policies, knowledge, configuration and adapters (hooks that execute code, MCP
  servers, plugins, tools): FORJEN packs distribute data, not executables. See
  [migration/engineering.md](../migration/engineering.md).
- The lab is as good as the transcripts it can read. A change in an agent's format shows up as fewer
  sessions read and is said so; collectors are tested against fixtures of each format.
- The first pilot over real transcripts found eight defects the fixtures had not shown (here-documents
  taken for commands, a person's name kept as a repository, durations given to filters, memory kills read
  from successful output, sums decided by calls left waiting, runs missing from the report). Each became a
  test. The next format change will find others: the pilot is part of the method, not a one-off.

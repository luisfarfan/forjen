# Evolve: improve an organization's skills, on evidence

A skill changes when sessions show why, cases a person wrote show it got no worse, and another person
approves. Options: `forjen lab <command> --help`.

1. **Where you stand** (read-only). The organization: `FORJEN_ORG`, the repository's `[harness] org` or
   the harness root (`harness.toml`; ask if unsure); 126 if they differ. Its lab, suites and
   extensions are under `$FORJEN_HOME/orgs/<org>/`. The pack:
   `forjen pack show NAME`; edit only `packs/<org>/` of the harness root.
   Evidence: `forjen lab analyze --json`; open work: `forjen lab proposals`.
2. **Evidence in.** `forjen lab ingest` (`--skill-log FILE`, `--source rein`).
3. **Knowledge or defect.** Slow, repeated, failing or flaky work is a code, configuration or
   process defect: fix it there (`forjen guide improve`). Knowledge only when a skill's text is missing, wrong
   or sends agents into the defect: quote it.
4. **Opportunities.** `forjen lab opportunities --pack NAME --json`: `create`, `modify`, `consolidate`,
   `retire`, with sessions. Drop generic sequences (`git add`, commit, push) that rules or
   process already cover. Add your reading of the sessions (tool errors, repeated waits, retries): a
   defect a skill causes is a `modify` the list misses. Retire only on a person's call, never a `critical`
   skill. Nothing found: report *insufficient evidence*.
5. **The judge apart.** Suites live outside every pack: `forjen lab suite FILE --pack NAME`. Write a
   missing one before seeing candidate answers; a person reviews it; separate invariants
   (`max_chars`), triggers, behaviour. Never read `split = "test"` cases or edit one after results to favour a candidate; fix a check that
   contradicts its case and keep the old result.
6. **The candidate.** `forjen lab propose N --expect '<entry>'` (fill each `TODO(forjen)`), or
   `SKILL.md` in a scratch directory:
   `forjen lab propose --from DIR --pack NAME --kind KIND --skill NAME --summary TEXT`.
7. **Evaluate, cheapest first.** State a budget of calls first; stop at it: cut-short results are
   PARTIAL, never a pass. (a) `forjen lab evaluate ID`: form, budget, governance, document cases.
   (b) Replay few cases, 1 sample per side, to drop weak ones: a fresh context sees the skill and
   the query only. (c) The promising: held-out cases, 3+ samples per side and a blind pairwise judgement
   outside FORJEN; evaluate takes one answer per case, `DIR/baseline/<skill>/<case>.md` and
   `DIR/candidate/...`: `forjen lab evaluate ID --answers DIR` (0 pass, few cases is weak; 1 fail; 126 unjudged). (d) A problem only long sessions show needs a trial in use. A changed
   pack, suite, candidate or evaluator voids it: redo that only.
8. **Extensions, if they add.** `forjen lab extend NAME --pack NAME --skill NAME`. SkillOpt-Sleep only
   with `--backend handoff` (answer its prompts, `--resume DIR`); keep it if held-out improves.
   SkillLens needs paid API keys: skip where extra billing is forbidden. Absent: go on.
9. **A person decides.** No agent reviews or publishes. Hand over the id, evidence and
   `forjen lab review ID --approve|--reject --reason TEXT` (`--fingerprint` from `proposals ID`),
   then `forjen lab publish ID --to <harness>/packs/<org>`.
10. **Deliver, undo.** The person commits the source; `forjen harness update` delivers;
    `forjen pack rollback NAME`, `forjen update` undo.

Automation may run 1 to 8 (`--json`). Report PASS, PARTIAL or BLOCKED.

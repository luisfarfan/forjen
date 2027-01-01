# Evolve: improve an organization's skills, on evidence

A skill changes when sessions show why, reviewed cases show it got no worse, and a person approves. Options: `forjen lab <command> --help`.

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
   `retire`. Drop generic sequences (`git add`, push) rules already cover. Add your reading of the sessions (tool errors, repeated waits, retries): a
   defect a skill causes is a `modify` the list misses. Retire only on a person's call, never a `critical`
   skill. Nothing: report *insufficient evidence*.
5. **The judge apart.** Suites live outside every pack: `forjen lab suite FILE --pack NAME`. Write a
   missing one before seeing candidate answers; a person reviews it; separate invariants
   (`max_chars`), triggers, behaviour. The candidate's author never reads `split = "test"` cases;
   never edit one to favour a side; fix a check that contradicts its case, keeping the old result.
6. **The candidate.** `forjen lab propose N --expect '<entry>'` (fill each `TODO(forjen)`), or
   `DIR/skills/<name>/SKILL.md`:
   `forjen lab propose --from DIR --pack NAME --kind KIND --skill NAME --summary TEXT`.
7. **Evaluate, cheapest first.** State a call budget; stop at it: cut short is PARTIAL, never a
   pass. (a) `forjen lab evaluate ID`: form, budget, governance, documents (126 until the changed
   skills have answers). (b) Few replay cases, 1 sample a side, to drop weak ones: a fresh context
   sees the skill and query only. (c) The promising: held-out cases, 3+ samples a side and a blind pairwise judgement
   outside FORJEN; evaluate takes one answer per case (the judge's pick),
   `DIR/baseline/<skill>/<case>.md` and `DIR/candidate/...`: `forjen lab evaluate ID --answers DIR`
   (0 pass, few cases is weak; 1 fail; 126 unjudged). (d) A problem only long sessions show needs a
   trial in use. A changed input voids only what depends on it.
8. **Extensions, if they add.** `forjen lab extend NAME --pack NAME --skill NAME`. SkillOpt-Sleep only
   if `lab/extensions.toml` declares it with `--backend handoff` (answer its prompts, `--resume`);
   keep it if held-out improves.
   SkillLens needs paid API keys: skip if billing is forbidden. Absent: go on.
9. **A person decides.** No agent reviews or publishes. Hand over the id, evidence and
   `forjen lab review ID --approve|--reject --reason TEXT` (`--fingerprint` from `proposals ID`),
   then `forjen lab publish ID --to <harness>/packs/<org>`.
10. **Deliver, undo.** The person commits the source; `forjen harness update` delivers;
    `forjen pack rollback NAME`, `forjen update` undo.

An agent may run 1 to 8 (`--json`); FORJEN schedules nothing. Report PASS, PARTIAL or BLOCKED.

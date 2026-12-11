# Evolve: improve an organization's skills, on evidence

A skill changes when sessions show why, cases a person wrote show it got no worse, and another person
approves. You investigate and write; FORJEN measures, judges and records. Options:
`forjen lab <command> --help`.

1. **Where you stand** (read-only). The organization: `FORJEN_ORG`, the repository's `[harness] org` or
   the harness root (where `harness.toml` is); 126 if they disagree. Run every step there or with
   `FORJEN_ORG` set: with none, the lab is the machine's own. Its lab, suites and `lab/extensions.toml`
   are under `$FORJEN_HOME/orgs/<org>/`. The pack: `forjen pack show NAME`, `forjen pack history NAME`;
   edit only its source, the harness's `packs/<org>/`.
   Evidence: `forjen lab analyze --json`; open work: `forjen lab proposals`.
2. **Evidence in.** `forjen lab ingest` (`--skill-log FILE`, `--source rein`).
3. **Knowledge or defect.** Slow, repeated, failing or flaky work is a defect: fix it where it lives
   (`forjen guide improve`). It is knowledge only when a skill's text is missing, wrong, or sends agents
   into the defect: quote that text.
4. **Opportunities.** `forjen lab opportunities --pack NAME --json`: `create`, `modify`, `consolidate`,
   `retire`, each with its sessions, to judge against the skill. A step 3 defect a skill causes is a
   `modify` the list misses; an `association`, a reason to look. Retiring is a person's call on
   observed evidence, never for a `critical` skill. Nothing found: report *insufficient evidence*, stop.
5. **The judge apart.** Cases live outside every pack: `forjen lab suite FILE --pack NAME`; a person
   reviews them (`reviewed_by`). Mark held-out cases `split = "test"`: no extension trains on them,
   and the candidate's author never reads them. If you drafted the suite, a fresh context writes the
   candidate. `lab evaluate` judges every case.
6. **The candidate.** `forjen lab propose N --expect '<entry>'` (fill each `TODO(forjen)`), or
   `skills/<name>/SKILL.md` in a scratch directory and
   `forjen lab propose --from DIR --pack NAME --kind KIND --skill NAME --summary '<sessions>'`.
7. **Replay blind.** A script copies each `replay` query to a file; a fresh context that sees only the
   skill and that file answers it, as it is (`DIR/baseline/<skill>/<case>.md`) and as proposed
   (`DIR/candidate/...`). `forjen lab evaluate ID --answers DIR`: 0 pass (few cases is weak evidence:
   say so); 1 fail (fix the candidate, never the cases); 126 not judged.
8. **Extensions, if they add.** `forjen lab extend NAME --pack NAME --skill NAME`. SkillOpt-Sleep
   declared with `--backend handoff` calls no model: answer its prompts, then `--resume DIR`. SkillLens
   needs a model budget. Not declared or not found: say so, go on natively.
9. **A person decides.** No agent reviews or publishes. Hand over the id, the evidence and:
   `forjen lab review ID --approve|--reject --reason '...'` (`--fingerprint` from `forjen lab proposals ID`
   without a terminal), then `forjen lab publish ID --to <harness>/packs/<org>`: the patch version for a
   change, the minor for a skill created, merged or retired.
10. **Deliver, undo.** A person commits it; `forjen harness update` delivers;
    `forjen pack rollback NAME` and `forjen update` undo.

Automation may run `forjen lab ingest` and read `analyze`, `opportunities` and `proposals` with
`--json`; steps 3 to 7 need an agent it invokes. FORJEN schedules nothing. Report PASS, PARTIAL or
BLOCKED.

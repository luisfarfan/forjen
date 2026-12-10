<!-- forjen:begin — managed by FORJEN; edits here are kept and reported, not overwritten -->
## Engineering discipline (FORJEN)

This repository is verified by `forjen`. The CLI verifies; you investigate; the repository remembers.

- Before you say a change is done, run `forjen verify`. Exit code 0 is the only "done". Exit code 1
  means the change made something worse: fix what the findings name, do not silence them. Exit code
  126 means it could not be judged: say so, it is not a pass.
- Each finding names its remedy; `forjen explain <rule>` has the full text.
- Do not raise limits, add exclusions, add suppressions or edit `forjen.toml` to get a pass. Rules
  change in their own change, decided by a person.
- New project or empty area: `forjen guide start`. Changing existing code: `forjen guide improve`.
  Dependencies, flaky checks, rules: `forjen guide maintain`. By topic: `forjen guide architecture`,
  `design`, `testing`, `security`, `observability`, `regressions`.
- Heavy commands (test suites, builds): `forjen run -- <command>`, so they take turns with other work
  on this machine.
<!-- forjen:end -->

## Product constitution

`PRODUCT_CONSTITUTION.md` is canonical: what FORJEN is, its four pillars and the admission test every
capability passes. Apply it to every plan and review; cite the section a change conflicts with. Agents
never edit it and never widen FORJEN's scope: that is a person's decision, in its own pull request.

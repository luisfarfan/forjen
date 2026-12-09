---
name: forjen-harness
description: Work on this organization's engineering harness: find its repositories, see what each holds, validate and update it. Use when changing harness.toml, fleet.toml or the organization's pack.
---

Run `forjen guide harness` and follow what it prints: the guide ships with the installed FORJEN.

Look with `forjen harness discover`, `forjen harness plan` and `forjen harness status`; judge with
`forjen harness validate`. Only exit code 0 means valid.

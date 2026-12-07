---
name: forjen-maintain
description: Keep a project healthy over time: dependency updates, flaky checks, changing a rule or a limit, exceptions, updating the FORJEN harness. Use when a check is flaky or proves nothing, when a limit no longer fits, or when forjen reports unable or insufficient.
---

Run `forjen guide maintain` and follow what it prints: the guide ships with the installed version of FORJEN,
so it always matches the rules this repository is verified with.

When the work is done, run `forjen verify`. Only exit code 0 means done.

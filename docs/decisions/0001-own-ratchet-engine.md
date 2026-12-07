# 0001 — FORJEN implements its own ratchet engine

Date: 2026-12-07 · Status: accepted

## Question

Two open-source tools already ratchet code metrics against a base commit:
[autoratchet](https://github.com/jagreehal/autoratchet) and
[code-gauge](https://github.com/WillBooster/code-gauge). Should FORJEN reuse one of them, contribute to
one, or implement its own engine?

## Evidence

Both were installed (autoratchet 0.7.0, code-gauge 13.1.3) and run over the conformance corpus on
2026-12-07: the 79 cases that describe a change (the 4 that specify a rejected profile were left out).
Each case's limits were mapped to the closest setting the tool has. A case is *not applicable* when the
tool has no notion of the rule it is about.

| | agree | stricter than the corpus | more lenient | not applicable |
| --- | --- | --- | --- | --- |
| autoratchet | 15 | 0 | 4 | 60 |
| code-gauge | 26 | 6 | 1 | 46 |
| FORJEN | 83 of 83 (all cases) | | | |

Eight extra probes, outside the corpus, isolated the behaviour that matters most:

| A change that… | corpus | autoratchet | code-gauge |
| --- | --- | --- | --- |
| edits an over-limit function without growing it | passes | passes | fails |
| shrinks an over-limit function | passes | passes | fails |
| moves a function verbatim to another file | passes | fails (new) | fails |
| renames a function in place | passes | fails (new) | fails |

What the tools cover:

- **autoratchet** measures cyclomatic and cognitive complexity only. No function or file size, nesting,
  parameters, classes, duplication, boundaries, cycles, suppressions or scope escapes. Its Rust
  cyclomatic counts a `match` once rather than per arm. Module-level code is not measured. Linting
  through a pinned oxlint is mandatory for JavaScript and cannot be switched off. Five weeks old at the
  time of the evaluation.
- **code-gauge** measures more (cognitive, cyclomatic, size as NCSS, nesting, parameters, duplication)
  across 13 languages, but its `--base` selects *what to report*, not *what got worse*: any touched
  function over the limit fails. That is a gate on legacy code, which is the adoption problem the
  ratchet exists to remove. A function's size includes its nested functions.
- Neither follows code through moves, renames or splits, has policy governed by the base, dated
  exceptions, or detection of code leaving the measured scope.
- Both are distributed through npm and need Node 24 or later. FORJEN is one native binary with no
  runtime.

Both ran in about 0.6 s per case. Stability of their JSON output across versions was not measured.

## Decision

**Implement our own engine.** The disagreement is not in details that a patch would fix: lineage and
"only what got worse" are the core of the product, and neither tool is built around them. Depending on
either would also bring a Node runtime into a tool whose constraint is to have none.

**Reuse through the door that already exists.** A project that likes either tool can declare it as a
`[[check]]` or ratchet its JSON through `[[findings]]`; FORJEN does not need to embed it.

**Contribute where it is cheap and useful.** Two findings are reportable upstream as plain bugs,
independently of FORJEN: autoratchet's `match` counting in Rust, and module-level code not being
measured in both tools. To be filed when the FORJEN repository is public and the cases can be linked.

## Limits of this evidence

One evaluator, one day, one corpus written to specify FORJEN's own semantics: the comparison shows that
the tools do not implement *these* semantics, not that they are poor tools. The mapping of limits
(lines of code to NCSS in particular) is approximate. The decision should be revisited if either tool
gains lineage.

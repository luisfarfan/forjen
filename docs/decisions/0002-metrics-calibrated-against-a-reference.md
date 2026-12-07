# 0002 — The metrics are calibrated function by function against a reference

Date: 2026-12-07 · Status: accepted

## Question

The conformance corpus says what a change must and must not produce. It does not say that FORJEN gives
every function the same number another implementation of the same definitions gives. Limits are
calibrated on numbers: if the numbers move, the limits mean something else.

## Method

FORJEN's analyzer reads a tree-sitter tree through a declarative language definition. The reference
is the quality gate FORJEN's semantics come from (see [PROVENANCE.md](../../PROVENANCE.md)): for Python
an analyzer on the standard `ast`, for TypeScript one on the TypeScript compiler. Both were run over
every measured file of five private repositories at their integration branch, and every function and
class was compared by position: code lines, cyclomatic and cognitive complexity, nesting, parameters,
and methods per class. `forjen measure` prints FORJEN's side.

## What the first comparison found, and what changed

| Difference | Change in FORJEN |
| --- | --- |
| `try` and `with` deepened the cognitive level | The cognitive level grows only inside what breaks the flow; block depth (the `nesting` limit) is counted apart |
| The `else` of a `try` cost one | A flat increment does not apply under a block that does not branch |
| The condition of an `if`, the header of a loop, were read one level deep | `cognitive_same_level` in the language definition |
| Python: what a nested `def` does was missing from the outer function | `nested_cognitive_counts_in_parent` |
| Python: the `if` of a comprehension cost nothing | It is a flat increment |
| Python: decorators were outside the definition's size | `wrapper`; in TypeScript, `decorators` |
| Python: `self` did not count as a parameter in a plain function | `skip_only_in_methods` |
| Constants and tables at module level counted as a function body | The module entity holds only the statements with control flow |
| Lines of a multi-line string | Counted whole in Python (`blank_string_lines_are_code`), without blank lines in TypeScript |
| TypeScript: a callback whose result a variable or field holds was part of the enclosing function | `holders`: it is an entity named after the holder |
| TypeScript: `describe` and `it` callbacks were entities | `transparent_calls` |
| TypeScript: a factory's size included what it returns | `[built]`: members and the properties of returned objects are measured on their own |
| TypeScript: a condition in parentheses inside another counted twice; `??=` did not count | `boolean_through`; logical assignments are boolean operators |
| TypeScript: a class's methods included the callbacks of its fields | Only members are methods |
| TypeScript: abstract methods and overloads were not methods | `signatures` |
| The keyword `class` was read as a class node | Roles apply to named nodes only |

Every one of these is data in the language definition or a general rule of the analyzer; none is a
branch on a language name.

## Result (2026-12-07, after the changes)

| Repository | Language | Functions compared | Differing in any number |
| --- | --- | --- | --- |
| A (tooling) | Python | 2,198 | 0 |
| B (backend) | Python | 60,967 | 39 |
| C (web app) | TypeScript | 35,691 | 14 |
| D (web app) | TypeScript | 2,337 | 2 |
| E (web app) | TypeScript | 2,212 | 3 |

Classes (9,677 compared) agree in size and in method count everywhere.

The 39 in B are one cause, kept on purpose: the reference counts the comprehensions and conditionals
written in a function's *decorators* (test parametrization) in its cyclomatic complexity, and not in
its cognitive complexity. FORJEN counts them in neither: a decorator's arguments are not paths through
the function.

Not reproduced, and rare: a labelled `break`/`continue` (one more in the reference); the handful of
TypeScript functions above, not yet explained. FORJEN also reports control flow at module level in
TypeScript and JavaScript files as an entity (`<module>`), which the reference does only for Python.

The fine points are pinned by two tests with the reference's numbers
(`python_fine_points_match_the_reference`, `typescript_fine_points_match_the_reference`).

## What the comparison cost, and found on the way

Reading the parent of a node costs tree-sitter a walk from the root. The first version of "own
lines" asked for it at every node, which made one 11,000-line file take 3.2 s; the parent now travels
with the walk (0.4 s). Found by replaying real commits, not by a test.

## Limits of this evidence

One reference, written by the same author as the definitions: agreement shows the port is faithful, not
that the definitions are the best possible. Rust has no reference; its numbers follow the same general
rules and its limits remain uncalibrated.

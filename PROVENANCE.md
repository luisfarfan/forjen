# Provenance

Where FORJEN's code and knowledge come from.

## Code

All code in this repository was written for FORJEN. No source file was copied or mechanically translated
from another project.

## Behaviour and knowledge

| What | Source | Reuse |
| --- | --- | --- |
| Ratchet semantics: the base commit as baseline, the three states, lineage through moves and splits, scope escapes, policy that a change cannot loosen | Designed for and exercised in a private engineering harness (PROXIMA), by the same author | Reimplemented from behaviour, with the author's permission. No code, configuration, infrastructure detail or business rule of that project is included |
| Metric values (what each construct costs, what a function's own lines are, how callbacks are named) | The Python and TypeScript analyzers of that harness, used as the reference in a function-by-function comparison over five repositories | Behaviour only: see [decision 0002](docs/decisions/0002-metrics-calibrated-against-a-reference.md). No code reused |
| Conformance cases | The test suite of that harness's quality gate | Each case rewritten as a minimal synthetic fixture; `origin` in each case names the reference test |
| Cyclomatic complexity | T. J. McCabe, "A Complexity Measure", IEEE TSE, 1976 | Published method |
| Cognitive complexity | G. A. Campbell, "Cognitive Complexity", SonarSource, 2017 | Method reimplemented; no text or code reused. Values may differ from other implementations in edge cases |
| Node kinds in language definitions | The tree-sitter grammars for Python, TypeScript and Rust (MIT) | Names of grammar nodes, validated against the grammars at load time |
| Refactoring vocabulary in the remedies (guard clause, extract function, parameter object, dependency inversion, characterization test) | Common engineering practice; described among others by M. Fowler, "Refactoring" (1999, 2018), R. C. Martin, "Clean Code" (2008) and M. Feathers, "Working Effectively with Legacy Code" (2004) | Concepts only, in original wording. No text reproduced |
| Agent file formats (AGENTS.md, skills, hooks) | The public documentation of Claude Code and of Codex, read in December 2026 | Formats only |

## Third-party software

See [THIRD_PARTY.md](THIRD_PARTY.md). The licence allow-list is enforced by `cargo deny check`
(`deny.toml`).

## Rule for contributions

Nothing enters a pack without an entry in its `pack.toml` saying what it is, where it comes from and
under which licence.

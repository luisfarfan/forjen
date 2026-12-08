# Conformance corpus

Each file in `ratchet/` is one case: two versions of a small repository and the findings that the
change between them must, and must not, produce. The corpus is the specification of the ratchet; the
engine is correct when every case passes.

```toml
description = "A function that was already over the limit and did not grow is not a finding."
origin = "<where the behaviour was specified>"
profile = '''…'''            # optional forjen.toml; defaults apply otherwise
today = "2026-06-01"         # optional: the date exceptions are judged at

[base]
"src/a.py" = '''…'''

[head]
"src/a.py" = '''…'''

[[expect]]                   # zero entries: the change must pass
rule = "cyclomatic"
path = "src/a.py"
entity = "run"               # optional
state = "grew"               # optional: new | now-exceeds | grew
value = 3                    # optional: the value the finding reports (the count, for a counted rule)
allowed = false              # true: reported but not blocking
```

A case judges coverage when it carries `coverage = '''…'''`, a coverage.py JSON or LCOV report read as
if the repository were at `/repo`. `base_coverage` is the report the base's own run produced, and
`only_coverage = true` judges only `crap` and `diff-coverage`. An `[[expect]]` may also state `coverage`,
`coverage_before` and `before` (the CRAP score the base had).

`{{repeat N}}…{i}…{{end}}` expands a block N times. `invalid_profile = true` specifies that the profile
itself is rejected. A case may carry `pending = "<why>"`: it documents a known divergence and must keep
failing until the engine is fixed, so a pending case can never rot into a silent pass.

The runner (`crates/forjen-static/tests/conformance.rs`) compares the *sets* of blocking and allowed
`(rule, path)` pairs exactly: an unexpected finding fails a case as much as a missing one.

```sh
cargo test -p forjen-static --test conformance -- --nocapture
```

## Origin

Most cases were ported from the test suite of the quality gate of a private engineering harness, with
its author's permission; `origin` names the source case so that a divergence can be traced. The fixtures
were rewritten as minimal synthetic code: no source code, names or data of any private project are
included. New behaviour, and every evasion found in the field, is added here first.

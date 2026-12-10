# The profile (`forjen.toml`)

The profile is the policy of a repository: what is measured, with which limits, which commands verify
it. `forjen init` writes a first version from what it finds. The schema is `forjen schema profile`.

Unknown keys are errors: a typo never silently disables a rule.

```toml
schema = 1

[project]
integration_branch = "main"     # optional: default is the remote's default branch

[harness]
mode = "versioned"              # or "local"
agents = ["claude", "codex"]
packs = ["core"]
hooks = true                    # the agents' SessionStart and Stop hooks

[sources]
include = []                    # empty: everything of a known language
exclude = ["legacy/**"]         # never measured (dependencies and build output are always excluded)
tests = ["**/tests/**"]         # judged with the test limits
generated = ["**/*_pb2.py"]     # generated code: not measured

[limits.python.source]          # overrides the language pack; kinds: source, test
cyclomatic = 12
function_code_lines = 60
crap = 30                       # needs a coverage report; the pack's default for Python and TypeScript

[rules.duplication]
enabled = true
blocking = true                 # false: reported as advisory
min_lines = 8

[rules.unused-import]           # unannotated, unused-import, unused-variable, redefinition, suppression
enabled = false                 # the counted rules can be switched off one by one

[rules.session-load]
max = 24000                     # bytes of instructions every session of an agent carries; no default

[rules.dead-pointer]            # an instruction file may not start pointing to a file that is not there
enabled = true                  # the default

[coverage]                      # where the reports are, when --coverage is not given
report = "coverage.json"        # coverage.py JSON or LCOV, relative to the root, never through a link
base_report = "base-coverage.json"   # what the base's own run produced

[rules.diff-coverage]
min = 0.8                       # the share of changed executable lines that must run
min_lines = 10                  # fewer changed executable lines than this are not judged

[[check]]
id = "test"
kind = "test"                   # build | format | lint | types | test | security | custom
run = "uv run pytest -q"
cwd = ""                        # relative to the root; never outside it
required = true                 # false: reported, never blocks
class = "heavy"                 # heavy commands take turns on the machine
paths = ["src/**", "tests/**"]  # what it depends on; empty: everything
timeout_secs = 1800
deterministic = true            # false: never reused from the cache
env = ["DATABASE_URL"]          # variables whose value is part of what a pass proves

[check.signature]               # proof of work in the output
pattern = '(\d+) passed'
min = 1

[check.canary]                  # a planted failure the command must catch
path = "tests/test_forjen_canary.py"
content = "def test_forjen_canary():\n    assert False\n"
expect = "test_forjen_canary"

[check.quarantine]              # a known-flaky check, in the open
reason = "fails on shared runners, tracked in #123"
owner = "maintainer"
expires = "2026-03-01"

[[findings]]                    # new findings of a linter, ratcheted
tool = "ruff"
run = "ruff check --output-format sarif -o {report} ."
format = "sarif"                # sarif | eslint-json | cargo-json
base = "lines"                  # lines: new if on lines the change wrote. run: also measured on the base
blocking = true

[[protected]]                   # a setting outside the profile that may not be loosened
path = "pyproject.toml"
regex = 'fail_under\s*=\s*(\d+)'
direction = "min"               # min | max | present | absent | step | no-additions | no-removals
why = "coverage floor"

[boundaries.aliases]
"@core/" = "src/core/"

[[boundaries.component]]
name = "domain"
paths = ["src/domain/**"]

[[boundaries.forbidden]]
from = "domain"
to = "infra*"                   # `*` matches any run of characters
why = "the domain does not know about adapters"

[[exception]]                   # one known case, dated
rule = "cyclomatic"
path = "src/legacy/importer.py" # one file, never a pattern
entity = "Importer.run"         # required for rules about a function or class
max = 31                        # the ceiling: beyond it the exception does not apply
reason = "state machine pending its planned redesign"   # at least six words
owner = "maintainer"
added = "2026-05-01"            # the day it was written; dated after today it does not apply yet
expires = "2026-08-01"          # at most 120 days after `added`; past it, it allows nothing

[[policy_change]]               # the audit trail of a loosening
date = "2026-01-15"
owner = "maintainer"
reason = "generated clients moved out of the measured tree"
```

## Mutation testing

Critical logic (money, stock, permissions) deserves tests that fail when the logic is broken, not only
tests that run it. Declare the functions that hold it and the command that tests them; `forjen mutate`
breaks each function in small ways and reports the breaks the tests let through.

```toml
[mutation]
min_score = 0.8                 # each function: killed mutants over mutants, default 0.8

[[mutation.targets]]
path = "src/core/money.py"
functions = ["round_half_up", "Money.__add__"]   # as `forjen measure` names them
test = "python -m pytest -q -p no:cacheprovider tests/unit/core/test_money.py"
invariant = "money"             # required: what these functions protect, shown with every finding
```

- `test` runs through `sh -c` at the root of a disposable copy of the working tree. It has to fail for a
  mutant to count as killed: use the narrowest command that exercises the functions, and one that does
  not pick up another copy of the code (an editable install pointing at the original tree would test the
  unmutated files).
- A function that holds no logic yields no mutant and is reported: declare the function that holds it.
- The test commands are approved with `forjen trust` like the checks, and editing one asks again.
- `mutation` is not a `[[check]]`: `forjen verify` does not run it (it is expensive and checks take no
  base reference). Run `forjen mutate --base <ref>` in CI next to `forjen verify`; see
  [commands.md](commands.md#forjen-mutate---base-rev---json).

## Tools the harness requires

```toml
[tools.aegis]                   # the tool's command name
version = ">=2.2.0, <3"         # optional: comparators >=, >, <=, <, =, ^, ~ (a bare version is ^), all must hold
update = "notify"               # notify (default) | pin | manual: what to say about a newer release
install = "brew install luisfarfan/tools/aegis"   # optional: printed when it is missing or too old

[tools.forjen]
version = ">=0.6"               # FORJEN itself: judged against the running binary
```

- `forjen tools check` finds each tool on `PATH`, runs `<tool> --version` and judges the first version it
  prints against `version`; exit `1` when one is missing, too old or prints no version to judge.
  `--online` also asks `<tool> self check --json` (a tool of the same distribution contract) for its latest
  release; `notify` suggests the tool's own update command, `pin` and `manual` only report it. `--json`
  prints the `tools-report` document. `forjen doctor` reports the same, without the network.
- FORJEN never installs or updates another tool: no name is built in, and nothing runs but `--version` and
  `self check --json`.
- A profile with `[tools]` is refused by FORJEN 0.5.0 and earlier.
- A change cannot stop a function from being critical by editing the profile alongside its code. Removing a
  function from `[[mutation.targets]]`, changing the `test` command of one, or lowering `min_score` while
  functions are declared, is a loosening ([below](#which-profile-applies)). `forjen mutate --base` also judges
  with the higher of the base's and the head's `min_score`, and fails a change that stops declaring a function
  the base declared while the function is still in its file.

## Counted rules

Five rules compare a count per file instead of a value per function: `suppression` (unjustified
suppressions), `unannotated` (functions with a parameter that declares no type), `unused-import`,
`unused-variable` and `redefinition` (a function or class declared twice in one scope). A file's count
may not grow over the file it comes from (through renames, moves and splits); old debt in a file is not
charged, and a swap (one fixed, one added in the same file) nets to zero. When the count grows, the
findings point at the lines the change wrote.

| Rule | Python | TypeScript | Tests |
| --- | --- | --- | --- |
| `unannotated` | yes | no (the compiler's job) | not judged |
| `unused-import` | module-level imports | top-level imports | not judged |
| `unused-variable` | assigned in a function, never read | declared with a value in a function, no other identifier of the name | not judged |
| `redefinition` | yes | no | judged: a test declared twice never runs its first body |

The readings are deliberately lenient where a stricter one would need the type checker. A Python import
counts as used if any string literal of the file mentions its name as a word (string annotations,
`mock.patch("pkg.name")`, docstrings), if `__all__` lists it, or if a parameter has its name (a pytest
fixture); `__init__.py` is never judged; imports under `try`, `if TYPE_CHECKING` or inside functions are
not. A TypeScript name counts as used if any identifier of the file has its text, so a write-only
variable passes. A Python function that uses `global`, `nonlocal`, `locals()` or `vars()` is not judged
for unused variables; a name starting with an underscore never is. An unused variable of a nested
function is reported once.

An `[[exception]]` for a counted rule needs `max`, the highest count it allows in that file; `entity`
may name one item. A language whose definition has no section for a rule has none of these findings
(Rust leaves them to its compiler).

## Coverage

With a coverage report FORJEN judges two more rules (`forjen verify --coverage FILE`, or
`[coverage] report` in the profile; the flags win):

- `crap`: the change-risk score of a function, `cc² × (1 − coverage)³ + cc`, where `cc` is its cyclomatic
  complexity and `coverage` the share of the executable lines of its body that the report says ran. The
  limit is `limits.<lang>.source.crap` of the file's own language, 30 for Python and TypeScript; Rust has
  none and tests are never judged. It is reported for a function the change wrote or edited that is
  **new or more complex** than before (a function that only moved, unchanged, is not new). With
  `--base-coverage` it is also reported for any function whose coverage fell from what the base's run
  measured and crossed the limit: by ten points or more, or by any amount when the function moved or was
  edited. An `[[exception]]` for `crap` needs `entity` and `max`, the highest score it allows.
- `diff-coverage`: of the executable lines the change wrote in source files the report names, the share
  that ran, as **one** finding for the whole change. It needs `min` (default 0.8) and at least
  `min_lines` changed executable lines (default 10). It reports without blocking until the profile
  declares `[rules.diff-coverage]`; a declared rule blocks unless it says `blocking = false`, and takes
  `min` and `min_lines` from the default where it names none.

Only the lines a report lists as executed or missing are used. A file the report does not name is skipped,
not scored as uncovered: leaving a file out of coverage is a setting of the coverage tool, so protect it
with a `[[protected]]` entry. `[coverage]` paths are never read through a link or outside the repository.

## Which profile applies

`forjen verify` applies the profile of the **base** commit. The profile in the change is used only when
the base has none. If both exist and differ, each difference is classified:

| Direction | Examples | Effect |
| --- | --- | --- |
| tightens | a lower limit, a new check, a new protected setting | accepted |
| neutral | a command reworded with its proof intact, harness changes | accepted; the command must be approved and proven again |
| loosens | a higher limit, a new exclusion or exception, a check made optional or removed, `accept_exit_code` added, a function removed from `[[mutation.targets]]`, a changed `test` command of a target, a lower `mutation.min_score`, a `[coverage]` report no longer named | a `policy-loosening` finding, unless the change touches no measured code **and** adds a `[[policy_change]]` entry |

Deleting the profile is a loosening.

`forjen mutate` and `forjen trust` read one profile. Without `--profile` it is the repository's own
`forjen.toml` as it is in the working tree, else the one local mode keeps beside the git data. With
`--profile FILE` it is that file and no other: the option is for a repository that keeps no profile of its
own, and it is refused where the working tree has one
([commands.md](commands.md#forjen-mutate---base-rev---profile-file---profile-sha256-hex---json)).

The three that protect evidence and critical code, in detail:

- **A critical function** stops being one only by a decision. Removing a function from
  `[[mutation.targets]]` is a loosening (`mutation.targets`), so it goes alone, in a change that touches no
  measured code, with a `[[policy_change]]` entry. The exception is a function that moved or was renamed
  in the same change. It is followed, and the difference is neutral and shown in the report as
  `… is now …`, only when all of these are shown: the function is no longer in its file in the code of
  the change, the change declares another function that is in the code of the change with the same
  body the one that left had (as written, whatever its indentation), and that function has the same
  `invariant` and the same `test` command as the one it replaces. A function with another body is
  another function named in its place, not the one that left: renaming a critical function and
  rewriting it are two changes. Anything that cannot be
  read (a file that does not parse, one that cannot be fetched, a language the profile does not know)
  counts as not shown, on either side. A function that is still in its file and is dropped from the
  profile is a loosening even if another is added, and so is a successor that is not in the code or that
  is proven by another command. Declaring a new function tightens.
- **The `test` command of a declared function** is its proof, so changing it is a loosening
  (`mutation.targets`): the new command may be one that no mutant survives. Changing only the
  `invariant` (the name of what the function protects) is neutral and is seen in the report as `… is now
  called …`.
- **`mutation.min_score`** lower than the base's is a loosening, higher is a tightening. It is compared
  only when both profiles declare functions: with none on one side there is nothing the score protects. An
  unwritten score is the default, 0.8.
- **The reports `[coverage]` names** (`report`, `base_report`) are evidence every verification owes: a
  report the profile names that cannot be read makes the verdict *unable to judge* (exit `126`), not a
  pass. Not naming one any more is therefore a loosening (`coverage.report`, `coverage.base_report`),
  naming one that was not named is a tightening, and naming another path is neutral.

## Protected settings

The settings that, loosened, would let debt in without touching the profile: a coverage floor, a list
of enabled lint rules, a size budget, the pipeline step that runs the verification. The base of the
change is the reference, so tightening always passes. A file or a setting the base did not have is not
protected yet.

| `direction` | The expression… | A finding when |
| --- | --- | --- |
| `min` / `max` | captures a number (`_` separators allowed) | any captured value moves the unsafe way, one is removed, or a value added after them is looser than the loosest the base had |
| `present` | matches | it stops matching |
| `absent` | does not match | it starts matching |
| `no-additions` / `no-removals` | captures a block; `items` extracts each item (every group of a match, so a key with its values is one item) | the set of items grows / shrinks |
| `step` | hits a line of a pipeline or hook step | the step is removed or its text changes (a pinned 40-character revision may move), it or its job becomes `continue-on-error`, its job gains or changes `if:` or `needs:`, or `BASH_ENV`/`ENV` appears |

Expressions match line by line (`^` and `$` are the ends of a line). **Comments do not count**: a
setting that was commented out is gone. `#` starts a comment in YAML, TOML, INI, shell and Python files,
`//` and `/* */` everywhere else; quotes are respected.

Besides what the profile lists, a few settings that loosen a tool wherever they are written (a
per-file ignore, `"strict": false`, a complexity rule switched off; the list is `policy.toml` of the
core pack) may not gain matches in any tool configuration file a change touches. To accept one, declare
an `[[exception]]` for `protected-setting` on that file, with the expression as its `entity`.

## Checks: when a pass counts

| The check has… | A zero exit code means |
| --- | --- |
| a `signature` | passed, if the output shows at least `min` units of work |
| a `canary` | passed, once the same command has failed on the planted file in a disposable copy |
| `accept_exit_code = "<reason>"` | passed, by a recorded decision |
| none of them | `insufficient`: the run proved nothing, and a required check makes the verdict `unable` |

## Limits

Defaults per language are in the language pack (`forjen pack show core`). Metrics: `file_code_lines`,
`data_file_code_lines`, `class_code_lines`, `class_methods`, `function_code_lines`, `cyclomatic`,
`cognitive`, `nesting`, `params`. The Rust limits are initial values, not yet calibrated on field data.

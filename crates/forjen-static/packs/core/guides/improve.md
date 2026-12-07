# Improve: change existing code and leave it better

The rule that makes improvement possible in a codebase with debt: **nothing you touch may get worse**,
and nothing you did not touch is your problem today.

1. **Find where it pays.** `forjen check` lists the hotspots: code that is over its limits *and* changes
   often. That is where an hour of cleanup is repaid; a complex file nobody edits can wait.
2. **Pin the behaviour first.** Before restructuring, make sure a test fails when the behaviour changes.
   If none does, write a characterization test: call the code as it is called today and assert what it
   returns today, right or wrong.
3. **Separate the two kinds of change.** One commit moves and renames without changing behaviour; the
   next changes behaviour. `forjen` follows code through moves, renames and splits, so restructuring
   does not create findings by itself, and a regression cannot hide inside a move.
4. **Fix the cause the finding names.** Each finding comes with its remedy (`forjen explain <rule>`).
   Extracting a function, naming a condition or inverting a dependency is a fix. Silencing the tool,
   excluding the file or raising the limit is not, and is reported as such.
5. **When a split is the fix,** the parts together must not exceed what the whole was: debt can shrink
   or stay in one part, never spread.
6. **When the limit is wrong for one case,** say so in the open: a dated `[[exception]]` with an owner,
   a reason and a ceiling. It expires; the code is looked at again.

Run `forjen verify` before you say the change is done. It compares your change with where your branch
started, so it reports only what you introduced.

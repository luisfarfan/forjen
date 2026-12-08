# Regressions: making sure a fix stays fixed and debt does not grow back

A regression is a thing that used to be true and stopped being true without anyone deciding so. The
defence is to make each truth something a machine checks on every change.

1. **Compare with where the change started.** `forjen verify` judges a change against its base: what
   was already over a limit is not your finding, and nothing you touch may get worse. That makes the
   gate usable on a project with debt from the first day.
2. **Old debt is frozen, not forgiven.** A function over its limit may shrink or stay; it may not
   grow. Moving, renaming or splitting it does not reset its history: the parts together may not
   exceed the whole.
3. **Every escape is counted.** Suppressions, exclusions, generated-code markers, switched-off
   analyzers, weakened compiler or linter settings, code moved to a path nobody measures: each is a
   finding when a change adds one. The count per file may only go down.
4. **A bug that was fixed has a test with its name.** Without it, the same bug is a regression
   waiting for the next refactor.
5. **The checks are checked.** A check that stops checking is the worst regression, because
   everything after it is believed. Each command must catch a planted failure before its pass counts,
   and again whenever the command, its tool or the lockfile changes.
6. **Rules change on purpose, alone.** A limit is loosened only in a change that touches no measured
   code and records who decided and why. A change cannot loosen the rules it is judged by.
7. **Exceptions expire.** An exception has an owner, a reason, a ceiling and a date. When the date
   passes the finding is back, and someone looks at the code again.
8. **Flaky is a state, not noise.** A check that fails without a code change is quarantined in the
   open with an expiry. Retrying until green hides a regression of the suite itself.
9. **Certify the exact content.** A pass belongs to a tree, not to a branch name: the same content
   needs no second run, and any other content has no pass. `forjen certified` answers for a commit.
10. **Read history when something slipped.** `forjen runs list --repo . --class code` and
    `forjen runs explain` say what ran on which code and how it ended; a regression has a first run
    where it shows.

When you find a regression, add the check that would have caught it before fixing it. The fix is the
second commit.

# Testing: evidence that a change is right

A test is worth what it would catch. A suite that passes whatever the code does is worse than none,
because it is believed.

1. **Test behaviour at the boundary a caller sees.** Call the code the way it is called and assert
   what it returns or does. A test that mirrors the implementation breaks on every refactor and
   catches nothing.
2. **Each test has one reason to fail,** and its name says which. Arrange, act, assert, with the
   values that matter visible in the test. Build fixtures small enough to read.
3. **Choose the level by what the guarantee depends on.** Logic: a unit test, no services, fast. A
   query, a transaction, a migration, a lock: the real database, because a mock of it proves only that
   the mock was called. A contract between services: a test on each side against the same document.
   End to end: few, for the paths that pay the bills.
4. **Cover the change.** New and changed lines should be exercised (`diff-coverage`), and code that is
   both complex and uncovered is the riskiest place to edit (`crap`). Coverage shows what was run, not
   what was checked: it is necessary, never sufficient.
5. **Prove the tests bite where it matters.** For the functions that protect money, stock,
   permissions or isolation, declare them under `[mutation]`: `forjen mutate` breaks each in small
   ways and reports every break the tests let through. A surviving mutant is a missing assertion.
6. **Before changing code without tests, pin it.** Write a characterization test that asserts what
   the code does today, right or wrong. Then change it.
7. **A bug fix starts with the test that fails because of the bug.** It is the proof of the fix and
   the guard against its return.
8. **Deterministic or quarantined.** No test depends on the clock, the network, the order of the
   others or a shared database row. A test that fails without a code change is quarantined in the
   open (`[check.quarantine]`, with an owner and an expiry) and fixed, never retried until green.
9. **The suite must be able to fail.** `forjen verify` plants a failure and requires the command to
   catch it before a pass counts. A check reported as `insufficient` exited 0 without showing that it
   checks anything: fix the command.
10. **Run what the change touches while you work, everything before you say done.** Heavy suites go
    through `forjen run` or `forjen verify`: they take turns with other work on the machine, and a
    pass for the same content is not repeated.

Never weaken a test to make a change pass. If the expectation is wrong, change it in the open and say
why in the change.

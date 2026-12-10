# Maintain: keep a project healthy over time

Maintenance is keeping true what was true: the checks still check, the rules still fit, the debt is
known and not growing.

1. **Trust the verification, then verify the trust.** A command that exits 0 without testing anything
   is worse than no command. `forjen verify` re-proves each command (a planted failure must be caught)
   whenever the command, its tool or the lockfile changes. `insufficient` in a report means a pass that
   proved nothing: fix the command, not the report.
2. **Read `unable` as "not verified".** Exit code 126 means FORJEN could not judge (a tool is missing,
   the base commit is unknown, the commands were not approved). It is never a pass.
3. **Dependencies.** Update them in their own change. A lockfile change invalidates every cached pass,
   so the whole suite runs again: that is the point.
4. **Flaky checks.** A check that fails without a code change is quarantined in the open
   (`[check.quarantine]` with an owner, a reason and an expiry), never deleted or retried silently.
   While quarantined it does not block; when the date passes it blocks again.
5. **Rules.** A limit is changed in a change that touches no measured code and records who decided and
   why (`[[policy_change]]`). Tightening needs no ceremony. Review the exceptions when they expire.
6. **The harness.** `forjen update` brings the files FORJEN manages up to date and keeps the ones you
   edited; `forjen rollback` undoes the last change it made; `forjen doctor` says what is missing on
   this machine. In an organization's harness root, `forjen harness update` does the same for every
   repository of the fleet.
7. **The binary, apart from the harness.** `forjen self check` says whether a newer FORJEN is out and how
   this one is installed; `forjen self update` installs it (Homebrew and cargo: it prints their command;
   standalone: download, checksum, try, link) and `forjen self rollback` goes back. They never touch a
   repository: run `forjen update` afterwards to bring its files to the new version. An update is refused
   while the engine has runs open.
8. **The tools the harness requires.** `[tools.<name>]` in `forjen.toml` declares them (`version`,
   `update`, `install`); `forjen tools check` (`--online` to ask each for its latest release) and
   `forjen doctor` report what is missing or too old. FORJEN installs nothing: run the command they print.
9. **Shared machines.** Run heavy commands through `forjen run -- <command>` (or let `forjen verify`
   do it): they take turns across every repository and worktree on the machine instead of starving
   each other.

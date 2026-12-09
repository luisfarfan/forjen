# Contract extensions the desktop would use

The desktop consumes only FORJEN's public, versioned documents. Where a screen needs something they do
not carry, it shows a pending card naming the gap instead of working around it (no direct reads of the
ledger, no parsing of human output, no logic copied from the core). These are the extensions, for
FORJEN to decide on after 0.4.0; none is needed for the desktop to work.

| # | Extension | Today | Why |
|---|---|---|---|
| 1 | `runs list --before ID` (a cursor) | "Load older" asks again with twice the limit | paginate large histories without reading them again |
| 2 | `remotes --json` (names, hosts) | remotes are typed by hand in Settings | list what `--remote` already knows |
| 3 | a `retry` engine operation | retry is not offered; a machine failure is said | run a finished run again with its provenance |
| 4 | `doctor --json` | the text of `doctor` is shown as is | show each check with its state |
| 5 | a list of past `lab experiment` results | the lab screen explains `forjen lab experiment FILE --json` | before/after comparisons over time |
| 6 | the fingerprint a `lab review` must quote | review is handed to the terminal | show what the reviewer approves |
| 7 | tokens per run in the run document | tokens come only from the lab's report | cost per run and per agent session |
| 8 | coverage in the `verify` document | the coverage trend card is pending | coverage over time |
| 9 | `runs logs --follow --after OFFSET` (or offsets in log records) | the follow starts after the tail | no line lost between the two |

Already in 0.4.0 and not yet read by the desktop: `lab-opportunities` (`lab opportunities --json`),
the new fields of `perf-report` (`correlated`, `temp_dirs`, `resources_pending`, `cleaned`,
`cleanup_pending`, `reused_seconds_saved`), `engine-reservations` and `external-run`. Unknown fields
are ignored by design, so these do not break anything; reading them is follow-up work once 0.4.0 is
stable.

`lab proposals --json` changed in 0.4.0 from a bare list to `{"schema":1,"proposals":[...]}`: the
desktop reads both (tested against the 0.4.0 binary).

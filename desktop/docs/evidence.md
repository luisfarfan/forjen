# Evidence

Measured on a MacBook Pro M5 (macOS 27), release build, against the real FORJEN 0.3.0 installation of
this machine (about 12.6k runs locally) and its two remotes (`legion`, a Linux workstation, and `ci-vm`),
then against a FORJEN 0.4.0 build of `feat/phase5-improvement-lab` for the lab screens.

## Performance

| What | Measured |
|---|---|
| binary (release, stripped, thin LTO) | 20.6 MB; `.dmg` 9.1 MB |
| first frame, warm | 88–110 ms |
| first frame, cold (first launch after build) | 286 ms |
| memory, Overview, 2 000 runs loaded | 128–137 MB RSS |
| memory, Executions, full 12.6k-run history | 191–229 MB RSS |
| CPU at rest, Overview live (3 machines), 60 s | 1.22 s, which includes the first load; 0.06 s with the full history already loaded |
| CPU at rest, Executions live, 60 s | 0.34 s |
| `forjen runs list --limit 20000` (what a full reload costs FORJEN) | 0.22 s, 13.6 MB |

Startup is read from the app itself (`FORJEN_DESKTOP_REPORT_STARTUP=1` prints the time to the first
frame; the status bar shows it too). Memory and CPU are `ps` of the running process.

## Seen working with real data

- Overview: day stats, pass rate, a real critical "memory pressure" alert from `legion`; alerts open
  the run or machine they are about.
- Executions: the full history, live (new runs appear as they are queued), filters and search, a run's
  detail with FORJEN's explanation ("waited 36.7 s for room"), its log.
- Machines: local, `legion` and `ci-vm` with load, memory, disk, workers, capacity per profile.
- Projects and Code Quality on real repositories (check, static verdict, debt, adoption plan).
- With 0.4.0: the version in the sidebar, the lab screens enabled, Performance Lab with real groups.
- The lab's documents parse as 0.4.0 writes them (contract test, scratch `FORJEN_HOME`).

## Tests

- core: 51 unit tests; 5 contract tests that run the real `forjen` in an isolated queue (plus one
  against 0.4.0 when `FORJEN_DESKTOP_LAB_BIN` is set).
- UI: 5 headless tests driving the whole window against recorded answers: every screen renders, a
  run opens with its detail and explanation, cancelling a confirmation sends and records nothing and
  confirming records before sending, a silent FORJEN is shown as such.
- `cargo clippy -D warnings`, `cargo fmt --check`, and the repository's `forjen verify` (exit 0).

## Limitations

- Not signed or notarised; Windows is not packaged (GPUI's Windows support is not evaluated here).
- Linux was built in CI only, not run on a Linux desktop.
- Scrolling was verified by hand in the foreground; the background automation used for screenshots
  cannot send scroll events to a GPUI window.
- The ⌘K search ranks fuzzily and caps each group; a search may show fewer runs than match (the
  Executions filter is exact).
- Icon-only buttons (refresh, theme) have no accessible label yet.
- History beyond the loaded limit is fetched by asking again with a larger limit (no cursor yet).
- The 0.4.0 documents listed in contract-extensions.md as "not yet read" are not shown.
- Validated against 0.3.0 and a pre-release 0.4.0; final compatibility waits for the stable 0.4.0.

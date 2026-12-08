# Validation

What is proven about the execution engine and the gate, and by what. Every row is something a
machine runs: a test of the workspace (`cargo test --workspace --locked`), or a script under
[`scripts/evidence/`](../scripts/evidence) that the pipeline runs with real services. Nothing here
depends on a model, on timing luck or on a host being busy: where a scenario needs a machine in a
given state, the test gives the engine a machine that reports that state, and the scenarios that need
a real kernel run inside a container with its own limits.

## Where each kind of proof runs

| Kind | What it is | macOS (arm64) | Linux |
| --- | --- | --- | --- |
| Unit | Pure decisions: admission, classification, parsing of what the system reports | every commit, on the developer's machine | every commit, GitHub-hosted `ubuntu-24.04` (x86_64) |
| Process | The built binary with real processes: clients, supervisors, commands that hang, fork, die | same | same |
| Kernel | A real memory limit and a real kernel kill | not available on this system | every commit, in a container with `--memory=256m` |
| Services | A real PostgreSQL server in a container, real databases | on demand (`scripts/evidence/adapters.sh`) | every commit |

A binary that compiles for a platform is not counted as proof of anything there. The release pipeline
runs the whole test suite on each platform it publishes for (macOS arm64, Linux x86_64, Linux arm64,
each on a native runner) before it builds that platform's binary, and a platform whose tests fail gets
no binary. Linux on arm64 is so tested at every release and not at every commit; the kernel and
services scenarios run on Linux x86_64 only. Windows is not supported.

## The scenarios

| # | Scenario | Proven by | Kind |
| --- | --- | --- | --- |
| 1 | Several repositories compete for one machine | `supervise::processes_of_several_repositories_share_one_queue_and_never_exceed_its_slots` (separate processes, one ledger) · `queue::the_last_room_goes_to_one_run_and_the_next_waits_for_it` | process |
| 2 | Test suites at the same time | `supervise::runs_take_turns_in_the_order_they_asked` · `an_exclusive_group_never_overlaps_even_with_room_to_spare` · `an_identical_run_waits_for_the_first_and_does_not_repeat_what_it_proved` | process |
| 3 | A frontend build and a throwaway PostgreSQL | `scripts/evidence/adapters.sh`: a server in a container, a suite that creates a database, a build under the same admission. With room for two the build runs beside the session and its record names it (macOS, 18 cores); the pipeline's machine has two cores, so there the build waits for the session and its record says so | services |
| 4 | Memory pressure | `admit::*` (19 cases: pressure, swap, floor, shared memory, cooldown) · `supervise::low_memory_makes_a_run_wait_and_time_alone_never_starts_it` · `what_cannot_be_decided_or_can_never_fit_is_refused_at_once` · `linux-memory-limit.sh` (a heavy run refused under a 256 MiB limit) | unit, process, kernel |
| 5 | Abrupt termination | `engine::a_client_that_is_killed_takes_its_run_with_it` · `a_supervisor_that_is_killed_leaves_a_run_that_is_closed_as_abandoned_and_cleaned` · `supervise::a_supervisor_process_that_dies_frees_its_place_for_the_next_run_and_its_processes_are_stopped` · `what_a_command_leaves_running_is_stopped_when_it_ends` | process |
| 6 | An out-of-memory kill, controlled and isolated | `linux-memory-limit.sh`: the kernel kills a process of a run inside the container; the run ends `interrupted`, classed from what the kernel counted, and nothing is admitted until the cooldown passes · `classify::*` (137 alone is never "out of memory") | kernel, unit |
| 7 | The supervisor or the machine restarts | `reconcile::a_restart_of_the_machine_abandons_everything_that_was_open_and_releases_what_it_registered` · `a_run_that_never_started_is_closed_and_stops_holding_the_queue` · `a_reused_process_number_is_never_signalled` · `store::a_run_round_trips_and_keeps_one_identity_from_queue_to_history` | unit, process |
| 8 | Orphaned resources | `engine::what_a_run_registers_is_released_when_it_ends_only_if_it_is_provably_its_own` · `resources::what_does_not_prove_its_owner_is_never_removed` · `what_nobody_registered_is_named_with_its_size_and_left_alone` · `reconcile::unrecorded_processes_of_the_group_are_reported_and_left_alone` · `adapters.sh` (a database and a container nobody registered survive, named) | process, services |
| 9 | A full disk and the limits of storage | `supervise::a_full_disk_for_logs_is_said_and_does_not_stop_the_run` · `logs::a_log_that_cannot_be_written_is_reported_as_lost_not_as_empty` · `a_run_that_outgrows_its_cap_keeps_its_beginning_and_its_end` · `ledger::retention_removes_old_logs_first_then_old_history_and_never_an_open_run` · `admit` (the disk floor makes a run wait) | unit, process |
| 10 | Cancellations and retries | `supervise::an_interrupt_cancels_a_running_run_and_a_waiting_one` · `an_operator_cancels_holds_and_reorders` · `a_time_limit_ends_the_whole_tree_and_is_named_as_such` · `engine::only_failures_of_the_machine_are_tried_again` | process |
| 11 | The control panel is lost for a while | `engine::a_panel_that_is_not_there_changes_nothing_and_looking_creates_nothing` · `control::an_operation_is_applied_once_and_answers_the_same_when_asked_again` · `the_snapshot_reads_everything_and_writes_nothing` | process, unit |
| 12 | A working tree is deleted | `engine::the_history_and_the_output_of_a_run_outlive_the_working_tree_it_ran_in` | process |
| 13 | The history persists | `store::*` (identity, concurrent first open, a newer ledger refused) · `engine::history_moves_between_machines_and_takes_reports_of_runs_made_elsewhere` · `ledger::history_moves_between_machines_once_and_claims_nothing_there` | unit, process |
| 14 | Evidence is reused | `cli::*` (a pass for the same content is not run again; any change to the command, its tool or the lockfile runs it) · `supervise::an_identical_run_waits_for_the_first_and_does_not_repeat_what_it_proved` · `ledger::a_reused_proof_is_on_the_record` | process |
| 15 | Migration and rollback | `cli::*` (init, update, rollback and uninstall restore exactly what was there; `update --worktrees`) · `store::a_ledger_from_a_newer_version_is_refused` · `trust::*` (approvals written by the previous version are still read) · `runs export` and `import` between homes | process, unit |
| 16 | macOS and Linux for real | the table above | all |
| 17 | Parity with the reference gate | 237 cases in [`conformance/ratchet/`](../conformance/README.md), each traceable to the behaviour it was specified from · the replay of a consumer's real history, kept by that consumer | process |
| 18 | Bypasses | `adversarial::*` (hostile git configuration, links, traversal, forged locks, hostile sources, instruction files) · `cli::commands_run_only_once_approved` (an agent cannot approve; `--yes` without a terminal is refused) · `engine::secrets_printed_by_a_command_reach_neither_the_log_nor_the_ledger` · `conformance` (suppressions, exclusions, scope escapes, loosened policy) | process |

## What is not proven

- Saturation of a real host. No test drives a shared machine into pressure: the scenarios that need
  pressure use a machine the test controls or a container with its own limit.
- A kernel kill on macOS. The system does not count them; a kill there is classed `killed-unknown`
  unless the engine itself sent it.
- Long use. Retention, rotation and reconciliation are tested on their rules, not on months of history.
- A second engine built by someone else honouring the reservations document. The contract is tested
  from FORJEN's side only.

The limits of what the engine measures on each platform are in
[engine.md](engine.md#platforms) and [limitations.md](limitations.md).

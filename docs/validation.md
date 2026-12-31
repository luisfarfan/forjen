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
| Shared queue | Two real users of one machine, with and without a declared queue | not run: the script needs `useradd` and `runuser` | `scripts/evidence/shared-queue.sh` in a container; it has a step in `ci.yml`, and the run that passed at HEAD was by hand (see scenario 19) |

"Every commit" and "the pipeline" mean the job `forjen verifies forjen` of `.github/workflows/ci.yml`,
which runs on pushes to `main` and on pull requests; the scripts of `scripts/evidence/` are steps of that
job, and a step that fails fails the job. A binary that compiles for a platform is not counted as proof of
anything there. The release pipeline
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
| 9 | A full disk and the limits of storage | `supervise::a_full_disk_for_logs_is_said_and_does_not_stop_the_run` · `logs::a_log_that_cannot_be_written_is_reported_as_lost_not_as_empty` · `a_run_that_outgrows_its_cap_keeps_its_beginning_and_its_end` · `retention::a_log_the_ledger_lost_sight_of_is_settled_and_no_other_is_touched` · `a_ledger_started_again_removes_no_log_that_may_still_matter` · `an_older_ledger_put_back_removes_no_log_of_a_run_it_does_not_know` · `retention_removes_old_logs_first_then_old_history_and_never_an_open_run` · `admit` (the disk floor makes a run wait) | unit, process |
| 10 | Cancellations and retries | `supervise::an_interrupt_cancels_a_running_run_and_a_waiting_one` · `an_operator_cancels_holds_and_reorders` · `a_time_limit_ends_the_whole_tree_and_is_named_as_such` · `engine::only_failures_of_the_machine_are_tried_again` | process |
| 11 | The control panel is lost for a while | `engine::a_panel_that_is_not_there_changes_nothing_and_looking_creates_nothing` · `control::an_operation_is_applied_once_and_answers_the_same_when_asked_again` · `the_snapshot_reads_everything_and_writes_nothing` | process, unit |
| 12 | A working tree is deleted | `engine::the_history_and_the_output_of_a_run_outlive_the_working_tree_it_ran_in` | process |
| 13 | The history persists | `store::*` (identity, concurrent first open, a newer ledger refused) · `engine::history_moves_between_machines_and_takes_reports_of_runs_made_elsewhere` · `ledger::history_moves_between_machines_once_and_claims_nothing_there` | unit, process |
| 14 | Evidence is reused | `cli::*` (a pass for the same content is not run again; any change to the command, its tool or the lockfile runs it) · `supervise::an_identical_run_waits_for_the_first_and_does_not_repeat_what_it_proved` · `ledger::a_reused_proof_is_on_the_record` | process |
| 15 | Migration and rollback | `cli::*` (init, update, rollback and uninstall restore exactly what was there; `update --worktrees`) · `store::a_ledger_from_a_newer_version_is_refused` · `trust::*` (approvals written by the previous version are still read) · `runs export` and `import` between homes | process, unit |
| 16 | macOS and Linux for real | the table above | all |
| 17 | Parity with the reference gate | 237 cases in [`conformance/ratchet/`](../conformance/README.md), each traceable to the behaviour it was specified from · the replay of a consumer's real history, kept by that consumer | process |
| 18 | Bypasses | `adversarial::*` (hostile git configuration, links, traversal, forged locks, hostile sources, instruction files) · `cli::commands_run_only_once_approved` (an agent cannot approve; `--yes` without a terminal is refused) · `engine::secrets_printed_by_a_command_reach_neither_the_log_nor_the_ledger` · `conformance` (suppressions, exclusions, scope escapes, loosened policy) | process |
| 19 | Two users, one machine, one queue | `authority::*` (the queue of a user wherever the environment points, the machine's declared queue, a declaration that is not root's, is a link or is in a directory others can write, a queue apart allowed or not, a queue directory laid out any other way than its administrator's, reached through a link, no shared queue where another user's file can be linked, one name for one directory) · `config::the_settings_of_a_shared_queue_are_the_administrators_alone` · `settings_are_read_only_from_a_file_nobody_else_can_have_written` · `store::nothing_is_written_through_a_link_left_in_the_queue` · `what_another_user_planted_in_the_ledger_does_not_run` · `logs::a_log_is_read_from_the_runs_own_directory_and_never_through_a_link` · `resources::a_temporary_directory_is_made_only_where_its_path_stays_the_runs_own` · `reconcile::a_ledger_somebody_else_may_write_is_not_taken_at_its_word` · `sys::a_tree_is_removed_however_deep_and_what_cannot_go_does_not_keep_the_rest` · `procs::*` (a supervisor recognised only by its exact command line, `hidepid` recognised) · `engine::the_environment_does_not_move_the_queue` · `a_supervisor_serves_the_queue_of_its_machine_and_no_other` · `admit::nothing_starts_beside_a_run_of_a_queue_this_one_cannot_count` · `store::a_queue_is_private_to_its_user_unless_the_machine_shares_it` · `a_queue_belongs_to_one_machine` · `shared-queue.sh` (see below) | unit, process, container |
| 20 | Memory, disk and tmpfs counted apart | `admit::memory_disk_and_tmpfs_are_each_counted_against_their_own_measurement` · `resources::a_size_says_what_it_is_a_size_of` · `store::a_ledger_of_the_version_before_is_brought_forward_without_losing_a_row` · `adapters.sh` (the database nobody registered is named with its size and its dimension) | unit, services |
| 21 | Pressure while runs go | `supervise::critical_pressure_while_a_run_is_going_is_on_its_record_and_stops_nothing_unless_asked` · `asked_to_shed_the_last_run_to_start_gives_way_and_the_others_go_on` (the test gives the engine a machine that reports the pressure) · `host::pressure_is_the_worse_of_the_machine_and_the_memory_limit_this_process_lives_under` (files of a made-up `/proc` and cgroup) · `supervise::a_run_holds_too_much_only_well_past_what_it_reserved` · `classify::*` | unit, process |
| 22 | A queue nobody asks | `maintain::*` · `engine::maintenance_runs_on_its_own_and_doctor_says_when_a_schedule_stops_arriving` · `schedule::the_units_call_maintenance_with_the_binary_and_the_period_given` and `nothing_that_could_rewrite_the_unit_is_written_into_it` (the text of the launchd and systemd units, and what is refused before it is written: no test installs one) | unit, process |
| 23 | The history, logs and queue of another machine | `remote::*` (what is typed here is read by a real shell as it was typed) · `engine::the_history_logs_and_queue_of_another_machine_are_read_and_operated_from_here` (the other machine is a second queue reached through a shell command; `sync` brings its runs once, its log is read there, a cancellation is applied there, a command that does not travel is refused) · `ledger::*` (a run that claims another origin is refused, a finished time ahead of now is clamped) | unit, process |
| 24 | A process learns which run it is part of | `engine::a_process_learns_which_run_it_is_part_of_from_its_ancestry` (from a grandchild, with the environment emptied of the run's name) | process |
| 25 | A change cannot drop its critical functions or the evidence it owes | `policy_delta::*` (a critical function removed, moved or renamed with the successor shown to have the body that left and to be proven by the same command, or not shown; `mutate::the_body_of_a_function_is_the_same_under_another_name_or_in_another_place`; a changed `test` command; a lower `min_score`; a report no longer named) · `cli::a_change_cannot_drop_the_evidence_it_owes_nor_the_functions_it_must_prove` · `mutate::a_change_is_not_judged_by_a_score_it_lowered_nor_spared_a_function_it_stopped_declaring` | unit, process |

### `scripts/evidence/shared-queue.sh`

The script runs as root in an `ubuntu:24.04` container, creates a group and two users (`ana` and `beto`),
and checks in order:

1. With no declaration, each user has a queue of their own, found through the user database and not
   through `HOME`, and neither starts work beside the other's (the second is held while the first runs).
   A user's `config.toml` that belongs to somebody else stops that user's run.
2. With `/etc/forjen/engine.toml` declaring `/var/lib/forjen` (laid out by root: the directory `0755`,
   `ledger/` `2770`, `logs/` and `tmp/` `3770`), both users share one ledger and one slot, and `doctor`
   names the machine's queue.
3. One user cancels the other's run through the ledger and reads its log.
4. The modes in the queue: the ledger in `ledger/` and group-writable; nothing made in the queue's own
   directory; a run's log directory and files not writable by others and readable by the group, and
   directly in `logs/`; `logs/` and `tmp/` sticky and root's.
5. Only the administrator changes what the queue's directory holds: a user cannot move `tmp/`, `logs/`
   or `ledger/`, nor leave a link or a `config.toml` there. The temporary directory of one user's run,
   while the run uses it, cannot be listed, read, moved or emptied by the other, and is gone when the
   run ends.
6. A `config.toml` left in the shared queue is not read (a remote and an adapter it declares never run,
   the slots are the administrator's) and `doctor` says so; settings that the group can write in
   `/etc/forjen` stop the run.
7. Links planted in the queue (where a waiting run's log will be, in every log area of earlier versions,
   as the ledger's journal file, and in the place of an area when maintenance removes a log) lead nowhere: nothing outside the queue is written or
   removed, and the record of a log that could not be removed stays until it can be. A hard link to
   the other user's file is refused by the system, and a ledger file that has a second name is not
   opened.
8. After one user's supervisor is killed with a process left behind, the other user's reconciliation
   reports the process and does not signal it, and the first user's own reconciliation stops it and
   closes the run as `abandoned`.
9. One user cannot remove or move the log of the other's run, whichever of them was in the queue first:
   all 256 areas an earlier version could have used are made by that user beforehand, so nothing depends
   on the names the runs get. A log left in such an area is still read, and its user's maintenance removes
   it; the other user's log stays. A log with no record is removed by its user's maintenance only,
   and only once it is older than the history.
10. `FORJEN_HOME`, `XDG_STATE_HOME` and a request for a queue apart do not leave the queue, until the
    machine file says `isolation = "allow"`.
11. A queue laid out any other way is refused, with the commands that lay it out in the message: a
    directory its users can write in, a `ledger/` anyone writes or that is sticky, a `tmp/` that is not
    sticky, a part that is another user's, a part that is a link.
12. A machine file that is not root's stops everything, and the queue comes back when it is.

It was run on a Linux kernel, in a container, with those two users, and passed at the commit that
carries this text. The workflow `ci.yml` has a step for it; no pipeline run of it is recorded here, so
the claim is the run by hand.

## What is not proven

- Saturation of a real host. No test drives a shared machine into pressure: the scenarios that need
  pressure use a machine the test controls or a container with its own limit.
- A kernel kill on macOS. The system does not count them; a kill there is classed `killed-unknown`
  unless the engine itself sent it.
- Long use. Retention, rotation and reconciliation are tested on their rules, not on months of history.
- Pressure on a real host. The tests that follow pressure while a run goes give the engine a machine that
  reports it, and the cgroup reading is tested on files of a made-up tree; no test drives a real kernel into
  pressure while a run is going, and `shed` has not stopped a run on a real machine under test.
- Two machines. Reaching another machine is tested through a shell command on the same machine; no test
  goes through `ssh` or a virtual machine's shell, and a queue reached from two machines is tested at the
  level of the ledger's rule, not on a shared file system.
- Installing the scheduler. The text of the launchd and systemd units is tested; `forjen engine schedule
  install` has not been exercised by a test on a real launchd or systemd.
- The shared-queue script in the pipeline. It passed by hand on a Linux kernel in a container; this text
  records no pipeline run of it. It also does not cover `fs.protected_regular` on a host kernel with
  other settings than the container's, an administrator who makes the directory with other modes (the
  refusals are tested), `hidepid` on a real `/proc`, or more than two users.
- Two users on macOS. The shared-queue scenario runs on Linux. The macOS reading of the process table
  that finds the supervisors of other queues (`ps`) is covered by the unit tests of how a command line is
  read, not by two users.
- The PostgreSQL adapter with `FORJEN_PG_STORAGE=tmpfs`, against a server whose data directory is a real
  tmpfs: `adapters.sh` runs it with the default storage (`disk`) only.
- A second engine built by someone else honouring the reservations document. The contract is tested
  from FORJEN's side only.

The limits of what the engine measures on each platform are in
[engine.md](engine.md#platforms) and [limitations.md](limitations.md).

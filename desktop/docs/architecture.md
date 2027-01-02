# Architecture

```
forjen-desktop (PRISM UI, GPUI Kit)   forjen-desktop-core (no GUI)            forjen (the CLI)
  shell, views, palette, confirm  ->    gateway: Request -> argv -> Answer  ->  versioned JSON on stdout
  hub + state/* (what was read)         model/* (serde of the contracts)        exit codes
                                        projections: overview, projects,
                                        ops (plans, risk, guard), audit,
                                        cadence, history, perf, governance,
                                        onboarding, delivery, certify, brief
```

**One port.** `gateway::Gateway` is the only way to FORJEN: `Cli` runs the binary (timeouts, output
caps, cancellation, no shell); `Recording` answers from recorded documents in tests. `Request` builds
every argument list and refuses what is not a run id, a plain name or an absolute path, so nothing a
person typed reaches a command line unchecked. Documents are read by schema name and number; a newer
number or a schema the binary does not list is `Unsupported`, said on screen, never guessed.

**No logic of FORJEN is repeated.** Health, verdicts, capacity, explanations, proposals come from
FORJEN's documents. The core only projects them (counts for a day, alerts from levels FORJEN set,
projects grouped from the history's own `code.repo`), and every projection keeps unknown apart from
zero (`Option`, `—`) and supervised runs apart from observed ones.

**Writes.** Every change (queue operations, the quality gate, mutation testing, adoption, rollback, pack
rollback, fleet apply, drafting, evaluating and publishing a proposal) is a `Plan` (`ops.rs`): what it
does, how it is undone (or that it cannot be), the exact command, a risk (low, medium, high) and an id
FORJEN uses to recognise a resend. The person sees all of that in a dialog; a high-risk plan (cancel,
withdraw) also needs a ticked acknowledgement. On confirmation the plan is appended to the desktop's log
of operations *before* it is sent; if the record cannot be written nothing is sent. Queue actions are
refused on observed runs, runs of unknown provenance and runs of another machine (`ops::guard`).

**Recovery.** The answer is recorded too. At start the record is compacted (written aside, then renamed),
changes to a repository or the lab left without an answer are marked interrupted and said, never resent
by themselves, and queue operations left without one are looked up in the queue's own record of
operations (the snapshot) and answered from it; the rest can be sent again, after a new confirmation,
under the same id, while the intent is recent (an hour). Approvals, reviews and
publications that need a person are handed to the terminal (`forjen trust`, `forjen lab review`):
the desktop never approves on anybody's behalf, and has no control that loosens a gate.

**State.** `Hub` is one GPUI entity that decides what is read when. Each part of the state has its
own owner in `state/`: `Reader` (the client, reads in flight, shutdown; every read of a slot carries a
generation and an answer that is no longer the latest is dropped), `Histories` (a first page, then older
pages by cursor where FORJEN offers it, else a growing limit; at most 250 000 runs held, indexed by id;
kept current by snapshots, read again when a snapshot shows a gap), `Focus` (the open run; its log is
followed by a thread reading `runs logs --follow`, resumed after the last position on a reconnection with
a growing pause, records already held dropped, capped), `Repos`, `Lab`, `Operations`, and the organization chosen (`forjen-desktop-core::org::OrgState`, read by
`state/org`): each answer carries the organization and the turn it was asked in, and is dropped if another
was chosen since, so one organization's documents are never shown for another. A snapshot older
than the one shown is dropped. Reads run on the background executor; only their results touch the state.

**Versions.** The desktop is built for FORJEN 0.7.1 and reads 0.4.0: the flow in Where time goes, Delivery and
Pipelines need 0.6.0's documents and say so on an older binary; the proof of current code in Repositories needs `certification` and
Harness's tools `tools-report` (both listed by `forjen schema` when offered, verified against 0.11.1). `schema --features` names the features a
binary offers (`runs-list-cursor`, `runs-logs-after`, `snapshot-remotes`, `lab-propose-expect`), and each
is used only where offered. A remote may run another FORJEN than this machine; its answers say so (no
`next`, no `seq`), and log positions are used there when its records carry them.

**The live flow.** `state/live` follows `forjen lab live --follow` while its screen is open, on a thread of its
own, and ends it when the person leaves, chooses another organization or closes the app. A follow that drops is
started again six times with a growing pause, then said. The core puts a document together as pieces of
work (`live-board.md`), only from the relations FORJEN states.

**Where time goes.** `forjen-desktop-core::time` decides what the screen and the Overview say: one line per check from
the measures FORJEN lists of it, its order, the word for what is wrong, when waiting speaks up (its limits are
constants there, tested on both sides) and where the fix stands. The view only lays it out. Opening the screen reads
the bottlenecks, the experiments and the flow; the machine's report, the lab's and the history are read when their
fold is opened (`state/time`).

**No unnecessary polling.** One timer, only for what the current screen shows live, at the pace of
the fastest machine on it (`cadence.rs`: slower when the window is in the background, never for
screens that show nothing live). Live logs stream; nothing polls them.

**Look.** PRISM UI draws the window: `prism_ui::init` before the first frame with the saved settings
(`appearance.rs` maps the desktop's words to `PrismSettings`, and is the only place the look changes, via
`Prism::update`, which re-themes PRISM's components and GPUI Kit's widgets together). The shell is
PRISM's `AppShell` (glass `Sidebar`, `Toolbar` with a glass group, `StatusBar`); `ui.rs` is the screens'
vocabulary on PRISM components and tokens. Nothing in the views names a colour (CI checks it); spacing,
type and radii come from PRISM's tokens, while a few layout widths (the run detail, a column of labels)
are still fixed in points.

**Navigation.** `Module` is a screen and the unit of `Navigate`. The menu lists the ones that are not inside
another (`Module::parent`): the pages of one repository (Code quality, CI/CD, Setup) and what the
organization gives them all (Standard, Packs) open from Repositories. The organization chosen
(`OrgState`) is shown in the toolbar on every screen; Repositories, Where time goes, Experiments, the Overview and a fleet derived from the
harness's `fleet.toml` all follow it, and each forgets what it read for another.

**Views** are functions of the hub plus small entities for input state (search, settings fields).
The run table is GPUI Kit's virtualized `DataTable` and rebuilds rows only when the history's revision
changes; the log is a `uniform_list` that reads the hub's buffer by index, drawn with PRISM's mono font and code
background (PRISM's `LogView` would copy the buffer on every append; see `prism-upstream.md`).

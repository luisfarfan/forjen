# Architecture

```
forjen-desktop (GPUI Kit)             forjen-desktop-core (no GUI)            forjen (the CLI)
  shell, views, palette, confirm  ->    gateway: Request -> argv -> Answer  ->  versioned JSON on stdout
  hub + state/* (what was read)         model/* (serde of the contracts)        exit codes
                                        projections: overview, projects,
                                        ops (plans), audit, cadence, history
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

**Writes.** An operation is a `Plan` (`ops.rs`): what it does, how it is undone (or that it cannot be),
the exact command, an id FORJEN uses to recognise a resend. The person sees all of that in a dialog;
on confirmation the plan is appended to the desktop's log of operations *before* it is sent; if the
record cannot be written nothing is sent. The answer is recorded too, and an operation left without one
(the app stopped) is listed in Settings to send again with the same id. Approvals, reviews and
publications that need a person are handed to the terminal (`forjen trust`, `forjen lab review`):
the desktop never approves on anybody's behalf, and has no control that loosens a gate.

**State.** `Hub` is one GPUI entity that decides what is read when. Each part of the state has its
own owner in `state/`: `Reader` (the client, reads in flight, shutdown), `Histories` (read once, kept
current by snapshots, read again when a snapshot shows a gap), `Focus` (the open run; its log is
followed by a thread reading `runs logs --follow`, appended in batches, capped), `Repos`, `Lab`,
`Operations`. Reads run on the background executor; only their results touch the state.

**No unnecessary polling.** One timer, only for what the current screen shows live, at the pace of
the fastest machine on it (`cadence.rs`: slower when the window is in the background, never for
screens that show nothing live). Live logs stream; nothing polls them.

**Views** are functions of the hub plus small entities for input state (search, settings fields).
The run table is GPUI Kit's virtualized `DataTable` and rebuilds rows only when the history's revision
changes; the log is a `uniform_list`.

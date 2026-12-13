# The live graph

Engineering Flow › Live draws what `forjen lab live --follow` prints (`live-flow`, FORJEN 0.13). FORJEN
decides what is related to what and why; the desktop decides only what is drawn where.

| Layer | Where | What it does |
|---|---|---|
| Meaning | FORJEN, `live-flow` | nodes, states, relations, each with its identifier, source and age |
| Scene | `forjen-desktop-core/src/live/scene.rs` | which of them a level shows, what is folded, what matches a filter |
| Layout, camera | `live/layout.rs` | where each goes; pure functions, no window |
| Drawing, input | `forjen-desktop/src/views/live/` | one GPUI canvas with PRISM's tokens; the panel, time line and list are ordinary elements |

## Levels

- **Organization**: a band per repository, a count per stage. Repositories with nothing under way are named in
  the panel, not drawn.
- **Repository**: each session, tree, candidate and check of one; what ended is folded and opens on request.
- **Session**: what one session started, worked in and reached, in every repository.

Time line and List show the same scene as rows, for reading, for the keyboard and for a screen reader.

## Layout: what was compared

The column of a thing is its stage of the cycle and its band is its repository. Both are known before
anything is placed, so the only thing left to decide is the order within a cell. That is one pass of the
barycentre heuristic, about sixty lines, with ties broken by identifier.

| Option | Why not |
|---|---|
| Ports of Dagre to Rust | Sugiyama's method assigns the layers itself: an edge that appears can move a thing to another column, and the bands need clusters. What it would add is the crossing reduction of several passes, which moves things a person had already found. |
| `layout-rs` | The same method, for Graphviz files, with its own drawing. No bands, no stable positions between two readings. |
| `petgraph` | A graph structure and its algorithms, not a layout. The one algorithm used is reachability, over a map of at most thousands of edges. |
| Lanes as Serie draws commits | Right for a commit history, where the rows are commits in order. Here rows are repositories and commits are grouped in the tree they were made in. |
| GPUI Kit | It has charts and lists, no node graph. |
| Forces | Positions depend on the order and the time; refused by the brief. |

No dependency was added. The comparison is by what each does (their documentation), not by a benchmark: none
places bands and fixed columns, so there was nothing equal to time.

What follows from it, each with its test in `live/tests.rs`: the same scene is the same picture whatever the
order it was told in; nothing overlaps; a change in a band moves nothing in the bands above it. At the
Organization level the eight columns are always there, so what begins in one repository moves nothing in another;
in a Repository or a Session a column appears with the first thing in it.

The path of what is selected follows what led to it and what came of it, and stops at a branch: that its work is
in a branch says nothing of what else that branch delivered. How far it went is FORJEN's own relation.

## Drawing

Only what is in view is painted. Relations of one look are one path. Text is never smaller than 10 points: as
the picture gets smaller a thing keeps its name and its state and loses its detail, then both. A state is
always a word as well as a colour. Nothing moves by itself: the one animation is the camera going where a
person asked, 180 ms, none with *reduce motion*. The picture frames itself until a person moves it.

The keyboard goes to the graph, the time line or the list when the screen opens and back when it is left: arrows
move, Enter opens, Escape goes back. The canvas says its selection as its accessible name, and rows have the role
of list items. macOS accessibility does not expose what is painted (`prism-upstream.md` 13): List is the way to
read it there. It was checked by its tree, not yet by a person with VoiceOver.

Figures: `evidence.md`, "Live".

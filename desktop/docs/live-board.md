# The live board

Live shows what `forjen lab live --follow` prints (`live-flow`, FORJEN 0.13) as pieces of
work: who is on what, in which repositories, how far each change has come and what it needs. FORJEN decides what
is related to what and why; the desktop only puts together what those relations already join.

| Layer | Where | What it does |
|---|---|---|
| Meaning | FORJEN, `live-flow` | nodes, states, relations, each with its identifier, source and age |
| Board | `forjen-desktop-core/src/live/board.rs` | pieces of work, their parts, steps and group; pure functions, no window |
| Screen | `forjen-desktop/src/views/live/` | cards, the track of steps, the panel; ordinary elements with PRISM's components |

It replaced a graph of every node and relation (0.7.0). On a real day of one organization that was 437 nodes and
364 relations in one picture, and the question a person has (what is going on, does it need me) had no place in it.

## A piece of work

- **What a session or a planned change works on**, in as many repositories as it does. Of several sessions that
  worked in one tree, it is of the one working now, else of the last.
- **A change nobody is on**, by itself.
- **What several would say alike**, as one: branches of one name in several repositories (but for the mark a tool
  puts at the end of each) once they stopped or were merged, and a repository several sessions only look into.
- **A shared branch whose last check failed**, or a delivery that did.

It is called as the branch most of it is on, in words: the document carries no conversation titles.

| Group | When |
|---|---|
| Needs you | a session waits for an answer or failed; checks failed or a proposal is blocked, and nobody is on it; a shared branch or a delivery failed |
| Moving on its own | a session is working, or a check runs or waits its turn |
| Left halfway | something was made, it is not merged and nobody is on it |
| Merged in the last day | FORJEN relates it to a branch it is integrated in, a merged pull request or a delivery |

## The steps

Code, Checks, Proposed, Merged, Released: each done, now, failed or not yet. *Not yet* means nothing on record says
it happened. A check counts only for the commit the tree is at: one of an earlier commit is told in the panel, marked
so. Merged and Released come only from FORJEN's own relation of that change, never from what its branch did later.

What is left out is counted at the foot: trees with files not committed that nobody touched in the window, and pull
requests a provider was asked about more than a day ago. Changes that stopped before the window come with *Show more*.

FORJEN's first document does not wait for what each working tree holds uncommitted to be counted. Until the next one
brings the counts, a tree says *Counting files not committed*, its Code step is not done, and the foot says how many
trees are being counted: it is never taken as all committed.

Following ends when the screen is left. Only a first reading that has not ended by then goes on, until it said
everything once (the counts too) and for 60 seconds at most; what it read is kept in memory and shown with its age on
coming back, while FORJEN is asked again. Nothing is written to disk.

The keyboard goes to the board when the screen opens and back when it is left: up and down move, Escape closes.
Every row is a button with its story as its name.

Figures: `evidence.md`, "Live".

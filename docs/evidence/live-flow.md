# Evidence: the live engineering flow

Measured on 2026-12-13 on an Apple M5 (macOS 27.2) with a release build, over the 20 repositories of one
organization and the sessions that were being worked in. Names are left out.

| Measure | Value | How |
|---|---|---|
| From a write to the document that says it | p50 272 ms, p95 507 ms, max 601 ms (n = 72) | a synthetic repository and session directory; a commit, an edit or a record every few seconds, the time until `--follow` printed it |
| First document, warm | about 1.9 s; 3.4 s when started by Desktop | 20 repositories, their working trees, refs and the sessions of a day |
| CPU while following | about 2 % of one core (0.79 s in 45 s) | `ps`, while other sessions were writing |
| Memory | about 40 MB | `ps` |
| Document | about 190 KB: 255 nodes, 188 relations | printed only when it says something new |
| Cost to an agent | none | no hook, no process in its steps, no text in its context |

Orca is asked every 30 s, apart from the rest, so what only Orca knows (a pull request linked to a workspace)
can be 30 s old.

An independent review found twelve defects before release, each reproduced, corrected and now tested: a linked
device or pipe among a planner's states was read; a repository's own `filter.*` programs ran; another
organization's `[flow]` was applied; a certification was said to be exact from a remembered count; a replaced
deployment could rank as the current one; a probe older than a deployment read as a mismatch; a process number
used again read as a session at work; a failed workflow was hidden by one still running.

Seen on real work, not only in fixtures: sessions of Claude Code started directly and in Orca, agents they
started without a tree of their own, one session working in several repositories, a pull request appearing while
it was watched, failed and cancelled CI, and three services whose served revision was the last deployment's.
Seen only in fixtures: GitLab, a failed deployment, a rollback, a service that serves another revision than the
one deployed, a commit integrated by squash, and a rejected candidate.

# Evidence: the live engineering flow

Measured on 2026-12-13 on an Apple M5 (macOS 27.2) with a release build, over the 20 repositories of one
organization and the sessions that were being worked in. Names are left out.

| Measure | Value | How |
|---|---|---|
| From a write to the document that says it | p50 278 ms, p95 531 ms, max 676 ms (n = 72) | a synthetic repository and session directory; a commit, an edit or a record every few seconds, the time until `--follow` printed it |
| First document, warm | about 1.9 s; 3.4 s when started by Desktop | 20 repositories, their working trees, refs and the sessions of a day |
| CPU while following | about 2 % of one core (0.79 s in 45 s) | `ps`, while other sessions were writing |
| Memory | about 40 MB | `ps` |
| Document | about 190 KB: 255 nodes, 188 relations | printed only when it says something new |
| Cost to an agent | none | no hook, no process in its steps, no text in its context |

The latency was taken with Orca asked every 20 s; it is asked every 30 s now, apart from the rest, so what only
Orca knows (a pull request linked to a workspace) can be 30 s old.

Seen on real work, not only in fixtures: sessions of Claude Code started directly and in Orca, agents they
started without a tree of their own, one session working in several repositories, a pull request appearing while
it was watched, failed and cancelled CI, and three services whose served revision was the last deployment's.
Seen only in fixtures: GitLab, a failed deployment, a rollback, a service that serves another revision than the
one deployed, a commit integrated by squash, and a rejected candidate.

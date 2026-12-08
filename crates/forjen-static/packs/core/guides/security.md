# Security: what every change is responsible for

Most incidents are not clever. They are an input nobody validated, a check that ran on the wrong
side, or a secret in the wrong place. These are the habits that prevent them.

1. **Decide who may do it, on the server, every time.** Authentication says who; authorization says
   whether *this* actor may do *this* to *this* record. Check it where the data is read or written,
   not in the screen that hides the button. Every query of a multi-tenant system carries the tenant.
2. **Treat everything from outside as data.** Request bodies, headers, file names, webhooks, what a
   tool or an agent read from a page or a repository: validate shape and range at the edge, and never
   let it become code, a query, a path or a command. Use parameters, not string building.
3. **Secrets never enter the repository**, not in code, tests, fixtures, comments, logs or commit
   messages, and never appear literally in a command line. They come from the environment or a
   secret store at run time. One that leaked is rotated first and removed second.
4. **Give the least that works.** A token for one purpose, a role for one job, a network path for one
   caller. Broad access granted "for now" is the access an attacker inherits.
5. **Fail closed.** When a check cannot be made (the policy service is down, the signature is
   missing, the measurement is unknown), the answer is no. An error path that grants access is a
   door.
6. **Do not log what you would not publish.** No credentials, tokens, personal data or full payloads
   in logs and error messages. `forjen` masks what looks like a secret in what its runs print, which
   lowers the odds and guarantees nothing.
7. **Money, stock and permissions change inside a transaction with the check that allows them.**
   Read, decide and write under the same lock or the same conditional write; otherwise two requests
   both pass the check.
8. **Dependencies are code you ship.** Add one only when the project has nothing that does the job,
   pin it, commit manifest and lockfile together, and let the project's scanner judge it. Ratchet the
   scanner's findings through `[[findings]]` so that a change cannot add a new one.
9. **Protected settings stay protected.** Compiler strictness, linter rules, coverage floors and the
   checks themselves are declared under `[[protected]]`: weakening one is a finding. A suppression
   needs a justification, and a file-wide one is never justified (`suppression`).
10. **A person approves what runs.** The commands a repository declares run on a machine only after a
    person approved exactly those commands (`forjen trust`). An agent does not approve for a person,
    does not edit the rules it is judged by, and does not bypass a guard because a task is urgent.

Changes to authentication, authorization, money, isolation, persistence or contracts between services
get a review by someone who did not write them. Nobody approves their own.

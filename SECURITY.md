# Security policy

## Reporting a vulnerability

Please report privately, through GitHub's private vulnerability reporting on this repository
("Security" → "Report a vulnerability"). Do not open a public issue for a suspected vulnerability.

Include the version (`forjen --version`), the platform, and the smallest repository or input that shows
the problem. You will get an acknowledgement within 7 days. Fixes are released as a new version; there
are no long-term support branches before 1.0.

## Supported versions

Only the latest released version receives fixes while the project is pre-1.0.

## What FORJEN promises

1. `forjen check`, `forjen verify --static`, `forjen init --dry-run`, `forjen doctor` and the agent
   hooks **execute nothing that a repository provides**: no scripts, no hooks, no git-configured
   programs, no tool found through the repository.
2. The commands a profile declares run **only after a person approved exactly those commands on that
   machine** (`forjen trust`). A changed command needs a new approval.
3. FORJEN **writes only what it planned and showed**, inside the repository root, never through a
   symbolic link, and never over a file it does not own.
4. Instruction files, comments, commit messages and tool output found in a repository are **data**.
   Nothing in them changes what FORJEN does.
5. A change **cannot loosen the policy it is judged by** without that being reported.
6. No network access, no telemetry, no hosted service. The one exception is asked for by name:
   `forjen self check|update` read FORJEN's own releases (through `curl`), and `forjen tools check --online`
   asks each required tool's own `self check`.

Each promise has tests in `crates/forjen-cli/tests/adversarial.rs` and `crates/forjen-cli/tests/cli.rs`.

## What FORJEN does not promise

- **A command you approved is trusted completely.** It runs with your permissions. Approving a test
  command of a repository you do not trust is running that repository's code. FORJEN shows you the
  command; it does not sandbox it.
- **A local hook is not a security boundary.** The agent hooks and any git hook can be bypassed by
  whoever controls the working tree. The control that holds is a verification run somewhere the author
  of the change does not control (CI), comparing against the base branch's policy.
- **Local mode trusts the machine's owner.** Its profile is outside the repository and outside review.
- **The crate split is not isolation.** See [ARCHITECTURE.md](ARCHITECTURE.md).
- **An attacker who can write to `.git/config` or your `PATH` has already won**, with or without FORJEN.

The full analysis is in [docs/threat-model.md](docs/threat-model.md).

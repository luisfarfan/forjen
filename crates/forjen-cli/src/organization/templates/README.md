# {org}: engineering harness

This directory is the organization's harness, kept by FORJEN. It says what the agents of every
repository of `{org}` read and which repositories get it.

| File | What |
| --- | --- |
| `harness.toml` | the organization (`org`), the opt-in integrations and the decisions about conflicts |
| `fleet.toml` | the repositories the harness is distributed to |
| `packs/{org}/` | the organization's pack source: its skills, rules and commands |
| `harness.lock` | what FORJEN wrote here, with a hash of each file and the template version |

Start here:

1. `forjen harness discover ROOT` lists the repositories under a workspace and what each holds.
2. `forjen harness validate` checks this harness without changing anything.
3. `forjen guide harness` prints the guide.

A file in this directory that you edit is yours: FORJEN keeps it and says so, never overwrites it.
`forjen rollback` here undoes the last change FORJEN made.
